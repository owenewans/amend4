mod exact;
mod queue;
mod shrink;
mod soften;
mod svg;

use std::any::TypeId;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use png::{ColorType, Decoder, Transformations};
use vello::wgpu::Texture;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::changes;

use super::gpu;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

const JPEG_SIGNATURE: [u8; 3] = [0xFF, 0xD8, 0xFF];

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

// a file, the size it is shrunk to cover (none for its own size), and how far it is blurred
type Key = (PathBuf, Kept, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kept {
    Whole,
    Cover(u32, u32),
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

pub fn like(path: &Path) -> Option<Arc<Picture>> {
    let loaded = lock(&LOADED);

    let sizes = loaded.iter().filter(|((known, kept, blur), _)| known == path && *blur == 0 && matches!(kept, Kept::Exact(..)));

    sizes.filter_map(|(_, entry)| entry.image.clone()).max_by_key(|image| image.width())
}

fn decode(key: Key) {
    let (path, kept, blur) = &key;

    let image = match kept {
        Kept::Whole => read(path),
        Kept::Cover(width, height) => read(path).map(|image| shrink::to_cover(image, *width, *height)),
        Kept::Exact(width, height) => exactly(path, *width, *height),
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

    Some(exact::fitted(&read(path)?, width, height))
}

// none for a file that can't be read or decoded, like one still being written
pub fn read(path: &Path) -> Option<Bitmap> {
    let bytes = std::fs::read(path).ok()?;

    // the file's first bytes say its format, whatever its name ends in
    if bytes.starts_with(&PNG_SIGNATURE) {
        return decode_png(&bytes);
    }

    if bytes.starts_with(&JPEG_SIGNATURE) {
        return decode_jpeg(&bytes);
    }

    if is_svg(path) {
        return svg::rasterize(&bytes);
    }

    // only png, jpeg and svg are supported
    None
}

fn decode_png(bytes: &[u8]) -> Option<Bitmap> {
    let mut decoder = Decoder::new(Cursor::new(bytes));

    // palettes, tiny bit depths and 16 bit samples all turn into plain 8 bit channels
    decoder.set_transformations(Transformations::normalize_to_color8());

    let mut reader = decoder.read_info().ok()?;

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

fn decode_jpeg(bytes: &[u8]) -> Option<Bitmap> {
    // a bitmap has four channels, jpeg only stores three
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);

    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);

    let pixels = decoder.decode().ok()?;

    let info = decoder.info()?;

    let bitmap = Bitmap {
        width: u32::from(info.width),
        height: u32::from(info.height),
        pixels,
    };

    Some(bitmap)
}

#[cfg(test)]
pub mod tests {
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
