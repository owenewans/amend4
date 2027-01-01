mod exact;
mod queue;
mod shrink;
mod soften;
mod svg;

use std::any::TypeId;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use png::{ColorType, Decoder, Reader, Transformations};
use vello::wgpu::{Limits, Texture};
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::{JpegDecoder, JpegScale};

use crate::changes;

use shrink::Shrinker;

use super::gpu;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

const JPEG_SIGNATURE: [u8; 3] = [0xFF, 0xD8, 0xFF];

// the gpu is opened with the default limits, and a texture with a longer side is refused
const LONGEST_SIDE: u32 = Limits::defaults().max_texture_dimension_2d;

// a small file can say that it is an endless image, this much is a gigabyte once it is read
const MOST_PIXELS: u64 = 1 << 28;

// how much of the small copies no window shows is kept, in bytes: about a hundred wallpaper previews
const KEPT_UNSHOWN: usize = 64 * 1024 * 1024;

// rgba pixels with plain, not premultiplied, alpha
pub struct Bitmap {
    width: u32,
    height: u32,

    pub pixels: Vec<u8>,
}

impl Bitmap {
    // one clear pixel, for a texture slot that has to hold something
    pub fn empty() -> Self {
        Self {
            width: 1,
            height: 1,
            pixels: vec![0; 4],
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }
}

/*
 * a decoded image that windows show; the gpu gets its pixels once, and from
 * then on the texture is the only copy of them
 */
pub struct Picture {
    width: u32,
    height: u32,

