//! Outlines rectangles cannot make: the Material 3 Expressive shapes, wavy progress and the
//! bar's concave corners.
//!
//! Every shape is described by how far its edge is from the middle in each direction. That is
//! enough for all the ones used here, and lets any of them turn into any other by blending.

use std::f32::consts::{PI, TAU};

use amane::{Canvas, Cap, Color, Path, Shape, shapes};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Form {
    Circle,
    /// Soft lobes all around, like the edge of a biscuit.
    Cookie(u32),
    /// Lobes that are pointed rather than round, like a sun with rays.
    Sunny(u32),
    /// Round leaves that meet in the middle.
    Clover(u32),
    /// A polygon with soft corners.
    Polygon(u32),
    /// A capsule leaning to the right.
    Pill,
}

impl Form {
    /// The distance to the edge towards `angle`, clockwise from the top, at most 1.
    fn reach(self, angle: f32) -> f32 {
        match self {
            Form::Circle => 1.0,
            Form::Cookie(lobes) => {
                let depth = 0.55 / lobes as f32;

                (1.0 + depth * (angle * lobes as f32).cos()) / (1.0 + depth)
            }
            Form::Sunny(rays) => {
                let wave = 0.5 + 0.5 * (angle * rays as f32).cos();

                0.8 + 0.2 * wave.powf(1.5)
            }
            Form::Clover(leaves) => {
                // the far side of whichever leaf reaches furthest this way
                let turn = TAU / leaves as f32;
                let away = (angle + turn / 2.0).rem_euclid(turn) - turn / 2.0;

                let radius = (turn / 2.0).sin().max(0.38) * 0.72;
                let middle = 1.0 - radius;

                let side = middle * away.sin();

                middle * away.cos() + (radius * radius - side * side).max(0.0).sqrt()
            }
            Form::Polygon(sides) => {
                // a high norm over the sides is a polygon with its corners worn down
                let sum: f32 = (0..sides)
                    .map(|side| {
                        let towards = angle - (side as f32 + 0.5) * TAU / sides as f32;

                        towards.cos().max(0.0).powi(9)
                    })
                    .sum();

                let corner: f32 = (0..sides).map(|side| ((side as f32 + 0.5) * TAU / sides as f32).cos().max(0.0).powi(9)).sum();

                (corner / sum).powf(1.0 / 9.0)
            }
            Form::Pill => {
                let angle = angle - PI / 4.0;

                let (half, length) = (0.62, 1.0 - 0.62);

                let (sin, cos) = (angle.sin().abs(), angle.cos().abs());

                // the straight side, or the round end when the ray leaves past it
                if sin > 0.0 && half / sin * cos <= length {
                    half / sin
                } else {
                    let across = length * sin;

                    length * cos + (half * half - across * across).max(0.0).sqrt()
                }
            }
        }
    }
}

impl Form {
    /// What stands for it in a shader: its kind, and how many lobes, rays or leaves it has.
    pub fn code(self) -> (f32, f32) {
        match self {
            Form::Cookie(lobes) => (1.0, lobes as f32),
            Form::Sunny(rays) => (2.0, rays as f32),
            Form::Clover(leaves) => (3.0, leaves as f32),
            Form::Circle | Form::Polygon(_) | Form::Pill => (0.0, 0.0),
        }
    }

    /// The distance to the edge where that is the closest to the middle.
    pub fn least(self) -> f32 {
        const STEPS: u32 = 360;

        (0..STEPS).map(|step| self.reach(step as f32 / STEPS as f32 * TAU)).fold(1.0, f32::min)
    }
}

/// The outline of a shape `size` across, on its way from one form to another.
fn outline(from: Form, to: Form, amount: f32, middle: (f32, f32), size: f32, turn: f32) -> Path {
    const STEPS: u32 = 144;

    let mut path = Path::new();

    for step in 0..STEPS {
        let angle = step as f32 / STEPS as f32 * TAU;

        let first = from.reach(angle);
        let reach = (first + (to.reach(angle) - first) * amount) * size / 2.0;

        let angle = angle + turn.to_radians();

        let (x, y) = (middle.0 + reach * angle.sin(), middle.1 - reach * angle.cos());

        path = if step == 0 { path.move_to(x, y) } else { path.line_to(x, y) };
    }

    path.close()
}

