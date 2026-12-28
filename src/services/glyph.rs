//! Draws a letter of a colour font. Such a font holds pictures, layers of plain shapes, or whole
//! svg files, depending on who made it.

use resvg::{tiny_skia as skia, usvg};
use ttf_parser::colr::{ClipBox, CompositeMode, GradientExtend, Paint, Painter};
use ttf_parser::{Face, GlyphId, OutlineBuilder, RasterImageFormat, RgbaColor};

/// How wide and tall a drawn picture is. A picture out of the font keeps its own size.
const SIZE: u32 = 96;

/// The letter as a png file, or None when the font has no coloured one.
pub fn draw(font: &[u8], index: u32, letter: char) -> Option<Vec<u8>> {
    let face = Face::parse(font, index).ok()?;

    let glyph = face.glyph_index(letter)?;

    if face.is_color_glyph(glyph) {
        return layers(&face, glyph);
    }

    if let Some(picture) = svg(&face, glyph) {
        return Some(picture);
    }

    let picture = face.glyph_raster_image(glyph, u16::MAX)?;

    (picture.format == RasterImageFormat::PNG).then(|| picture.data.to_vec())
}

/// From the units of the font, where up is more, to the pixels of the picture.
fn placed(face: &Face, glyph: GlyphId) -> skia::Transform {
    let wide = f32::from(face.glyph_hor_advance(glyph).unwrap_or(face.units_per_em()));

    let (top, bottom) = (f32::from(face.ascender()), f32::from(face.descender()));

    let scale = SIZE as f32 / wide.max(top - bottom).max(1.0);

    skia::Transform::from_translate(-wide / 2.0, -(top + bottom) / 2.0)
        .post_scale(scale, -scale)
        .post_translate(SIZE as f32 / 2.0, SIZE as f32 / 2.0)
}

fn svg(face: &Face, glyph: GlyphId) -> Option<Vec<u8>> {
    let file = face.glyph_svg_image(glyph)?;

    let tree = usvg::Tree::from_data(file.data, &usvg::Options::default()).ok()?;

    let mut picture = skia::Pixmap::new(SIZE, SIZE)?;

    // here up is less
    let place = placed(face, glyph).pre_scale(1.0, -1.0);

    if file.start_glyph_id == file.end_glyph_id {
        resvg::render(&tree, place, &mut picture.as_mut());
    } else {
        let part = tree.node_by_id(&format!("glyph{}", glyph.0))?;

        // resvg moves the part to the corner
        let corner = part.abs_layer_bounding_box()?;

        resvg::render_node(part, place.pre_translate(corner.x(), corner.y()), &mut picture.as_mut())?;
    }

    picture.encode_png().ok()
}

fn layers(face: &Face, glyph: GlyphId) -> Option<Vec<u8>> {
    let mut canvas = Canvas {
        face,
        layers: vec![(skia::Pixmap::new(SIZE, SIZE)?, skia::BlendMode::SourceOver)],
        clips: Vec::new(),
        places: vec![placed(face, glyph)],
        outline: None,
    };

    face.paint_color_glyph(glyph, 0, RgbaColor::new(0, 0, 0, 255), &mut canvas)?;

    canvas.layers.swap_remove(0).0.encode_png().ok()
}

struct Canvas<'a> {
    face: &'a Face<'a>,
    /// What is drawn on, from the bottom up, and how each is laid on the one below.
    layers: Vec<(skia::Pixmap, skia::BlendMode)>,
    /// Each one is what is left of the one before.
    clips: Vec<skia::Mask>,
    places: Vec<skia::Transform>,
    outline: Option<skia::Path>,
}

