//! Weather, drawn from Material shapes in colours one knows it by. One-colour glyphs are too thin
//! to tell apart at a glance, so these take their place wherever the weather itself is shown.

use std::f32::consts::{PI, TAU};

use amane::{Canvas, Cap, Circle, Color, Line, Path, Shape};

use crate::theme::{Scheme, alpha, luminance, mix};

use super::shapes::{Form, form_at};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Clear,
    Broken,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Thunder,
}

fn kind(code: u32) -> Kind {
    match code {
        0 => Kind::Clear,
        1 | 2 => Kind::Broken,
        45 | 48 => Kind::Fog,
        51..=67 | 80..=82 => Kind::Rain,
        71..=77 | 85 | 86 => Kind::Snow,
        95..=99 => Kind::Thunder,
        _ => Kind::Cloudy,
    }
}

type Drawing = Vec<Box<dyn Shape>>;

/// The picture for a weather code of the WMO table.
pub fn sky(c: &Scheme, code: u32, day: bool, size: f32) -> Canvas {
    live_sky(c, code, day, size, None)
}

/// The same picture some seconds along: the sun turns, clouds drift, rain and snow fall.
pub fn live_sky(c: &Scheme, code: u32, day: bool, size: f32, time: Option<f32>) -> Canvas {
    let now = time.unwrap_or(0.0);

    // from 0 to 1 and over again, each drop a little later than the one before
    let fall = |index: usize, every: f32| time.map(|now| (now / every + index as f32 * 0.37).fract());

    let drift = 0.025 * (now * 0.9).sin();

    let light = luminance(c.surface) > 0.5;

    // pulled a little towards the palette, so they sit in it without losing what they are
    let tuned = |on_dark: Color, on_light: Color| mix(if light { on_light } else { on_dark }, c.primary, 0.16);

    let gold = tuned(Color::rgb(255, 200, 84), Color::rgb(226, 146, 0));
    let water = tuned(Color::rgb(120, 190, 250), Color::rgb(30, 118, 204));
    let night = tuned(Color::rgb(206, 208, 250), Color::rgb(92, 94, 170));
    let cloud = tuned(Color::rgb(226, 228, 236), Color::rgb(142, 148, 162));

    let mut drawing: Drawing = Vec::new();

    let star = |drawing: &mut Drawing, middle: (f32, f32), across: f32| {
        let middle = (middle.0 * size, middle.1 * size);

        if day {
            drawing.push(Box::new(form_at(Form::Sunny(9), middle, across * size, now * 14.0).fill(gold)));
        } else {
            drawing.push(Box::new(moon(middle, across * size * 0.46).fill(night)));
        }
    };

    match kind(code) {
        Kind::Clear => star(&mut drawing, (0.5, 0.5), 0.9),
        Kind::Broken => {
            star(&mut drawing, (0.66, 0.34), 0.62);
            puff(&mut drawing, size, (drift, 0.1), 0.92, cloud);
        }
        Kind::Cloudy => puff(&mut drawing, size, (drift, 0.0), 1.0, cloud),
        Kind::Fog => {
            puff(&mut drawing, size, (drift, -0.14), 1.0, cloud);

            for (y, from, to) in [(0.76, 0.2, 0.68), (0.91, 0.34, 0.82)] {
                drawing.push(Box::new(line(size, (from, y), (to, y), 0.075, cloud)));
            }
        }
        Kind::Rain => {
            puff(&mut drawing, size, (drift, -0.14), 1.0, cloud);

            for (index, (x, y)) in [(0.32, 0.76), (0.52, 0.82), (0.72, 0.76)].into_iter().enumerate() {
                let (down, ink) = match fall(index, 1.1) {
                    Some(part) => (part * 0.2 - 0.1, alpha(water, (part * 5.0).min((1.0 - part) * 3.0))),
                    None => (0.0, water),
                };

                let (x, y) = (x - down * 0.45, y + down);

                drawing.push(Box::new(line(size, (x, y), (x - 0.055, y + 0.12), 0.08, ink)));
            }
        }
        Kind::Snow => {
            puff(&mut drawing, size, (drift, -0.14), 1.0, cloud);

            for (index, (x, y)) in [(0.28, 0.8), (0.5, 0.9), (0.72, 0.8)].into_iter().enumerate() {
                let (down, ink) = match fall(index, 3.2) {
                    Some(part) => (part * 0.24 - 0.14, alpha(water, (part * 5.0).min((1.0 - part) * 3.0))),
                    None => (0.0, water),
                };

                let middle = ((x + 0.03 * (now * 1.6 + index as f32).sin()) * size, (y + down) * size);

                drawing.push(Box::new(form_at(Form::Cookie(6), middle, size * 0.16, now * 40.0).fill(ink)));
            }
        }
        Kind::Thunder => {
            puff(&mut drawing, size, (drift, -0.14), 1.0, cloud);

            let points = [(0.56, 0.56), (0.36, 0.8), (0.49, 0.8), (0.43, 1.0), (0.66, 0.73), (0.53, 0.73), (0.62, 0.56)];

            let mut bolt = Path::new();

            for (index, (x, y)) in points.into_iter().enumerate() {
                let (x, y) = (x * size, y * size);

                bolt = if index == 0 { bolt.move_to(x, y) } else { bolt.line_to(x, y) };
            }

            // flashes twice, then waits
            let beat = now % 3.4;
            let dim = time.is_some() && ((0.08..0.16).contains(&beat) || (0.26..0.36).contains(&beat));

            drawing.push(Box::new(bolt.close().fill(alpha(gold, if dim { 0.35 } else { 1.0 }))));
        }
    }

    Canvas::new().width(size).height(size).shapes(drawing)
}

