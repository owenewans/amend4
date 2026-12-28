//! Digits made of strokes. They can be pulled to any size: the straight parts get longer, while
//! the curves and the thickness stay the same.

use amane::{Canvas, Cap, Color, Path, Rectangle, Shape as _, Stack, Text, Weight, shapes};

use super::motion;
use super::{Items, height_of, width_of};

/// Draws one digit, starting where the last stroke ended.
struct Pen {
    path: Path,
    at: (f32, f32),
    /// Half the thickness, so that nothing is drawn outside of the digit.
    edge: f32,
    /// The far corner when the digit is drawn on its head, which makes a nine of a six.
    turned: Option<(f32, f32)>,
}

impl Pen {
    fn place(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let (x, y) = self.turned.map_or((x, y), |(w, h)| (w - x, h - y));

        (x + self.edge, y + self.edge)
    }

    fn from(mut self, x: f32, y: f32) -> Self {
        let to = self.place((x, y));

        self.at = (x, y);
        self.path = self.path.move_to(to.0, to.1);

        self
    }

    fn to(mut self, x: f32, y: f32) -> Self {
        let to = self.place((x, y));

        self.at = (x, y);
        self.path = self.path.line_to(to.0, to.1);

        self
    }

    fn bend(mut self, first: (f32, f32), second: (f32, f32), end: (f32, f32)) -> Self {
        let (first, second, to) = (self.place(first), self.place(second), self.place(end));

        self.at = end;
        self.path = self.path.cubic_to(first.0, first.1, second.0, second.1, to.0, to.1);

        self
    }

    /// A quarter of a circle that begins straight up or down.
    fn off(self, x: f32, y: f32) -> Self {
        let (from_x, from_y) = self.at;

        self.bend((from_x, from_y + (y - from_y) * ROUND), (x + (from_x - x) * (1.0 - ROUND), y), (x, y))
    }

    /// The open end at the top right of a six, down to where its top is straight.
    fn begin(self, r: f32, right: f32, room: f32) -> Self {
        if room > self.edge * 2.6 {
            return self.from(right, r).off(right - r, 0.0);
        }

        let start = (right - r * (1.0 - SIDE), r * (1.0 - SIDE));

        self.from(start.0, start.1).bend(
            (start.0 - r * HANDLE * SIDE, start.1 - r * HANDLE * SIDE),
            (right - r + r * HANDLE, 0.0),
            (right - r, 0.0),
        )
    }

    /// The open end of a bowl, from the middle of its bottom up to the left. It stops halfway when
    /// the stroke is so thick that it would touch what is above it.
    fn tail(self, r: f32, bottom: f32, room: f32) -> Self {
        if room > self.edge * 2.6 {
            return self.over(0.0, bottom - r);
        }

        let end = (r * (1.0 - SIDE), bottom - r * (1.0 - SIDE));

        self.bend((r - r * HANDLE, bottom), (end.0 + r * HANDLE * SIDE, end.1 + r * HANDLE * SIDE), end)
    }

    /// A quarter of a circle that begins to the side.
    fn over(self, x: f32, y: f32) -> Self {
        let (from_x, from_y) = self.at;

        self.bend((from_x + (x - from_x) * ROUND, from_y), (x, y + (from_y - y) * (1.0 - ROUND)), (x, y))
    }

    fn ring(self, (left, top): (f32, f32), (right, bottom): (f32, f32)) -> Self {
        let r = ((right - left) / 2.0).min((bottom - top) / 2.0);

        let mut pen = self
            .from(left, top + r)
            .off(left + r, top)
            .to(right - r, top)
            .over(right, top + r)
            .to(right, bottom - r)
            .off(right - r, bottom)
            .to(left + r, bottom)
            .over(left, bottom - r);

        pen.path = pen.path.close();

        pen
    }
}

/// How far the handles of a curve reach when it is a quarter of a circle.
const ROUND: f32 = 0.5523;

/// The same for half of that, and how far along each side its end is.
const HANDLE: f32 = 0.2652;
const SIDE: f32 = 0.7071;

/// How wide a digit is next to the others.
fn share(sign: char) -> f32 {
    if sign == '1' { 0.62 } else { 1.0 }
}