impl Canvas<'_> {
    fn place(&self) -> skia::Transform {
        self.places.last().copied().unwrap_or_default()
    }

    fn clip(&mut self, shape: Option<skia::Path>) {
        let mut left = self.clips.last().cloned();

        let clip = shape.and_then(|shape| {
            let whole = skia::Transform::identity();

            match &mut left {
                Some(left) => left.intersect_path(&shape, skia::FillRule::Winding, true, whole),
                None => {
                    let mut fresh = skia::Mask::new(SIZE, SIZE)?;

                    fresh.fill_path(&shape, skia::FillRule::Winding, true, whole);

                    left = Some(fresh);
                }
            }

            left
        });

        // nothing gets through a shape that is empty
        self.clips.extend(clip.or_else(|| skia::Mask::new(SIZE, SIZE)));
    }

    fn shader(&self, paint: &Paint) -> Option<skia::Shader<'static>> {
        let place = self.place();

        match paint {
            Paint::Solid(ink) => Some(skia::Shader::SolidColor(color(*ink))),
            Paint::LinearGradient(line) => {
                let (stops, from, to) = stops(line.stops(0, self.face.variation_coordinates()))?;

                let (start, end) = across((line.x0, line.y0), (line.x1, line.y1), (line.x2, line.y2));

                skia::LinearGradient::new(at(start, end, from), at(start, end, to), stops, spread(line.extend), place)
            }
            Paint::RadialGradient(ring) => {
                let (stops, from, to) = stops(ring.stops(0, self.face.variation_coordinates()))?;

                let (start, end) = ((ring.x0, ring.y0), (ring.x1, ring.y1));

                let radius = |share: f32| (ring.r0 + (ring.r1 - ring.r0) * share).max(0.0);

                let (first, last) = (at(start, end, from), at(start, end, to));

                skia::RadialGradient::new(first, radius(from), last, radius(to), stops, spread(ring.extend), place)
            }
            Paint::SweepGradient(turn) => {
                let (stops, from, to) = stops(turn.stops(0, self.face.variation_coordinates()))?;

                // 1 is half a turn, and the font counts from the left
                let angle = |share: f32| (turn.start_angle + (turn.end_angle - turn.start_angle) * share) * 180.0 + 180.0;

                let center = skia::Point::from_xy(turn.center_x, turn.center_y);

                skia::SweepGradient::new(center, angle(from), angle(to), stops, spread(turn.extend), place)
            }
        }
    }
}

impl<'a> Painter<'a> for Canvas<'_> {
    fn outline_glyph(&mut self, glyph: GlyphId) {
        let mut outline = Outline(skia::PathBuilder::new());

        let place = self.place();

        self.outline = self
            .face
            .outline_glyph(glyph, &mut outline)
            .and_then(|_| outline.0.finish())
            .and_then(|path| path.transform(place));
    }

    fn paint(&mut self, paint: Paint<'a>) {
        let Some(shader) = self.shader(&paint) else {
            return;
        };

        // a colour alone fills the outline, and inside of a clip it fills all of it
        let shape = match self.outline.take() {
            Some(outline) => Some(outline),
            None if self.clips.is_empty() => None,
            None => skia::Rect::from_xywh(0.0, 0.0, SIZE as f32, SIZE as f32).map(skia::PathBuilder::from_rect),
        };

        let (Some(shape), Some((layer, _))) = (shape, self.layers.last_mut()) else {
            return;
        };

        let paint = skia::Paint { shader, ..Default::default() };

        layer.fill_path(&shape, &paint, skia::FillRule::Winding, skia::Transform::identity(), self.clips.last());
    }

    fn push_clip(&mut self) {
        let outline = self.outline.take();

        self.clip(outline);
    }

    fn push_clip_box(&mut self, edges: ClipBox) {
        let place = self.place();

        let shape = skia::Rect::from_ltrb(edges.x_min, edges.y_min, edges.x_max, edges.y_max)
            .and_then(|edges| skia::PathBuilder::from_rect(edges).transform(place));

        self.clip(shape);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        self.layers.extend(skia::Pixmap::new(SIZE, SIZE).map(|layer| (layer, blend(mode))));
    }

    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }

        if let Some((layer, blend_mode)) = self.layers.pop()
            && let Some((below, _)) = self.layers.last_mut()
        {
            let paint = skia::PixmapPaint { blend_mode, ..Default::default() };

            below.draw_pixmap(0, 0, layer.as_ref(), &paint, skia::Transform::identity(), self.clips.last());
        }
    }

    fn push_transform(&mut self, by: ttf_parser::Transform) {
        self.places.push(self.place().pre_concat(skia::Transform::from_row(by.a, by.b, by.c, by.d, by.e, by.f)));
    }

    fn pop_transform(&mut self) {
        self.places.pop();
    }
}

struct Outline(skia::PathBuilder);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

fn color(ink: RgbaColor) -> skia::Color {
    skia::Color::from_rgba8(ink.red, ink.green, ink.blue, ink.alpha)
}

/// The colours in order, spread over all of 0 to 1, and where the first and the last one were.
fn stops(found: impl Iterator<Item = ttf_parser::colr::ColorStop>) -> Option<(Vec<skia::GradientStop>, f32, f32)> {
    let mut found: Vec<_> = found.collect();

    found.sort_by(|one, other| one.stop_offset.total_cmp(&other.stop_offset));

    let (from, to) = (found.first()?.stop_offset, found.last()?.stop_offset);

    let long = if to > from { to - from } else { 1.0 };

    let stops = found.iter().map(|stop| skia::GradientStop::new((stop.stop_offset - from) / long, color(stop.color))).collect();

    Some((stops, from, to))
}