pub fn shape(form: Form, size: f32, turn: f32, color: Color) -> Canvas {
    morph(form, form, 0.0, size, turn, color)
}

/// A shape part of the way from one form to another.
pub fn morph(from: Form, to: Form, amount: f32, size: f32, turn: f32, color: Color) -> Canvas {
    let path = outline(from, to, amount, (size / 2.0, size / 2.0), size, turn);

    Canvas::new().width(size).height(size).shapes(shapes![path.fill(color)])
}

/// Adds a form to a drawing with several parts.
pub fn form_at(form: Form, middle: (f32, f32), size: f32, turn: f32) -> Path {
    outline(form, form, 0.0, middle, size, turn)
}

/// How a wavy indicator is drawn.
#[derive(Clone, Copy)]
pub struct Wave {
    pub stroke: f32,
    /// How far the line swings to each side; 0 draws it straight.
    pub swing: f32,
    /// The length of one wave.
    pub length: f32,
    /// How far the wave has travelled, in waves.
    pub phase: f32,
}

/// The Material wavy progress ring. The done part ripples, the rest is a plain arc.
pub fn wavy_ring(size: f32, value: f32, wave: Wave, front: Color, back: Color) -> Canvas {
    let middle = size / 2.0;
    let radius = middle - wave.stroke / 2.0 - wave.swing;

    let value = value.clamp(0.0, 1.0);

    // round ends stick out by half a stroke each, and a gap as wide as the stroke stays between
    let gap = (wave.stroke * 2.0 / radius).to_degrees();

    let done = (value * 360.0).clamp(0.5, 360.0);
    let left = 360.0 - done - gap * 2.0;

    // a whole number of waves, so the ends of a full ring meet
    let waves = (TAU * radius / wave.length).round().max(3.0);

    // the wave grows out of the start and dies down before the end
    let steps = (done / 2.0).ceil().max(2.0) as u32;

    let mut path = Path::new();

    for step in 0..=steps {
        let degrees = done * step as f32 / steps as f32;
        let angle = degrees.to_radians();

        let ends = if value >= 0.999 { 1.0 } else { (degrees.min(done - degrees) / 14.0).clamp(0.0, 1.0) };

        let reach = radius + wave.swing * ends * (angle * waves - wave.phase * TAU).sin();

        let (x, y) = (middle + reach * angle.sin(), middle - reach * angle.cos());

        path = if step == 0 { path.move_to(x, y) } else { path.line_to(x, y) };
    }

    let mut drawing: Vec<Box<dyn Shape>> = Vec::new();

    if left > 1.0 {
        drawing.push(Box::new(
            amane::Arc::new()
                .center(middle, middle)
                .radius(radius)
                .start(done + gap)
                .sweep(left)
                .cap(Cap::Round)
                .stroke(wave.stroke, back),
        ));
    }

    drawing.push(Box::new(path.cap(Cap::Round).stroke(wave.stroke, front)));

    Canvas::new().width(size).height(size).shapes(drawing)
}

/// A line that ripples from `0` to `width`, vertically centred in `height`.
pub fn wavy_line(width: f32, height: f32, wave: Wave, color: Color) -> Canvas {
    let path = ripples(width, wave, |along, aside| (along, height / 2.0 + aside));

    Canvas::new().width(width).height(height).shapes(shapes![path.cap(Cap::Round).stroke(wave.stroke, color)])
}

/// The same line standing up, from the bottom to the top.
pub fn wavy_column(width: f32, height: f32, wave: Wave, color: Color) -> Canvas {
    let path = ripples(height, wave, |along, aside| (width / 2.0 + aside, height - along));

    Canvas::new().width(width).height(height).shapes(shapes![path.cap(Cap::Round).stroke(wave.stroke, color)])
}

fn ripples(length: f32, wave: Wave, place: impl Fn(f32, f32) -> (f32, f32)) -> Path {
    let (from, to) = (wave.stroke / 2.0, (length - wave.stroke / 2.0).max(wave.stroke / 2.0 + 0.1));

    let steps = ((to - from) / 2.0).ceil().max(1.0) as u32;

    let mut path = Path::new();

    for step in 0..=steps {
        let x = from + (to - from) * step as f32 / steps as f32;

        // settles before the handle, so the two meet in the middle
        let ends = ((to - x) / 12.0).clamp(0.0, 1.0);

        let (x, y) = place(x, wave.swing * ends * ((x / wave.length - wave.phase) * TAU).sin());

        path = if step == 0 { path.move_to(x, y) } else { path.line_to(x, y) };
    }

    path
}