fn drawn(sign: char, (width, height): (f32, f32), stroke: f32) -> Path {
    let pen = Pen { path: Path::new(), at: (0.0, 0.0), edge: stroke / 2.0, turned: None };

    // along the middle of the stroke
    let (w, h) = ((width - stroke).max(1.0), (height - stroke).max(1.0));

    let half = w / 2.0;

    let pen = match sign {
        '0' => pen.ring((0.0, 0.0), (w, h)),
        '1' => pen.from(0.0, (w * 0.75).min(h * 0.3)).to(w, 0.0).from(w, 0.0).to(w, h),
        '2' => {
            let r = half.min(h / 3.0);
            let turn = r.max(h * 0.3);
            let left = h - turn;

            pen.from(0.0, r)
                .off(r, 0.0)
                .to(w - r, 0.0)
                .over(w, r)
                .to(w, turn)
                .bend((w, turn + left * 0.5), (0.0, h - left * 0.45), (0.0, h))
                .from(0.0, h)
                .to(w, h)
        }
        '3' => {
            let middle = h * 0.47;
            let (up, down) = (half.min(middle / 2.0), half.min((h - middle) / 2.0));

            pen.from(0.0, up)
                .off(up, 0.0)
                .to(w - up, 0.0)
                .over(w, up)
                .to(w, middle - up)
                .off(w - up, middle)
                .to(w * 0.4, middle)
                .from(w - down, middle)
                .over(w, middle + down)
                .to(w, h - down)
                .off(w - down, h)
                .to(down, h)
                .tail(down, h, h - down - up)
        }
        '4' => {
            let line = h * 0.7;

            pen.from(w * 0.6, 0.0).to(0.0, line).from(0.0, line).to(w, line).from(w * 0.76, h * 0.42).to(w * 0.76, h)
        }
        '5' => {
            let middle = h * 0.41;
            let r = half.min((h - middle) / 2.0);

            pen.from(w * 0.94, 0.0)
                .to(0.0, 0.0)
                .from(0.0, 0.0)
                .to(0.0, middle)
                .from(0.0, middle)
                .to(w - r, middle)
                .over(w, middle + r)
                .to(w, h - r)
                .off(w - r, h)
                .to(r, h)
                .tail(r, h, h - r - middle)
        }
        '6' | '9' => {
            let middle = h * 0.41;
            let (up, r) = (half.min(h / 3.0), half.min((h - middle) / 2.0));

            let pen = Pen { turned: (sign == '9').then_some((w, h)), ..pen };

            pen.begin(up, w, middle - up)
                .to(up, 0.0)
                .over(0.0, up)
                .to(0.0, h - r)
                .off(r, h)
                .to(w - r, h)
                .over(w, h - r)
                .to(w, middle + r)
                .off(w - r, middle)
                .to(r, middle)
                .over(0.0, middle + r)
        }
        '7' => {
            pen.from(0.0, 0.0).to(w, 0.0).from(w, 0.0).bend((w * 0.62, h * 0.38), (w * 0.34, h * 0.66), (w * 0.34, h))
        }
        '8' => {
            let middle = h * 0.47;
            let inset = w * 0.06;

            pen.ring((inset, 0.0), (w - inset, middle)).ring((0.0, middle), (w, h))
        }
        _ => pen,
    };

    pen.path
}

/// The measures of a row of digits in a box.
struct Set {
    digit: f32,
    stroke: f32,
    gap: f32,
}

impl Set {
    /// Room for `digits` of the widest kind, so nothing changes its size when the time does.
    fn of(digits: usize, colons: usize, (width, height): (f32, f32), weight: u8) -> Self {
        let thick = 0.1 + 0.042 * f32::from(weight.clamp(1, 9));

        const APART: f32 = 0.16;

        let gaps = digits - 1 + colons;

        let shares = digits as f32 + APART * gaps as f32 + thick * colons as f32;

        let digit = width / shares;

        Self { digit, stroke: (digit * thick).min(height * 0.24), gap: digit * APART }
    }
}

/// A row of digits, and the two dots between hours and minutes when there are any.
pub fn row(id: &str, signs: &str, size: (f32, f32), weight: u8, color: Color) -> Rectangle {
    let colon = signs.contains(':');

    drawn_row(id, signs, size, &Set::of(if colon { 4 } else { 2 }, usize::from(colon), size, weight), color, false)
}

/// The same with as many digits as there are, for what may count every second: each digit has its
/// place, and a new one is there at once.
pub fn line(id: &str, signs: &str, size: (f32, f32), weight: u8, color: Color) -> Rectangle {
    let colons = signs.matches(':').count();

    drawn_row(id, signs, size, &Set::of((signs.len() - colons).max(1), colons, size, weight), color, true)
}

