//! What the shell takes from a wallpaper: the colours it is remembered by, and where it is bright.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::Path;

use amane::Color;
use material_colors::color::Rgb;
use material_colors::hct::Hct;

use crate::paths;
use crate::services::scenery::take_still;
use crate::theme::luminance;

pub const COLUMNS: usize = 16;
pub const ROWS: usize = 9;

/// How many colours one wallpaper offers.
const OFFERED: usize = 5;

#[derive(Clone)]
pub struct Picture {
    /// The colours that stand out, the most noticeable first. Empty when the picture is grey.
    pub colors: Vec<Rgb>,
    /// All of it blended together, which is what surfaces are tinted with.
    pub tint: Rgb,
    /// From left to right and from the top down. Empty without a picture.
    pub brightness: Vec<f32>,
}

impl Picture {
    pub fn open(wallpaper: &str) -> Self {
        let Some((width, pixels)) = sample(&take_still(&paths::expand(wallpaper))) else {
            // plain grey until a wallpaper is chosen
            let grey = Rgb::new(0x80, 0x80, 0x80);

            return Self { colors: Vec::new(), tint: grey, brightness: Vec::new() };
        };

        let shades = shades(&pixels);

        Self { colors: standing_out(&shades), tint: blend(&shades), brightness: brightness(width, &pixels) }
    }
}

/// Pixels that look alike, taken together.
struct Shade {
    color: Rgb,
    hue: f64,
    chroma: f64,
    tone: f64,
    /// The part of the picture it covers, from 0 to 1.
    share: f64,
}

fn shades(pixels: &[Rgb]) -> Vec<Shade> {
    let mut alike: HashMap<(u8, u8, u8), [u64; 4]> = HashMap::new();

    for pixel in pixels {
        let sums = alike.entry((pixel.red >> 3, pixel.green >> 3, pixel.blue >> 3)).or_default();

        for (sum, value) in sums.iter_mut().zip([pixel.red, pixel.green, pixel.blue, 1]) {
            *sum += u64::from(value);
        }
    }

    let mut shades: Vec<Shade> = alike
        .into_values()
        .map(|[red, green, blue, count]| {
            let color = Rgb::new((red / count) as u8, (green / count) as u8, (blue / count) as u8);

            let hct = Hct::new(color);

            Shade {
                color,
                hue: hct.get_hue(),
                chroma: hct.get_chroma(),
                tone: hct.get_tone(),
                share: count as f64 / pixels.len() as f64,
            }
        })
        .collect();

    // the map hands them out in any order, and equal pictures must give equal palettes
    shades.sort_by_key(|shade| (shade.color.red, shade.color.green, shade.color.blue));

    shades
}

// below this a colour is an off-white or a dark grey to the eye
const FAINT: f64 = 5.0;

// how far apart two colours have to be to count as different ones
const APART: f64 = 32.0;

/// How much a shade catches the eye: a small vivid spot as much as a large dull area.
fn pull(shade: &Shade) -> f64 {
    let ramp = |from: f64, to: f64| ((shade.tone - from) / (to - from)).clamp(0.0, 1.0);

    // the colour of what is nearly black or nearly white cannot be seen
    let seen = ramp(3.0, 22.0) * ramp(100.0, 93.0);

    shade.share * seen * (shade.chroma - FAINT).clamp(0.0, 75.0).powf(1.25)
}

fn between(first: f64, second: f64) -> f64 {
    let apart = (first - second).abs() % 360.0;

    apart.min(360.0 - apart)
}

fn standing_out(shades: &[Shade]) -> Vec<Rgb> {
    let mut left: Vec<(&Shade, f64)> = shades.iter().map(|shade| (shade, pull(shade))).filter(|(_, pull)| *pull > 0.0).collect();

    let whole: f64 = left.iter().map(|(_, pull)| pull).sum();

    // a few coloured specks in a grey picture are noise from its compression
    if whole < 0.35 {
        return Vec::new();
    }

    let mut colors = Vec::new();

    while colors.len() < OFFERED {
        // the hue with the most around it, nearer ones counting more
        let around = |hue: f64| -> f64 {
            left.iter().map(|(shade, pull)| pull * (1.0 - between(shade.hue, hue) / 24.0).max(0.0)).sum()
        };

        let Some((hue, found)) = (0..120)
            .map(|step| f64::from(step) * 3.0)
            .map(|hue| (hue, around(hue)))
            .max_by(|first, second| first.1.total_cmp(&second.1))
        else {
            break;
        };

        if found < whole * 0.03 || found <= 0.0 {
            break;
        }

        colors.push(typical(&left, hue));

        left.retain(|(shade, _)| between(shade.hue, hue) > APART);
    }

    colors
}

