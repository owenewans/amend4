//! Draws an icon anew: in other colours, on a tile, or without what it stands on.

use std::fs;
use std::path::Path;

use resvg::{tiny_skia, usvg};

use super::plate::{Icon, Kind, brightness, chroma};

/// How large an icon is drawn to be looked at, and how large what comes of it is kept.
const DRAWN: u32 = 256;
pub const SIZE: usize = 128;

/// How much of a tile a drawing takes that brings no plate of its own, and one in a single colour, which
/// needs more air around it.
pub const PART: f32 = 0.74;
const INKED: f32 = 0.66;

pub type Tone = [u8; 3];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Look {
    /// All of it between two colours, the first where it is dark.
    Tones(Tone, Tone),
    /// On a tile, in its own colours. The ground around the tile is dark, or light.
    Own(bool),
    /// On a tile, in a single colour.
    Tile(Tone),
    /// Without what it stands on, for a place that is a plate already. In this colour when it has none
    /// of its own, or always.
    Sign(Tone, bool),
}

pub fn load(path: &Path) -> Option<Icon> {
    let bytes = fs::read(path).ok()?;

    let mut icon = tiny_skia::Pixmap::new(DRAWN, DRAWN)?;

    let fit = |width: f32, height: f32| {
        let scale = DRAWN as f32 / width.max(height);

        tiny_skia::Transform::from_scale(scale, scale)
            .post_translate((DRAWN as f32 - width * scale) / 2.0, (DRAWN as f32 - height * scale) / 2.0)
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

    let pixels = icon.pixels().iter().map(|pixel| {
        let pixel = pixel.demultiply();

        [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()].map(|value| f32::from(value) / 255.0)
    });

    Some(Icon { size: DRAWN as usize, pixels: pixels.collect() })
}

/// An icon with this look, and whether it brings the plate of its tile.
pub fn on_plate(sign: &[u8], plate: Tone) -> Option<Vec<u8>> {
    const EDGE: f32 = 0.08;

    let sign = tiny_skia::Pixmap::decode_png(sign).ok()?;

    let whole = SIZE as f32;
    let plate = format!("#{:02x}{:02x}{:02x}", plate[0], plate[1], plate[2]);

    let tile = usvg::Tree::from_str(
        &format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\"><rect x=\"5\" y=\"5\" width=\"54\" height=\"54\" rx=\"16\" fill=\"{plate}\"/></svg>"),
        &usvg::Options::default(),
    )
    .ok()?;

    let mut icon = tiny_skia::Pixmap::new(SIZE as u32, SIZE as u32)?;

    resvg::render(&tile, tiny_skia::Transform::from_scale(whole / 64.0, whole / 64.0), &mut icon.as_mut());

    let scale = whole * (1.0 - EDGE * 2.0) / sign.width() as f32;

    let fine = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };

    icon.draw_pixmap(0, 0, sign.as_ref(), &fine, tiny_skia::Transform::from_scale(scale, scale).post_translate(whole * EDGE, whole * EDGE), None);

    icon.encode_png().ok()
}