/// The digits of a font, as large as the box allows. Each has the same width, so nothing moves when
/// one of them changes.
pub fn written(font: &str, signs: &str, (width, height): (f32, f32), weight: u8, color: Color) -> Rectangle {
    const TRY: f32 = 100.0;

    let weight = match weight {
        0..=2 => Weight::Light,
        3..=4 => Weight::Regular,
        5 => Weight::Medium,
        6..=7 => Weight::Bold,
        _ => Weight::Black,
    };

    let sign = |sign: char, size: f32| Text::new(sign.to_string()).font(font).size(size).weight(weight).color(color);

    let wide = ('0'..='9').map(|digit| width_of(&sign(digit, TRY))).fold(1.0, f32::max);
    let colon = width_of(&sign(':', TRY));

    let place_of = |sign: char| if sign == ':' { colon } else { wide };

    let whole: f32 = signs.chars().map(place_of).sum();

    // a line is taller than the digits in it, by about this much in most fonts
    const AIR: f32 = 1.3;

    let size = (TRY * width / whole.max(1.0)).min(height * AIR).floor().max(8.0);

    let mut x = (width - whole * size / TRY) / 2.0;

    let mut parts: Items = Vec::new();

    for letter in signs.chars() {
        let place = place_of(letter) * size / TRY;

        let drawn = sign(letter, size);

        let (across, down) = ((place - width_of(&drawn)) / 2.0, (height - height_of(&drawn)) / 2.0);

        parts.push(Box::new(Rectangle::new().width(place).height(height).translate((x + across).round(), down.round()).child(drawn)));

        x += place;
    }

    Rectangle::new().width(width).height(height).child(Stack::new(parts))
}

fn drawn_row(id: &str, signs: &str, (width, height): (f32, f32), set: &Set, color: Color, counts: bool) -> Rectangle {
    // a one gets no wider than its height allows, or its flag looks like another digit
    let wide = |sign: char| match sign {
        ':' => set.stroke * 1.1,
        '1' => set.stroke + ((set.digit - set.stroke) * share(sign)).min((height - set.stroke).max(0.0) * 0.4),
        _ => set.stroke + (set.digit - set.stroke) * share(sign),
    };

    let place_of = |sign: char| if counts && sign != ':' { set.digit } else { wide(sign) };

    let whole: f32 = signs.chars().map(place_of).sum::<f32>() + set.gap * signs.chars().count().saturating_sub(1) as f32;

    let mut x = (width - whole) / 2.0;

    let mut parts: Items = Vec::new();

    for (index, sign) in signs.chars().enumerate() {
        let size = wide(sign);

        let canvas = Canvas::new().width(size.max(1.0)).height(height);

        let canvas = if sign == ':' {
            // the middles of the two bowls of an eight
            let dot = |y: f32| Path::new().move_to(size / 2.0, y).line_to(size / 2.0 + 0.01, y).cap(Cap::Round).stroke(size, color);

            canvas.shapes(shapes![dot(height * 0.32), dot(height * 0.68)])
        } else {
            canvas.shapes(shapes![drawn(sign, (size, height), set.stroke).cap(Cap::Round).stroke(set.stroke, color)])
        };

        // counted from the right, where the minutes are whatever the hour
        let place = signs.chars().count() - index;

        let new = if counts { 1.0 } else { motion::fresh(&format!("{id} {place}"), &sign.to_string()) };

        let left = motion::glide(format!("{id} {place} x"), x, motion::STEADY) + ((place_of(sign) - size) / 2.0).round();

        let slot = Rectangle::new().width(size.max(1.0)).height(height).opacity(new).translate(left, (new - 1.0) * height * 0.12);

        parts.push(Box::new(slot.child(canvas)));

        x += place_of(sign) + set.gap;
    }

    Rectangle::new().width(width).height(height).child(Stack::new(parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_digits_fill_the_box() {
        for weight in 1..=9 {
            let set = Set::of(4, 1, (400.0, 300.0), weight);

            let whole = set.digit * 4.0 + set.stroke + set.gap * 4.0;

            assert!((whole - 400.0).abs() < 0.5, "{weight}: {whole}");
        }
    }

    #[test]
    fn a_low_box_has_thinner_strokes() {
        let (low, tall) = (Set::of(4, 1, (400.0, 60.0), 7), Set::of(4, 1, (400.0, 300.0), 7));

        assert!(low.stroke < tall.stroke && low.digit == tall.digit);
    }
}