/// A card filled to `value` with a surface that ripples. A second, fainter wave runs behind it.
pub fn liquid(width: f32, height: f32, value: f32, phase: f32, front: Color, behind: Color) -> Canvas {
    const SWING: f32 = 5.0;

    let value = value.clamp(0.0, 1.0);

    // stays inside the card when it is almost empty or full
    let swing = SWING.min(height * value * 0.5).min(height * (1.0 - value) * 0.5 + 1.0);
    let level = height * (1.0 - value);

    let surface = |shift: f32, lift: f32| {
        let steps = (width / 3.0).ceil() as u32;

        let mut path = Path::new().move_to(0.0, height);

        for step in 0..=steps {
            let x = width * step as f32 / steps as f32;

            // one and a half waves across, so the card never looks symmetrical
            path = path.line_to(x, level - lift + swing * ((x / width * 1.5 + shift) * TAU).sin());
        }

        path.line_to(width, height).close()
    };

    Canvas::new()
        .width(width)
        .height(height)
        .shapes(shapes![surface(0.45 - phase, swing * 0.7).fill(behind), surface(phase, 0.0).fill(front)])
}

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Fills the corner of a square outside a quarter circle, so two straight edges meet in a curve.
pub fn inner_corner(size: f32, side: Side, color: Color) -> Canvas {
    // how far a cubic's handles reach to follow a quarter circle
    let bend = size * 0.552_284_8;

    // drawn for the top left, then mirrored
    let at = |x: f32, y: f32| match side {
        Side::TopLeft => (x, y),
        Side::TopRight => (size - x, y),
        Side::BottomLeft => (x, size - y),
        Side::BottomRight => (size - x, size - y),
    };

    let (corner, right, down) = (at(0.0, 0.0), at(size, 0.0), at(0.0, size));
    let (first, second) = (at(size - bend, 0.0), at(0.0, size - bend));

    let path = Path::new()
        .move_to(corner.0, corner.1)
        .line_to(right.0, right.1)
        .cubic_to(first.0, first.1, second.0, second.1, down.0, down.1)
        .close();

    Canvas::new().width(size).height(size).shapes(shapes![path.fill(color)])
}

/// A line graph of values from 0 to 1, filled underneath.
pub fn graph(values: &[f32], slots: usize, width: f32, height: f32, line: Color, under: Color) -> Canvas {
    let canvas = Canvas::new().width(width).height(height);

    if values.len() < 2 {
        return canvas;
    }

    let step = width / (slots.max(2) - 1) as f32;
    let start = width - step * (values.len() - 1) as f32;

    let point = |index: usize| {
        let value = values[index].clamp(0.0, 1.0);

        (start + step * index as f32, 1.5 + (height - 3.0) * (1.0 - value))
    };

    let (x, y) = point(0);

    let mut stroke = Path::new().move_to(x, y);
    let mut area = Path::new().move_to(x, height).line_to(x, y);

    for index in 1..values.len() {
        let (x, y) = point(index);

        stroke = stroke.line_to(x, y);
        area = area.line_to(x, y);
    }

    canvas.shapes(shapes![area.line_to(width, height).close().fill(under), stroke.stroke(2.0, line)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_fits_its_box_and_touches_it() {
        let forms = [
            Form::Circle,
            Form::Cookie(4),
            Form::Cookie(9),
            Form::Sunny(8),
            Form::Clover(4),
            Form::Clover(8),
            Form::Polygon(5),
            Form::Pill,
        ];

        for form in forms {
            let reach = (0..720).map(|step| form.reach(step as f32 / 720.0 * TAU));

            let furthest = reach.clone().fold(0.0, f32::max);
            let nearest = reach.fold(1.0, f32::min);

            assert!((0.97..=1.03).contains(&furthest), "{form:?} reaches {furthest}");
            assert!(nearest > 0.4, "{form:?} is cut to {nearest}");
        }
    }
}