fn line(size: f32, from: (f32, f32), to: (f32, f32), stroke: f32, color: Color) -> Line {
    Line::new()
        .from(from.0 * size, from.1 * size)
        .to(to.0 * size, to.1 * size)
        .cap(Cap::Round)
        .stroke(stroke * size, color)
}

/// A cloud: two humps on a rounded base, moved down by a part of the size.
fn puff(drawing: &mut Drawing, size: f32, (drift, down): (f32, f32), scale: f32, color: Color) {
    let place = |x: f32, y: f32| ((0.5 + (x - 0.5) * scale + drift) * size, (0.5 + (y - 0.5) * scale + down) * size);

    for (x, y, radius) in [(0.36, 0.52, 0.2), (0.6, 0.45, 0.255)] {
        let (x, y) = place(x, y);

        drawing.push(Box::new(Circle::new().center(x, y).radius(radius * scale * size).fill(color)));
    }

    let ((left, y), (right, _)) = (place(0.22, 0.63), place(0.79, 0.63));

    drawing.push(Box::new(Line::new().from(left, y).to(right, y).cap(Cap::Round).stroke(0.29 * scale * size, color)));
}

/// A crescent: the edge of one circle there, and of another one back.
fn moon(middle: (f32, f32), radius: f32) -> Path {
    const STEPS: u32 = 48;

    // where the second circle cuts into the first, up and to the right of its middle
    let (offset, inner) = (0.52_f32, 0.76_f32);

    let towards = TAU / 8.0;

    // half the angle the bite takes out of each circle
    let outer_half = ((1.0 + offset * offset - inner * inner) / (2.0 * offset)).acos();
    let inner_half = ((inner * inner + offset * offset - 1.0) / (2.0 * inner * offset)).acos();

    let mut path = Path::new();

    let add = |path: Path, first: bool, x: f32, y: f32| {
        let (x, y) = (middle.0 + x * radius, middle.1 - y * radius);

        if first { path.move_to(x, y) } else { path.line_to(x, y) }
    };

    for step in 0..=STEPS {
        let angle = towards + outer_half + (TAU - 2.0 * outer_half) * step as f32 / STEPS as f32;

        path = add(path, step == 0, angle.sin(), angle.cos());
    }

    let (x, y) = (offset * towards.sin(), offset * towards.cos());

    for step in 0..=STEPS {
        // back along the bite, on the side that faces the middle
        let angle = towards + PI + inner_half - 2.0 * inner_half * step as f32 / STEPS as f32;

        path = add(path, false, x + inner * angle.sin(), y + inner * angle.cos());
    }

    path.close()
}