/// The colour that stands for a hue: what its shades average to, the noticeable ones first.
fn typical(shades: &[(&Shade, f64)], hue: f64) -> Rgb {
    let near = || shades.iter().filter(|(shade, _)| between(shade.hue, hue) <= 18.0);

    let whole: f64 = near().map(|(_, pull)| pull).sum();

    let average = |value: &dyn Fn(&Shade) -> f64| near().map(|(shade, pull)| value(shade) * pull).sum::<f64>() / whole;

    // hues go round, so they are averaged by how far they are from the middle
    let turned = average(&|shade| (shade.hue - hue + 540.0) % 360.0 - 180.0);

    Hct::from((hue + turned + 360.0) % 360.0, average(&|shade| shade.chroma), average(&|shade| shade.tone)).into()
}

fn blend(shades: &[Shade]) -> Rgb {
    let channel = |value: &dyn Fn(&Shade) -> u8| {
        shades.iter().map(|shade| f64::from(value(shade)) * shade.share).sum::<f64>().round() as u8
    };

    Rgb::new(channel(&|shade| shade.color.red), channel(&|shade| shade.color.green), channel(&|shade| shade.color.blue))
}

fn brightness(width: usize, pixels: &[Rgb]) -> Vec<f32> {
    let height = pixels.len().div_ceil(width);

    let mut cells = vec![(0.0, 0.0_f32); COLUMNS * ROWS];

    for (index, pixel) in pixels.iter().enumerate() {
        let (column, row) = (index % width * COLUMNS / width, index / width * ROWS / height);

        let cell = &mut cells[row * COLUMNS + column];

        cell.0 += luminance(Color::rgb(pixel.red, pixel.green, pixel.blue));
        cell.1 += 1.0;
    }

    cells.into_iter().map(|(sum, count)| sum / count.max(1.0)).collect()
}

/// How bright a part of a picture is, given in fractions of it.
pub fn brightness_in(cells: &[f32], x: (f32, f32), y: (f32, f32)) -> Option<f32> {
    let cell = |at: f32, count: usize| ((at.clamp(0.0, 1.0) * count as f32) as usize).min(count - 1);

    let mut found = Vec::new();

    for row in cell(y.0, ROWS)..=cell(y.1, ROWS) {
        for column in cell(x.0, COLUMNS)..=cell(x.1, COLUMNS) {
            found.push(*cells.get(row * COLUMNS + column)?);
        }
    }

    Some(found.iter().sum::<f32>() / found.len() as f32)
}

/// About sixteen thousand pixels spread over the image, which is plenty to find its colours.
fn sample(path: &Path) -> Option<(usize, Vec<Rgb>)> {
    let (width, height, channels, bytes) = decode(path)?;

    let step = ((width * height) as f64 / 16_384.0).sqrt().max(1.0) as usize;

    let mut pixels = Vec::new();

    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let at = (y * width + x) * channels;

            let (red, green, blue) = match channels {
                1 | 2 => (bytes[at], bytes[at], bytes[at]),
                _ => (bytes[at], bytes[at + 1], bytes[at + 2]),
            };

            pixels.push(Rgb::new(red, green, blue));
        }
    }

    (!pixels.is_empty()).then_some((width.div_ceil(step), pixels))
}

/// How large a picture is, from the first bytes of its file.
pub fn size(path: &Path) -> Option<(u32, u32)> {
    let file = File::open(path).ok()?;

    let mut start = Vec::new();

    // the camera may have put a preview before the size
    file.take(256 * 1024).read_to_end(&mut start).ok()?;

    if start.starts_with(&[0x89, b'P', b'N', b'G']) {
        let side = |at: usize| Some(u32::from_be_bytes(start.get(at..at + 4)?.try_into().ok()?));

        return Some((side(16)?, side(20)?));
    }

    if !start.starts_with(&[0xff, 0xd8]) {
        return None;
    }

    let mut decoder = jpeg(start);

    decoder.decode_headers().ok()?;

    let (width, height) = decoder.dimensions()?;

    Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
}

/// Reads a JPEG as large as they come. The decoder would refuse a panorama by itself.
fn jpeg(bytes: Vec<u8>) -> zune_jpeg::JpegDecoder<zune_core::bytestream::ZCursor<Vec<u8>>> {
    const LONGEST: usize = u16::MAX as usize;

    let options = zune_core::options::DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_core::colorspace::ColorSpace::RGB)
        .set_max_width(LONGEST)
        .set_max_height(LONGEST);

    zune_jpeg::JpegDecoder::new_with_options(zune_core::bytestream::ZCursor::new(bytes), options)
}