type Point = (f32, f32);

fn at(start: Point, end: Point, share: f32) -> skia::Point {
    skia::Point::from_xy(start.0 + (end.0 - start.0) * share, start.1 + (end.1 - start.1) * share)
}

/// A font may slant a gradient with a third point: the colours then run along the line from the
/// first to the third one, so what counts is how far the second one lies off that line.
fn across(first: Point, second: Point, third: Point) -> (Point, Point) {
    let side = (third.1 - first.1, first.0 - third.0);

    let long = side.0 * side.0 + side.1 * side.1;

    if long == 0.0 {
        return (first, second);
    }

    let far = ((second.0 - first.0) * side.0 + (second.1 - first.1) * side.1) / long;

    (first, (first.0 + side.0 * far, first.1 + side.1 * far))
}

fn spread(extend: GradientExtend) -> skia::SpreadMode {
    match extend {
        GradientExtend::Pad => skia::SpreadMode::Pad,
        GradientExtend::Repeat => skia::SpreadMode::Repeat,
        GradientExtend::Reflect => skia::SpreadMode::Reflect,
    }
}

fn blend(mode: CompositeMode) -> skia::BlendMode {
    macro_rules! same {
        ($($name:ident),+ $(,)?) => {
            match mode { $(CompositeMode::$name => skia::BlendMode::$name),+ }
        };
    }

    same!(
        Clear, Source, Destination, SourceOver, DestinationOver, SourceIn, DestinationIn, SourceOut, DestinationOut,
        SourceAtop, DestinationAtop, Xor, Plus, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight,
        SoftLight, Difference, Exclusion, Multiply, Hue, Saturation, Color, Luminosity,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slanted_gradients_are_straightened() {
        // the third point straight up: the second one only counts sideways
        let (start, end) = across((0.0, 0.0), (10.0, 5.0), (0.0, 8.0));

        assert_eq!(start, (0.0, 0.0));
        assert!((end.0 - 10.0).abs() < 1e-4 && end.1.abs() < 1e-4, "{end:?}");

        assert_eq!(across((1.0, 1.0), (4.0, 1.0), (1.0, 1.0)), ((1.0, 1.0), (4.0, 1.0)));
    }

    #[test]
    fn colours_are_put_in_order() {
        let stop = |at, red| ttf_parser::colr::ColorStop { stop_offset: at, color: RgbaColor::new(red, 0, 0, 255) };

        let (stops, from, to) = stops([stop(1.5, 9), stop(0.5, 3)].into_iter()).unwrap();

        assert_eq!((from, to, stops.len()), (0.5, 1.5, 2));
        assert_eq!(stops[0], skia::GradientStop::new(0.0, skia::Color::from_rgba8(3, 0, 0, 255)));
        assert_eq!(stops[1], skia::GradientStop::new(1.0, skia::Color::from_rgba8(9, 0, 0, 255)));
    }

    /// `AMEND4_EMOJI=font.ttf:font.ttf` puts a few letters of each into the temporary folder.
    #[test]
    #[ignore = "needs fonts"]
    fn sheet() {
        for (index, path) in std::env::var("AMEND4_EMOJI").unwrap().split(':').enumerate() {
            let font = std::fs::read(path).unwrap();

            let mut sheet = skia::Pixmap::new(SIZE * 10, SIZE * 2).unwrap();

            sheet.fill(skia::Color::from_rgba8(30, 30, 36, 255));

            for (at, letter) in "😀😍🥳🐱🌈🍕🚀🎉🔥💜⏰🎧🦊🌍🏀🧁🔮⚡▪❤".chars().enumerate() {
                let Some(picture) = draw(&font, 0, letter) else {
                    println!("{path} has no {letter}");

                    continue;
                };

                let picture = skia::Pixmap::decode_png(&picture).unwrap();

                let scale = SIZE as f32 / picture.width().max(picture.height()) as f32;

                let place = skia::Transform::from_scale(scale, scale)
                    .post_translate((at as u32 % 10 * SIZE) as f32, (at as u32 / 10 * SIZE) as f32);

                let paint = skia::PixmapPaint { quality: skia::FilterQuality::Bilinear, ..Default::default() };

                sheet.draw_pixmap(0, 0, picture.as_ref(), &paint, place, None);
            }

            sheet.save_png(std::env::temp_dir().join(format!("emoji-{index}.png"))).unwrap();
        }
    }
}
