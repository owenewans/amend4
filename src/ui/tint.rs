//! Program icons redrawn in the colours of the theme.

use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use amane::{Image, Rectangle, Service};
use resvg::{tiny_skia, usvg};

use crate::paths;
use crate::services::held::shared;
use crate::theme::{Scheme, luminance};

static ON: AtomicBool = AtomicBool::new(false);

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

const SIZE: u32 = 128;

/// Goes up when icons are redrawn in another way, so that the old ones are left behind.
const KIND: u32 = 2;

type Wanted = (PathBuf, [u8; 3], [u8; 3]);

/// Which icons are ready, and where. None while one is being made, or when it cannot be.
#[derive(Default)]
pub struct Tints(HashMap<Wanted, Option<PathBuf>>);

shared!(Tints);

impl Service for Tints {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// The icon of a program, `size` wide, tinted when the settings say so.
pub fn picture(c: &Scheme, path: &Path, size: f32) -> Rectangle {
    let shown = if ON.load(Ordering::Relaxed) { tinted(c, path) } else { None };

    let detail = (size * 2.0).max(48.0) as u32;

    Rectangle::new()
        .width(size)
        .height(size)
        .fill(Image::contain(shown.unwrap_or_else(|| path.to_path_buf())).thumbnail(detail, detail))
}

fn tinted(c: &Scheme, path: &Path) -> Option<PathBuf> {
    let tone = |color: amane::Color| [color.red(), color.green(), color.blue()];

    // the darker of the two goes where the icon is dark, so it keeps its drawing
    let (first, second) = (c.primary, c.primary_container);
    let (dark, light) = if luminance(first) < luminance(second) { (first, second) } else { (second, first) };

    let wanted = (path.to_path_buf(), tone(dark), tone(light));

    if let Some(known) = Tints::read().0.get(&wanted) {
        return known.clone();
    }

    // a view may not write to a service while it is being drawn, and drawing takes a while anyway
    std::thread::spawn(move || {
        {
            let mut tints = Tints::write();

            if tints.0.contains_key(&wanted) {
                return;
            }

            tints.0.insert(wanted.clone(), None);
        }

        let made = make(&wanted);

        if made.is_some() {
            Tints::write().0.insert(wanted, made);
        }
    });

    None
}

fn make(wanted: &Wanted) -> Option<PathBuf> {
    let (path, dark, light) = wanted;

    let changed = fs::metadata(path).and_then(|data| data.modified()).ok();

    let mut hasher = DefaultHasher::new();

    (wanted, changed, SIZE, KIND).hash(&mut hasher);

    let target = paths::cache("icons").join(format!("{:016x}.png", hasher.finish()));

    if target.is_file() {
        return Some(target);
    }

    let mut icon = load(path)?;

    recolor(icon.pixels_mut(), *dark, *light);

    fs::create_dir_all(target.parent()?).ok()?;

    // written aside first, so a half-made file is never shown
    let part = target.with_extension("part");

    fs::write(&part, icon.encode_png().ok()?).ok()?;
    fs::rename(&part, &target).ok()?;

    Some(target)
}

fn load(path: &Path) -> Option<tiny_skia::Pixmap> {
    let bytes = fs::read(path).ok()?;

    let mut icon = tiny_skia::Pixmap::new(SIZE, SIZE)?;

    let fit = |width: f32, height: f32| {
        let scale = SIZE as f32 / width.max(height);

        tiny_skia::Transform::from_scale(scale, scale)
            .post_translate((SIZE as f32 - width * scale) / 2.0, (SIZE as f32 - height * scale) / 2.0)
    };

    if bytes.starts_with(b"\x89PNG") {
        let source = tiny_skia::Pixmap::decode_png(&bytes).ok()?;

        let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };

        icon.draw_pixmap(0, 0, source.as_ref(), &paint, fit(source.width() as f32, source.height() as f32), None);
    } else {
        let tree = usvg::Tree::from_data(&bytes, &usvg::Options::default()).ok()?;

        let size = tree.size();

        resvg::render(&tree, fit(size.width(), size.height()), &mut icon.as_mut());
    }

    Some(icon)
}

/// Lays every pixel on the line between two colours, by how bright it was within this icon.
fn recolor(pixels: &mut [tiny_skia::PremultipliedColorU8], dark: [u8; 3], light: [u8; 3]) {
    let brightness = |pixel: tiny_skia::ColorU8| {
        (0.299 * f32::from(pixel.red()) + 0.587 * f32::from(pixel.green()) + 0.114 * f32::from(pixel.blue())) / 255.0
    };

    let mut seen: Vec<f32> =
        pixels.iter().filter(|pixel| pixel.alpha() > 128).map(|pixel| brightness(pixel.demultiply())).collect();

    seen.sort_by(f32::total_cmp);

    // a few stray pixels are not the range of an icon
    let at = |share: f32| seen.get((seen.len().saturating_sub(1) as f32 * share).round() as usize).copied().unwrap_or(0.0);

    let (low, high) = (at(0.02), at(0.98));

    let flat = high - low < 0.08;

    // dark icons would come out as dull spots, so the middle of each is brought to the same level
    let middle = ((at(0.5) - low) / (high - low).max(0.01)).clamp(0.05, 0.95);
    let bend = (0.6_f32.ln() / middle.ln()).clamp(0.4, 1.6);

    for pixel in pixels {
        let whole = pixel.demultiply();

        // an icon of a single colour is all foreground
        let part = if flat { 1.0 } else { ((brightness(whole) - low) / (high - low)).clamp(0.0, 1.0).powf(bend) };

        let tone = |index: usize| (f32::from(dark[index]) + (f32::from(light[index]) - f32::from(dark[index])) * part) as u8;

        *pixel = tiny_skia::ColorU8::from_rgba(tone(0), tone(1), tone(2), whole.alpha()).premultiply();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tinting_keeps_light_and_dark_apart() {
        let pixel = |level: u8, alpha: u8| tiny_skia::ColorU8::from_rgba(level, level, level, alpha).premultiply();

        let mut icon = [pixel(20, 255), pixel(240, 255), pixel(0, 0)];

        recolor(&mut icon, [10, 0, 0], [200, 100, 100]);

        assert_eq!((icon[0].red(), icon[1].red()), (10, 200));
        assert_eq!(icon[2].alpha(), 0);
    }

    #[test]
    fn a_plain_icon_takes_the_light_colour() {
        let mut icon = [tiny_skia::ColorU8::from_rgba(0, 0, 0, 255).premultiply()];

        recolor(&mut icon, [10, 0, 0], [200, 100, 100]);

        assert_eq!(icon[0].red(), 200);
    }
}