pub fn decode(path: &Path) -> Option<(usize, usize, usize, Vec<u8>)> {
    /// What a small file says it has is taken from the memory at once, and this is close to a gigabyte.
    const MOST: u64 = 1 << 28;

    let bytes = fs::read(path).ok()?;

    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let mut decoder = png::Decoder::new(BufReader::new(File::open(path).ok()?));

        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);

        let mut reader = decoder.read_info().ok()?;

        let (width, height) = reader.info().size();

        if u64::from(width) * u64::from(height) > MOST {
            return None;
        }

        let mut pixels = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut pixels).ok()?;

        return Some((info.width as usize, info.height as usize, info.color_type.samples(), pixels));
    }

    let mut decoder = jpeg(bytes);

    decoder.decode_headers().ok()?;

    let (width, height) = decoder.dimensions()?;

    // no height is one that comes at the end of the file, which no camera writes
    if !(1..=MOST).contains(&(width as u64 * height as u64)) {
        return None;
    }

    let pixels = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;

    Some((width, height, 3, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(parts: &[(Rgb, usize)]) -> (Vec<Hct>, Hct) {
        let pixels: Vec<Rgb> = parts.iter().flat_map(|(color, count)| vec![*color; *count]).collect();

        let shades = shades(&pixels);

        (standing_out(&shades).into_iter().map(Hct::new).collect(), Hct::new(blend(&shades)))
    }

    fn hue(color: Rgb) -> f64 {
        Hct::new(color).get_hue()
    }

    #[test]
    fn a_grey_picture_has_no_colours() {
        let grey: Vec<(Rgb, usize)> = (10..200_u8).step_by(10).map(|tone| (Rgb::new(tone, tone, tone + 2), 100)).collect();

        let (colors, tint) = found(&grey);

        assert!(colors.is_empty(), "{colors:?}");
        assert!(tint.get_chroma() < 4.0);
    }

    #[test]
    fn a_few_stray_pixels_do_not_colour_a_grey_picture() {
        let (colors, _) = found(&[(Rgb::new(30, 30, 30), 9_990), (Rgb::new(40, 60, 200), 10)]);

        assert!(colors.is_empty());
    }

    #[test]
    fn a_picture_of_one_colour_gives_that_colour() {
        let teal = Rgb::new(20, 130, 120);

        let (colors, _) = found(&[(teal, 700), (Rgb::new(8, 60, 55), 300)]);

        assert_eq!(colors.len(), 1);
        assert!(between(colors[0].get_hue(), hue(teal)) < 8.0);
    }

    #[test]
    fn a_vivid_object_beats_the_dull_wall_behind_it() {
        let (wall, lantern) = (Rgb::new(110, 108, 100), Rgb::new(220, 40, 30));

        let (colors, tint) = found(&[(wall, 9_000), (lantern, 1_000)]);

        assert!(between(colors[0].get_hue(), hue(lantern)) < 8.0);

        // while the surfaces stay close to the wall
        assert!(tint.get_chroma() < 20.0);
    }

    #[test]
    fn a_large_area_beats_a_small_spot_of_the_same_strength() {
        let (sky, kite) = (Rgb::new(60, 130, 210), Rgb::new(210, 110, 40));

        let (colors, _) = found(&[(sky, 9_000), (kite, 1_000)]);

        assert!(between(colors[0].get_hue(), hue(sky)) < 8.0);
        assert!(between(colors[1].get_hue(), hue(kite)) < 8.0);
    }

    #[test]
    fn brightness_follows_the_picture() {
        // black on the left, white on the right
        let pixels: Vec<Rgb> = (0..64 * 36).map(|at| if at % 64 < 32 { Rgb::new(0, 0, 0) } else { Rgb::new(255, 255, 255) }).collect();

        let cells = brightness(64, &pixels);

        assert_eq!(cells.len(), COLUMNS * ROWS);
        assert!(cells[0] < 0.01 && cells[COLUMNS - 1] > 0.99);
    }

    /// Prints what is found in the pictures of a folder, to look at them side by side:
    /// `WALLS=folder cargo test prints -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a folder of pictures"]
    fn prints_what_it_finds() {
        for entry in fs::read_dir(std::env::var("WALLS").unwrap()).unwrap().flatten() {
            let path = entry.path().to_string_lossy().into_owned();
            let picture = Picture::open(&path);

            let hex = |color: &Rgb| Color::rgb(color.red, color.green, color.blue).hex();

            let schemes: Vec<String> = crate::theme::looks(&picture, 0).iter().map(|color| color.hex()).collect();

            println!("PICTURE {path} {} {} {}", hex(&picture.tint), picture.colors.iter().map(hex).collect::<Vec<_>>().join(","), schemes.join(","));
        }
    }
}