    held: Mutex<Held>,
}

enum Held {
    Pixels(Bitmap),
    Texture(Texture),
}

impl Picture {
    pub fn new(bitmap: Bitmap) -> Self {
        Self {
            width: bitmap.width,
            height: bitmap.height,
            held: Mutex::new(Held::Pixels(bitmap)),
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    // a shown image stays where it is, so where it lives says which image it is
    pub fn key(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }

    pub fn texture(&self, upload: impl FnOnce(&Bitmap) -> Texture) -> Texture {
        let mut held = lock(&self.held);

        let texture = match &*held {
            Held::Texture(texture) => return texture.clone(),
            Held::Pixels(bitmap) => upload(bitmap),
        };

        *held = Held::Texture(texture.clone());

        texture
    }

    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

// the pixels never change, so only the very same image is an equal one
impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

/*
 * what a window waiting on an image counts as having read, so a finished
 * decode only draws the windows still missing a picture, not every window
 */
struct Decoded;

// a file, which copy of it, and how far that is blurred
type Key = (PathBuf, Kept, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kept {
    // in its own size
    Whole,

    // shrunk, but large enough to cover this many pixels
    Cover(u32, u32),

    // made for exactly these pixels, so it is as sharp as it can be
    Exact(u32, u32),
}

struct Loaded {
    // none while it is still decoding, or when it could not be read
    image: Option<Arc<Picture>>,

    // when the last window showing it stopped, none while one does
    left: Option<Instant>,
}

// every image asked for
static LOADED: LazyLock<Mutex<HashMap<Key, Loaded>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/*
 * decoding a large image takes long enough to drop frames, so it happens
 * on threads of its own; until it is done this gives none and the image is
 * left out, then the window is woken to draw it
 */
pub fn load(path: &Path, kept: Kept, blur: u32) -> Option<Arc<Picture>> {
    let mut loaded = lock(&LOADED);

    let key = (path.to_path_buf(), kept, blur);

    if let Some(entry) = loaded.get_mut(&key) {
        if entry.image.is_none() {
            changes::note_read(TypeId::of::<Decoded>());
        }

        entry.left = None;

        return entry.image.clone();
    }

    loaded.insert(
        key.clone(),
        Loaded {
            image: None,
            left: None,
        },
    );

    queue::push(key);

    changes::note_read(TypeId::of::<Decoded>());

    None
}

// a sharp copy in another size, to be shown until the right one is there
pub fn like(path: &Path) -> Option<Arc<Picture>> {
    let loaded = lock(&LOADED);

    let sizes = loaded.iter().filter(|((known, kept, blur), _)| {
        known == path && *blur == 0 && matches!(kept, Kept::Exact(..))
    });

    sizes
        .filter_map(|(_, entry)| entry.image.clone())
        .max_by_key(|image| image.width())
}

fn decode(key: Key) {
    let (path, kept, blur) = &key;

    let image = match *kept {
        Kept::Whole => read_shrunk(path, None),
        Kept::Cover(width, height) => read_shrunk(path, Some((width, height))),
        Kept::Exact(width, height) => exactly(path, width, height),
    };

    // a broken file stays empty instead of taking the shell down
    let Some(image) = image else {
        return;
    };

    // blurred after shrinking, where there are far fewer pixels to average
    let image = Picture::new(soften::soften(image, *blur));

    // sent to the gpu from here, so the window drawing it first does not wait for that
    gpu::send(&image);

    let entry = Loaded {
        image: Some(Arc::new(image)),
        left: None,
    };

    lock(&LOADED).insert(key, entry);

    changes::mark(TypeId::of::<Decoded>());
}

/*
 * no window shows the image anymore: a full size one is freed right away, small
 * copies cost little and decoding them again is slow, so many of them stay
 */
pub fn leave(image: &Arc<Picture>) {
    let mut loaded = lock(&LOADED);

    let is_it = |entry: &Loaded| {
        entry
            .image
            .as_ref()
            .is_some_and(|kept| Arc::ptr_eq(kept, image))
    };

    let Some(key) = loaded
        .iter()
        .find_map(|(key, entry)| is_it(entry).then(|| key.clone()))
    else {
        return;
    };

    let (_, kept, _) = &key;

    if *kept == Kept::Whole {
        loaded.remove(&key);

        return;
    }

    if let Some(entry) = loaded.get_mut(&key) {
        entry.left = Some(Instant::now());
    }

    drop_oldest(&mut loaded, KEPT_UNSHOWN);
}

// frees unshown copies, the longest unshown first, until the rest take no more than room
fn drop_oldest(loaded: &mut HashMap<Key, Loaded>, room: usize) {
    let mut unshown: Vec<(Instant, usize, Key)> = loaded
        .iter()
        .filter_map(|(key, entry)| {
            let image = entry.image.as_ref()?;

            Some((entry.left?, image.bytes(), key.clone()))
        })
        .collect();

    unshown.sort_unstable_by_key(|(left, ..)| *left);

    let mut taken: usize = unshown.iter().map(|(_, bytes, _)| bytes).sum();

    for (_, bytes, key) in unshown {
        if taken <= room {
            return;
        }

        loaded.remove(&key);

        taken -= bytes;
    }
}

// the textures belong to the gpu, so none may outlive it
pub fn clear() {
    lock(&LOADED).clear();
}

// nothing half done is ever left behind a lock here, so a panic elsewhere does no harm
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}

fn exactly(path: &Path, width: u32, height: u32) -> Option<Bitmap> {
    if is_svg(path) {
        return svg::exactly(&std::fs::read(path).ok()?, width, height);
    }

    // more pixels than this make a small picture no better, and a photo has a lot more
    let enough = |side: u32| (side * 4).max(1024);

    let image = read_shrunk(path, Some((enough(width), enough(height))))?;

    Some(exact::fitted(&image, width, height))
}

// none for a file that can't be read or decoded, like one still being written
pub fn read(path: &Path) -> Option<Bitmap> {
    let bytes = std::fs::read(path).ok()?;

    // the file's first bytes say its format, whatever its name ends in
    if bytes.starts_with(&PNG_SIGNATURE) {
        return decode_png(open_png(Cursor::new(&bytes))?);
    }

    if bytes.starts_with(&JPEG_SIGNATURE) {
        return decode_jpeg(&bytes, |whole| whole);
    }

    if is_svg(path) {
        return svg::rasterize(&bytes);
    }

    // only png, jpeg and svg are supported
    None
}

/*
 * no larger than it is needed: a photo is shrunk while it is read, since all of its pixels
 * at once can take a gigabyte, and a list may ask for several of them
 */
fn read_shrunk(path: &Path, cover: Option<(u32, u32)>) -> Option<Bitmap> {
    let wanted = |whole| shrink::size(whole, cover);

    let mut file = BufReader::with_capacity(256 * 1024, File::open(path).ok()?);

    let start = file.fill_buf().ok()?;

    if start.starts_with(&PNG_SIGNATURE) {
        return shrink_png(open_png(file)?, wanted);
    }

    let image = if start.starts_with(&JPEG_SIGNATURE) {
        decode_jpeg(&std::fs::read(path).ok()?, wanted)?
    } else {
        read(path)?
    };

    let size = wanted((image.width, image.height));

    Some(shrink::shrink(image, size))
}

fn open_png<R: BufRead + Seek>(bytes: R) -> Option<Reader<R>> {
    let mut decoder = Decoder::new(bytes);

    // palettes, tiny bit depths and 16 bit samples all turn into plain 8 bit channels
    decoder.set_transformations(Transformations::normalize_to_color8());

    let reader = decoder.read_info().ok()?;

    let (width, height) = reader.info().size();

    (u64::from(width) * u64::from(height) <= MOST_PIXELS).then_some(reader)
}

// a row at a time, so there is never more of it in memory than the small copy
fn shrink_png<R: BufRead + Seek>(
    mut reader: Reader<R>,
    wanted: impl Fn((u32, u32)) -> (u32, u32),
) -> Option<Bitmap> {
    let whole = reader.info().size();
    let size = wanted(whole);

    // the rows of an interlaced one do not come in order
    if size == whole || reader.info().interlaced {
        return Some(shrink::shrink(decode_png(reader)?, size));
    }

    let (color_type, _) = reader.output_color_type();

    let mut small = Shrinker::new(whole, size);

    while let Some(row) = reader.next_row().ok()? {
        small.add(expand(row.data().to_vec(), color_type).as_chunks().0);
    }

    small.done()
}

fn decode_png<R: BufRead + Seek>(mut reader: Reader<R>) -> Option<Bitmap> {
    let size = reader.output_buffer_size()?;

    let mut pixels = vec![0; size];

    let frame = reader.next_frame(&mut pixels).ok()?;

    pixels.truncate(frame.buffer_size());

    let bitmap = Bitmap {
        width: frame.width,
        height: frame.height,
        pixels: expand(pixels, frame.color_type),
    };

    Some(bitmap)
}

// fills in the channels a png left out, so every pixel is red, green, blue, alpha
fn expand(pixels: Vec<u8>, color_type: ColorType) -> Vec<u8> {
    match color_type {
        ColorType::Rgba => pixels,

        ColorType::Rgb => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect(),

        ColorType::GrayscaleAlpha => pixels
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[0], pixel[0], pixel[1]])
            .collect(),

        ColorType::Grayscale => pixels
            .iter()
            .flat_map(|&gray| [gray, gray, gray, 255])
            .collect(),

        ColorType::Indexed => panic!("failed to decode png: palette was not expanded"),
    }
}

/*
 * a jpeg can be read at a half, a quarter or an eighth of its size, which takes a fraction of
 * the time and memory; there still have to be a few pixels for each one that is wanted, since
 * lines come out ragged where some stand for one pixel and others for two
 */
fn decode_jpeg(bytes: &[u8], wanted: impl Fn((u32, u32)) -> (u32, u32)) -> Option<Bitmap> {
    // a bitmap has four channels, jpeg only stores three
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX));

    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);

    decoder.decode_headers().ok()?;

    let whole = size_of_jpeg(&decoder)?;

    if u64::from(whole.0) * u64::from(whole.1) > MOST_PIXELS {
        return None;
    }

    // the rare file that says its height at the end is given room for as much as it can be
    if whole.1 == 0 {
        let most = MOST_PIXELS / u64::from(whole.0);

        decoder.set_options(options.set_max_height(most.min(1 << 14) as usize));
    }

    const FEW: u32 = 3;

    let (across, down) = wanted(whole);
    let enough = ((across * FEW) as usize, (down * FEW) as usize);

    let smaller = [JpegScale::Eighth, JpegScale::Quarter, JpegScale::Half]
        .into_iter()
        .filter_map(|scale| Some((scale, decoder.scaled_dimensions(scale)?)))
        .find(|(_, (width, height))| *width >= enough.0 && *height >= enough.1);

    if let Some((scale, (width, height))) = smaller {
        let mut pixels = vec![0; decoder.scaled_output_buffer_size(scale)?];

        decoder.decode_scaled_into(scale, &mut pixels).ok()?;

        return Some(Bitmap {
            width: width as u32,
            height: height as u32,
            pixels,
        });
    }

    let pixels = decoder.decode().ok()?;

    let (width, height) = size_of_jpeg(&decoder)?;

    Some(Bitmap {
        width,
        height,
        pixels,
    })
}