pub fn draw(icon: &Icon, look: Look) -> Option<(tiny_skia::Pixmap, bool)> {
    match look {
        Look::Tones(dark, light) => {
            let shades = Shades::of(icon, true);

            let whole = |x: f32, y: f32| {
                let [red, green, blue, there] = icon.at((x * icon.size as f32, y * icon.size as f32));

                let part = shades.part([red, green, blue]);

                let [red, green, blue] = [0, 1, 2].map(|index| {
                    let (dark, light) = (f32::from(dark[index]), f32::from(light[index]));

                    (dark + (light - dark) * part) / 255.0
                });

                [red, green, blue, there]
            };

            Some((paint(whole)?, false))
        }
        Look::Own(dark) => match icon.kind() {
            Kind::Plated(plate) if plate.is_lost(dark) => {
                let drawing = icon.lifted(&plate);

                let place = Place::of(&drawing, PART)?;

                Some((paint(|x, y| drawing.at(place.spot(x, y)))?, false))
            }
            Kind::Plated(plate) => Some((paint(|x, y| icon.squared(&plate, x, y))?, true)),
            Kind::Square(outline) => Some((paint(|x, y| icon.spread(&outline, x, y))?, true)),
            Kind::Free => {
                let place = Place::of(icon, PART)?;

                Some((paint(|x, y| icon.at(place.spot(x, y)))?, false))
            }
        },
        Look::Tile(ink) => match icon.kind() {
            Kind::Plated(plate) => {
                let place = Place::of(&icon.lifted(&plate), INKED)?;

                let drawing = icon.raised(&plate);

                let inked = Inked { icon: &drawing, shades: None, ink };

                Some((paint(|x, y| inked.at(place.spot(x, y)))?, false))
            }
            // from the colour of the tile to the ink, like a photograph
            Kind::Square(outline) => {
                let shades = Shades::of(icon, is_light(ink));

                let whole = |x: f32, y: f32| {
                    let [red, green, blue, _] = icon.spread(&outline, x, y);

                    let [first, second, third] = ink.map(|value| f32::from(value) / 255.0);

                    [first, second, third, 0.9 * shades.part([red, green, blue])]
                };

                Some((paint(whole)?, false))
            }
            Kind::Free => {
                let place = Place::of(icon, INKED)?;

                let inked = Inked::new(icon, ink);

                Some((paint(|x, y| inked.at(place.spot(x, y)))?, false))
            }
        },
        Look::Sign(ink, always) => {
            let plate = match icon.kind() {
                Kind::Plated(plate) => Some(plate),
                _ => None,
            };

            let drawing = plate.as_ref().map_or_else(|| icon.clone(), |plate| icon.lifted(plate));

            let place = Place::of(&drawing, 1.0)?;

            if !always && !is_plain(&drawing, ink) {
                return Some((paint(|x, y| drawing.at(place.spot(x, y)))?, false));
            }

            let raised = plate.map(|plate| icon.raised(&plate));

            let inked = match &raised {
                Some(icon) => Inked { icon, shades: None, ink },
                None => Inked::new(&drawing, ink),
            };

            Some((paint(|x, y| inked.at(place.spot(x, y)))?, false))
        }
    }
}

/// Where a drawing goes in its square: in the middle, as large as it may be.
struct Place {
    middle: (f32, f32),
    /// Half of the square, in pixels of the drawing.
    reach: f32,
}

impl Place {
    fn of(icon: &Icon, part: f32) -> Option<Self> {
        // what is only a third there may be the other half of a sign, a shadow is less than that
        let (left, top, right, bottom) = icon.bounds(0.25)?;

        // a dot stays a dot
        let wide = (right - left).max(bottom - top).max(icon.size as f32 * 0.35);

        Some(Self { middle: ((left + right) / 2.0, (top + bottom) / 2.0), reach: wide / part / 2.0 })
    }

    fn spot(&self, x: f32, y: f32) -> (f32, f32) {
        (self.middle.0 + (x * 2.0 - 1.0) * self.reach, self.middle.1 + (y * 2.0 - 1.0) * self.reach)
    }
}

/// How bright the parts of an icon are, or how dark, compared with each other.
struct Shades {
    bright: bool,
    low: f32,
    high: f32,
    bend: f32,
}

impl Shades {
    fn of(icon: &Icon, bright: bool) -> Self {
        let level = |[red, green, blue, _]: &[f32; 4]| level([*red, *green, *blue], bright);

        let mut seen: Vec<f32> = icon.pixels.iter().filter(|pixel| pixel[3] > 0.5).map(level).collect();

        seen.sort_by(f32::total_cmp);

        // a few stray pixels are not the range of an icon
        let at = |share: f32| seen.get((seen.len().saturating_sub(1) as f32 * share).round() as usize).copied().unwrap_or(0.0);

        let (low, high) = (at(0.02), at(0.98));

        // dark icons would come out as dull spots, so the middle of each is brought to the same level
        let middle = ((at(0.5) - low) / (high - low).max(0.01)).clamp(0.05, 0.95);

        Self { bright, low, high, bend: (0.6_f32.ln() / middle.ln()).clamp(0.4, 1.6) }
    }

    /// From 0 to 1. An icon of a single colour is all foreground.
    fn part(&self, color: [f32; 3]) -> f32 {
        if self.high - self.low < 0.08 {
            return 1.0;
        }

        ((level(color, self.bright) - self.low) / (self.high - self.low)).clamp(0.0, 1.0).powf(self.bend)
    }
}

fn level(color: [f32; 3], bright: bool) -> f32 {
    if bright { brightness(color) } else { 1.0 - brightness(color) }
}

fn is_light(ink: Tone) -> bool {
    brightness(ink.map(|value| f32::from(value) / 255.0)) > 0.5
}

