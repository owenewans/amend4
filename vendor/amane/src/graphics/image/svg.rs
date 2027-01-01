use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};

use super::Bitmap;

/*
 * drawn once at a fixed size and then cached like any image; drawing the
 * paths again every frame cost a full launcher of icons most of its frame
 */
// one size for every svg; keying the cache by the shown size would sharpen a big svg that looks soft
const LONGEST_SIDE: f32 = 256.0;

// in pixels; something thinner would change too much when its edges move to the pixels
const LEAST_SNUG: f32 = 6.0;

pub fn rasterize(bytes: &[u8]) -> Option<Bitmap> {
    let tree = Tree::from_data(bytes, &Options::default()).ok()?;

    let size = tree.size();

    let scale = LONGEST_SIDE / size.width().max(size.height());

    let width = (size.width() * scale).ceil() as u32;
    let height = (size.height() * scale).ceil() as u32;

    // none for an svg with no size to draw at
    let mut pixmap = Pixmap::new(width, height)?;

    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );

    Some(plain(&pixmap))
}

/*
 * drawn for exactly these pixels; the edges of the drawing are moved to lie between pixels,
 * as hinting does with letters, or a straight edge would be a grey line
 */
pub fn exactly(bytes: &[u8], width: u32, height: u32) -> Option<Bitmap> {
    let tree = Tree::from_data(bytes, &Options::default()).ok()?;

    let size = tree.size();

    let scale = f32::min(width as f32 / size.width(), height as f32 / size.height());

    let drawn = tree.root().abs_stroke_bounding_box();

    let along = |start: f32, long: f32, whole: f32, room: u32| {
        let edge = (room as f32 - whole * scale) / 2.0;

        let (from, wide) = (start * scale, long * scale);

        let is_inside = from > -0.5 && from + wide < whole * scale + 0.5;

        if wide < LEAST_SNUG || !is_inside {
            return (scale, edge);
        }

        let snug = wide.round();
        let place = (edge + from + (wide - snug) / 2.0).round();

        (snug / long, place - start * snug / long)
    };

    let (across, x) = along(drawn.x(), drawn.width(), size.width(), width);
    let (down, y) = along(drawn.y(), drawn.height(), size.height(), height);

    let mut pixmap = Pixmap::new(width, height)?;

    resvg::render(
        &tree,
        Transform::from_row(across, 0.0, 0.0, down, x, y),
        &mut pixmap.as_mut(),
    );

    Some(plain(&pixmap))
}

fn plain(pixmap: &Pixmap) -> Bitmap {
    // tiny-skia keeps premultiplied alpha, a bitmap holds plain alpha
    let mut pixels = Vec::with_capacity(pixmap.data().len());

    for pixel in pixmap.pixels() {
        let plain = pixel.demultiply();

        pixels.extend([plain.red(), plain.green(), plain.blue(), plain.alpha()]);
    }

    Bitmap {
        width: pixmap.width(),
        height: pixmap.height(),
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edges_of_a_drawing_lie_between_pixels() {
        let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect x="3" y="1" width="14" height="18" fill="red"/></svg>"#;

        let image = exactly(bytes, 23, 23).expect("failed to draw the test svg");

        assert_eq!((image.width, image.height), (23, 23));

        let there: Vec<u8> = image.pixels.chunks_exact(4).map(|pixel| pixel[3]).collect();

        assert!(there.iter().all(|part| *part == 0 || *part == 255));
        assert_eq!(there.iter().filter(|part| **part == 255).count(), 16 * 21);
    }

    #[test]
    fn fills_the_longest_side() {
        let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red" fill-opacity="0.5"/></svg>"#;

        let image = rasterize(bytes).expect("failed to rasterize the test svg");

        assert_eq!((image.width, image.height), (256, 128));

        // plain alpha, not premultiplied
        assert_eq!(&image.pixels[0..4], &[255, 0, 0, 128]);
    }
}