fn size_of_jpeg(decoder: &JpegDecoder<ZCursor<&[u8]>>) -> Option<(u32, u32)> {
    let info = decoder.info()?;

    Some((u32::from(info.width), u32::from(info.height)))
}

#[cfg(test)]
pub mod tests {
    use png::{BitDepth, Encoder, Writer};

    use super::*;

    // an image without any order in it, the same every time
    pub fn noise(width: u32, height: u32) -> Bitmap {
        let mut state = 7u32;

        let pixels = (0..width * height * 4)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);

                (state >> 24) as u8
            })
            .collect();

        Bitmap {
            width,
            height,
            pixels,
        }
    }

    // 64 by 48
    const PHOTO: &[u8] = include_bytes!("image/photo.jpg");

    fn covers(width: u32, height: u32) -> impl Fn((u32, u32)) -> (u32, u32) {
        move |whole| shrink::size(whole, Some((width, height)))
    }

    fn encoder(
        bytes: &mut Vec<u8>,
        size: (u32, u32),
        color_type: ColorType,
    ) -> Writer<&mut Vec<u8>> {
        let mut encoder = Encoder::new(bytes, size.0, size.1);

        encoder.set_color(color_type);
        encoder.set_depth(BitDepth::Eight);

        encoder.write_header().expect("failed to write a png")
    }

    #[test]
    fn a_png_is_the_same_shrunk_while_it_is_read_as_afterwards() {
        let noise = noise(50, 40).pixels;

        let kinds = [
            ColorType::Rgba,
            ColorType::Rgb,
            ColorType::GrayscaleAlpha,
            ColorType::Grayscale,
        ];

        for kind in kinds {
            let mut bytes = Vec::new();

            encoder(&mut bytes, (50, 40), kind)
                .write_image_data(&noise[..50 * 40 * kind.samples()])
                .expect("failed to write a png");

            let open = |bytes| open_png(Cursor::new(bytes)).expect("failed to open a png");

            let meanwhile = shrink_png(open(&bytes[..]), covers(20, 10)).expect("failed to read");

            let whole = decode_png(open(&bytes[..])).expect("failed to read");
            let afterwards = shrink::shrink(whole, (20, 16));

            assert_eq!((meanwhile.width, meanwhile.height), (20, 16));
            assert_eq!(meanwhile.pixels, afterwards.pixels, "{kind:?}");

            // one that is still being written is no picture yet
            assert!(shrink_png(open(&bytes[..bytes.len() / 2]), covers(20, 10)).is_none());
        }
    }

    #[test]
    fn a_photo_is_read_no_larger_than_it_is_needed() {
        let whole = decode_jpeg(PHOTO, |whole| whole).expect("failed to read the photo");

        assert_eq!((whole.width, whole.height), (64, 48));

        // three pixels for each one wanted
        let cases = [
            ((2, 1), (8, 6)),
            ((3, 2), (16, 12)),
            ((6, 4), (32, 24)),
            ((11, 8), (64, 48)),
        ];

        for ((width, height), read) in cases {
            let small = decode_jpeg(PHOTO, covers(width, height)).expect("failed to read");

            assert_eq!((small.width, small.height), read);

            // close to what the pixels are on average, with nothing see-through
            let average = shrink::shrink(decode_jpeg(PHOTO, |whole| whole).unwrap(), read);

            for (one, other) in small.pixels.iter().zip(&average.pixels) {
                assert!(one.abs_diff(*other) <= 4, "{one} instead of {other}");
            }

            assert!(
                small
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[3] == 255)
            );
        }
    }

    #[test]
    fn endless_images_are_not_read() {
        for (side, reads) in [(100, true), (100_000, false)] {
            let mut bytes = Vec::new();

            encoder(&mut bytes, (side, side), ColorType::Grayscale)
                .write_chunk(png::chunk::IDAT, &[0x78, 0x9c, 3, 0, 0, 0, 0, 1])
                .expect("failed to write a png");

            assert_eq!(open_png(Cursor::new(&bytes)).is_some(), reads);
        }

        let mut photo = PHOTO.to_vec();

        // where the frame says how high and wide it is
        let frame = photo
            .windows(2)
            .position(|mark| mark == [0xFF, 0xC0])
            .expect("no frame");

        photo[frame + 5..frame + 9].fill(0xFF);

        assert!(decode_jpeg(&photo, covers(8, 6)).is_none());
    }

    fn unshown(loaded: &mut HashMap<Key, Loaded>, name: &str, left: Option<Instant>) {
        let picture = Picture::new(Bitmap {
            width: 10,
            height: 10,
            pixels: Vec::new(),
        });

        let entry = Loaded {
            image: Some(Arc::new(picture)),
            left,
        };

        loaded.insert((PathBuf::from(name), Kept::Cover(10, 10), 0), entry);
    }

    #[test]
    fn the_longest_unshown_copies_go_first() {
        let now = Instant::now();
        let later = now + std::time::Duration::from_secs(1);

        let mut loaded = HashMap::new();

        unshown(&mut loaded, "old", Some(now));
        unshown(&mut loaded, "new", Some(later));
        unshown(&mut loaded, "shown", None);

        drop_oldest(&mut loaded, 800);

        assert_eq!(loaded.len(), 3);

        drop_oldest(&mut loaded, 799);

        let mut left: Vec<&str> = loaded
            .keys()
            .filter_map(|(path, ..)| path.to_str())
            .collect();

        left.sort_unstable();

        assert_eq!(left, ["new", "shown"]);
    }
}