/// A drawing in a single colour, thinner where the drawing is less like it.
struct Inked<'a> {
    icon: &'a Icon,
    shades: Option<Shades>,
    ink: Tone,
}

impl<'a> Inked<'a> {
    fn new(icon: &'a Icon, ink: Tone) -> Self {
        Self { icon, shades: Some(Shades::of(icon, is_light(ink))), ink }
    }

    fn at(&self, place: (f32, f32)) -> [f32; 4] {
        let [red, green, blue, there] = self.icon.at(place);

        let [first, second, third] = self.ink.map(|value| f32::from(value) / 255.0);

        let thick = self.shades.as_ref().map_or(1.0, |shades| 0.35 + 0.65 * shades.part([red, green, blue]));

        [first, second, third, there * thick]
    }
}

/// Whether a drawing has no colour of its own, or none that would be seen next to such an ink.
fn is_plain(icon: &Icon, ink: Tone) -> bool {
    let (mut sum, mut all) = ([0.0; 2], 0.0);

    for [red, green, blue, there] in &icon.pixels {
        let color = [*red, *green, *blue];

        sum[0] += chroma(color) * there;
        sum[1] += brightness(color) * there;
        all += there;
    }

    let [colorful, bright] = sum.map(|value: f32| value / f32::max(all, 1.0));

    colorful < 0.12 || if is_light(ink) { bright < 0.3 } else { bright > 0.8 }
}

/// Draws a picture point by point. It is asked for the colour at places from 0 to 1.
fn paint(color: impl Fn(f32, f32) -> [f32; 4]) -> Option<tiny_skia::Pixmap> {
    let mut made = tiny_skia::Pixmap::new(SIZE as u32, SIZE as u32)?;

    for (index, pixel) in made.pixels_mut().iter_mut().enumerate() {
        let mut sum = [0.0; 4];

        for (across, down) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            let place = |pixel: usize, inside: f32| (pixel as f32 + inside) / SIZE as f32;

            let [red, green, blue, there] = color(place(index % SIZE, across), place(index / SIZE, down));

            for (sum, value) in sum.iter_mut().zip([red * there, green * there, blue * there, there]) {
                *sum += value / 4.0;
            }
        }

        let there = sum[3].max(0.0001);

        let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;

        *pixel = tiny_skia::ColorU8::from_rgba(byte(sum[0] / there), byte(sum[1] / there), byte(sum[2] / there), byte(sum[3])).premultiply();
    }

    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(levels: &[(f32, f32)]) -> Icon {
        let size = 32;

        // stripes from left to right, each as bright and as much there as it says
        let pixels = (0..size * size).map(|index| {
            let (level, there) = levels[index % size * levels.len() / size];

            [level, level, level, there]
        });

        Icon { size, pixels: pixels.collect() }
    }

    fn at(made: &tiny_skia::Pixmap, x: u32) -> tiny_skia::ColorU8 {
        made.pixel(x, SIZE as u32 / 2).unwrap().demultiply()
    }

    #[test]
    fn tinting_keeps_light_and_dark_apart() {
        let (made, full) = draw(&plain(&[(0.1, 1.0), (0.95, 1.0), (0.0, 0.0)]), Look::Tones([10, 0, 0], [200, 100, 100])).unwrap();

        assert!(!full);
        assert_eq!((at(&made, 20).red(), at(&made, 64).red(), at(&made, 110).alpha()), (10, 200, 0));
    }

    #[test]
    fn a_plain_icon_takes_the_light_colour() {
        let (made, _) = draw(&plain(&[(0.0, 1.0)]), Look::Tones([10, 0, 0], [200, 100, 100])).unwrap();

        assert_eq!(at(&made, 64).red(), 200);
    }

    #[test]
    fn a_white_sign_is_drawn_in_the_ink() {
        let (made, _) = draw(&plain(&[(1.0, 1.0)]), Look::Sign([30, 40, 50], false)).unwrap();

        let pixel = at(&made, 64);

        assert_eq!((pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()), (30, 40, 50, 255));
    }

    #[test]
    fn a_drawing_leaves_room_on_its_tile() {
        let (made, full) = draw(&plain(&[(0.0, 0.0), (0.5, 1.0), (0.0, 0.0)]), Look::Own(true)).unwrap();

        assert!(!full);
        assert_eq!((at(&made, 8).alpha(), at(&made, 64).alpha()), (0, 255));
    }
}
