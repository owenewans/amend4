//! Takes an icon apart into the plate it stands on and what is drawn on that.
//!
//! Some icons are a drawing, others a drawing on a circle or a square of their own. Next to each other
//! those never line up, and on a button their plate is a hole in it.

/// A square picture. Every pixel is red, green, blue, and how much of it there is, from 0 to 1.
#[derive(Clone)]
pub struct Icon {
    pub size: usize,
    pub pixels: Vec<[f32; 4]>,
}

/// What an icon is, for a place where all of them have to look alike.
pub enum Kind {
    /// Something drawn on a plate.
    Plated(Plate),
    /// A picture that is a square by itself, with round corners at most.
    Square(Outline),
    Free,
}

/// The shape of an icon that has no holes and is about as wide as it is tall.
#[derive(Clone, Copy)]
pub struct Outline {
    /// The middle, and how far it reaches from there to the side and down.
    middle: (f32, f32),
    reach: (f32, f32),
    /// How far it goes in every direction, 1 at the circle that touches its sides.
    ends: [f32; WAYS],
}

/// What an icon stands on: where that is, and its colour, which may turn into another one.
pub struct Plate {
    outline: Outline,
    /// For red, green and blue: how much of each of `curves` is in it.
    tones: Tones,
}

/// Directions the outline is looked at in.
const WAYS: usize = 72;

/// How different a colour may be from that of the plate and still belong to it.
const ALIKE: f32 = 0.085;

/// How much of the outline has to be of one colour.
const MOST: f32 = 0.8;

fn differs(one: [f32; 3], other: [f32; 3]) -> f32 {
    let sum: f32 = one.iter().zip(other).map(|(one, other)| (one - other).powi(2)).sum();

    (sum / 3.0).sqrt()
}

pub fn brightness([red, green, blue]: [f32; 3]) -> f32 {
    0.299 * red + 0.587 * green + 0.114 * blue
}

/// How colourful it is, from 0 to 1.
pub fn chroma([red, green, blue]: [f32; 3]) -> f32 {
    red.max(green).max(blue) - red.min(green).min(blue)
}

/// 0 below the first, 1 above the second, and a soft way in between.
pub fn soft(from: f32, to: f32, value: f32) -> f32 {
    let part = ((value - from) / (to - from)).clamp(0.0, 1.0);

    part * part * (3.0 - 2.0 * part)
}

pub fn mix(one: [f32; 3], other: [f32; 3], part: f32) -> [f32; 3] {
    [0, 1, 2].map(|index| one[index] + (other[index] - one[index]) * part)
}

impl Icon {
    /// What is at a place between the pixels.
    pub fn at(&self, (x, y): (f32, f32)) -> [f32; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());

        let mut sum = [0.0; 4];

        for (across, down) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let part = (1.0 - (x - left - across).abs()) * (1.0 - (y - top - down).abs());

            let [red, green, blue, there] = self.pixel(left + across, top + down);

            // what is not there has no colour to add
            for (sum, value) in sum.iter_mut().zip([red * there, green * there, blue * there, there]) {
                *sum += value * part;
            }
        }

        let there = sum[3].max(0.0001);

        [sum[0] / there, sum[1] / there, sum[2] / there, sum[3]]
    }

    fn pixel(&self, x: f32, y: f32) -> [f32; 4] {
        let inside = |at: f32| at >= 0.0 && at < self.size as f32;

        if inside(x) && inside(y) { self.pixels[y as usize * self.size + x as usize] } else { [0.0; 4] }
    }

    /// Left, top, right and bottom of what is there at least this much.
    pub fn bounds(&self, least: f32) -> Option<(f32, f32, f32, f32)> {
        let mut bounds: Option<(usize, usize, usize, usize)> = None;

        for (index, _) in self.pixels.iter().enumerate().filter(|(_, pixel)| pixel[3] > least) {
            let (x, y) = (index % self.size, index / self.size);

            let (left, top, right, bottom) = bounds.unwrap_or((x, y, x, y));

            bounds = Some((left.min(x), top.min(y), right.max(x), bottom.max(y)));
        }

        bounds.map(|(left, top, right, bottom)| (left as f32, top as f32, right as f32 + 1.0, bottom as f32 + 1.0))
    }

    pub fn kind(&self) -> Kind {
        let Some(outline) = self.outline() else {
            return Kind::Free;
        };

        match self.plate(outline) {
            Some(plate) => Kind::Plated(plate),
            None if outline.is_square() => Kind::Square(outline),
            None => Kind::Free,
        }
    }

    fn outline(&self) -> Option<Outline> {
        let (left, top, right, bottom) = self.bounds(0.5)?;

        let middle = ((left + right) / 2.0, (top + bottom) / 2.0);
        let reach = ((right - left) / 2.0, (bottom - top) / 2.0);

        if !(0.86..1.17).contains(&(reach.0 / reach.1)) || reach.0 < self.size as f32 * 0.2 {
            return None;
        }

        let bare = Outline { middle, reach, ends: [1.0; WAYS] };

        // at least as large as the circle that fits between its sides, and nothing cut out of it
        let whole = (0..WAYS).filter(|way| (1..=28).all(|step| self.at(bare.place(*way, step as f32 / 30.0))[3] > 0.8));

        if (whole.count() as f32) < WAYS as f32 * 0.95 {
            return None;
        }

        let ends = std::array::from_fn(|way| {
            let last = (90..=145).map(|part| part as f32 / 100.0).find(|part| self.at(bare.place(way, *part))[3] < 0.5);

            last.unwrap_or(1.45) - 0.01
        });

        Some(Outline { ends, ..bare })
    }

    /// The plate this icon stands on, when it is one.
    fn plate(&self, outline: Outline) -> Option<Plate> {
        let ring = |outline: Outline, part: f32| {
            let colors: Vec<_> = (0..WAYS).map(|way| self.sample(&outline, outline.place(way, part))).collect();

            fit(&colors).map(|tones| Plate { outline, tones })
        };

        let found = match (ring(outline, 0.93), ring(outline, 0.78)) {
            (Some(outer), Some(inner)) if differs(outer.color(outline.middle), inner.color(outline.middle)) < ALIKE => outer,
            (_, Some(inner)) => inner,
            (outer, None) => outer?,
        };

        // a frame around it is not a part of it
        let frame = self.frame(&found);

        let found = if frame > 0.015 {
            let part = 1.0 - frame;

            ring(Outline { reach: (outline.reach.0 * part, outline.reach.1 * part), ..outline }, 0.9)?
        } else {
            found
        };

        let (found, share) = self.filled(found);

        // a plain disc has nothing on it, and what is covered all over is not a plate
        (0.2..0.985).contains(&share).then_some(found)
    }

    /// Where on an icon a place is, and the colour there.
    fn sample(&self, outline: &Outline, place: (f32, f32)) -> Sample {
        let [red, green, blue, _] = self.at(place);

        (outline.along(place), [red, green, blue])
    }

    /// How wide a frame is around the plate, as a part of the way to the middle. A few directions in which
    /// the drawing reaches the outline are no frame.
    fn frame(&self, plate: &Plate) -> f32 {
        let mut frames: Vec<f32> = (0..WAYS)
            .map(|way| {
                let end = plate.outline.ends[way];

                let differs = |part: &f32| self.stands_out(plate, plate.outline.place(way, end * (1.0 - part))) > ALIKE * 0.7;

                (2..=26).map(|part| part as f32 / 100.0).take_while(differs).last().unwrap_or(0.0)
            })
            .collect();

        frames.sort_by(f32::total_cmp);

        frames[WAYS / 2]
    }

    /// The plate as it is all over and not only at its outline, and how much of it can be seen.
    fn filled(&self, plate: Plate) -> (Plate, f32) {
        let every = (self.size / 96).max(1);

        let inside: Vec<Sample> = (0..self.size * self.size)
            .filter(|index| (index % self.size).is_multiple_of(every) && (index / self.size).is_multiple_of(every))
            .map(|index| self.place(index))
            .filter(|place| plate.outline.part(*place) < 0.88)
            .map(|place| self.sample(&plate.outline, place))
            .collect();

        let seen = |tones: &Tones| -> Vec<Sample> { inside.iter().filter(|sample| off(tones, sample) < ALIKE).copied().collect() };

        let mut tones = plate.tones;
        let mut open = seen(&tones);

        // each time a little more of a plate that is lit in the middle is recognised
        for _ in 0..6 {
            let next = lay(&open, CURVES);
            let more = seen(&next);

            if more.len() <= open.len() {
                break;
            }

            (tones, open) = (next, more);
        }

        (Plate { tones, ..plate }, open.len() as f32 / inside.len() as f32)
    }

    /// How different it is at a place from the plate under it.
    fn stands_out(&self, plate: &Plate, place: (f32, f32)) -> f32 {
        let [red, green, blue, there] = self.at(place);

        differs([red, green, blue], plate.color(place)) * there
    }

    fn place(&self, index: usize) -> (f32, f32) {
        ((index % self.size) as f32 + 0.5, (index / self.size) as f32 + 0.5)
    }

    /// A picture that is a square already, with its colours going on into the corners.
    pub fn spread(&self, outline: &Outline, x: f32, y: f32) -> [f32; 4] {
        let [red, green, blue, _] = self.at(outline.inside(outline.spot(x, y)));

        [red, green, blue, 1.0]
    }

    /// It fills a square: the plate goes on into the corners, and what is drawn stays where it is.
    pub fn squared(&self, plate: &Plate, x: f32, y: f32) -> [f32; 4] {
        let place = plate.outline.spot(x, y);

        let [red, green, blue, there] = self.at(place);

        let [red, green, blue] = mix(plate.color(place), [red, green, blue], there * plate.outline.within(place));

        [red, green, blue, 1.0]
    }

    /// What is drawn on the plate, without it.
    pub fn lifted(&self, plate: &Plate) -> Icon {
        let pixels = (0..self.pixels.len()).map(|index| {
            let place = self.place(index);

            let [red, green, blue, _] = self.at(place);

            let strength = soft(ALIKE * 0.5, ALIKE * 1.8, self.stands_out(plate, place)) * plate.outline.within(place);

            if strength < 0.004 {
                return [0.0; 4];
            }

            // the plate shines through at the edges, so it is taken out of the colour there
            let ground = plate.color(place);

            let own = |index: usize, value: f32| (ground[index] + (value - ground[index]) / strength).clamp(0.0, 1.0);

            [own(0, red), own(1, green), own(2, blue), strength]
        });

        Icon { size: self.size, pixels: pixels.collect() }
    }

    /// What is drawn on the plate in white, and thinner where it is closer to the colour of the plate.
    pub fn raised(&self, plate: &Plate) -> Icon {
        let mut strengths: Vec<f32> = (0..self.pixels.len())
            .map(|index| {
                let place = self.place(index);

                self.stands_out(plate, place) * plate.outline.within(place)
            })
            .collect();

        let mut drawn: Vec<f32> = strengths.iter().copied().filter(|strength| *strength > ALIKE * 1.5).collect();

        drawn.sort_by(f32::total_cmp);

        // most of what is drawn is as strong as it gets, and a few bright spots do not dim the rest
        let full = drawn.get(drawn.len() * 6 / 10).copied().unwrap_or(1.0);

        for strength in &mut strengths {
            *strength = soft(ALIKE * 0.6, ALIKE * 1.8, *strength) * (*strength / full).min(1.0).powf(0.8);
        }

        Icon { size: self.size, pixels: strengths.into_iter().map(|strength| [1.0, 1.0, 1.0, strength]).collect() }
    }
}

impl Outline {
    /// A place this part of the way to its sides, in one of the directions.
    fn place(&self, way: usize, part: f32) -> (f32, f32) {
        let (down, across) = (way as f32 / WAYS as f32 * std::f32::consts::TAU).sin_cos();

        (self.middle.0 + across * self.reach.0 * part, self.middle.1 + down * self.reach.1 * part)
    }

    /// A place as steps from the middle, 1 at its sides.
    fn along(&self, (x, y): (f32, f32)) -> (f32, f32) {
        ((x - self.middle.0) / self.reach.0, (y - self.middle.1) / self.reach.1)
    }

    /// How far from the middle a place is, 1 at the circle that touches its sides.
    fn part(&self, place: (f32, f32)) -> f32 {
        let (x, y) = self.along(place);

        x.hypot(y)
    }

    /// How far it goes in the direction of a place.
    fn end(&self, place: (f32, f32)) -> f32 {
        let (x, y) = self.along(place);

        let way = y.atan2(x).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * WAYS as f32;

        let (first, second) = (self.ends[way as usize % WAYS], self.ends[(way as usize + 1) % WAYS]);

        first + (second - first) * way.fract()
    }

    /// 1 on it and 0 beyond. The rim itself counts as beyond, as many are lit or shaded there.
    fn within(&self, place: (f32, f32)) -> f32 {
        1.0 - soft(0.91, 0.97, self.part(place) / self.end(place))
    }

    /// The same place, or the last one before the rim on the way to it.
    fn inside(&self, place: (f32, f32)) -> (f32, f32) {
        let near = (self.end(place) * 0.94 / self.part(place).max(0.01)).min(1.0);

        (self.middle.0 + (place.0 - self.middle.0) * near, self.middle.1 + (place.1 - self.middle.1) * near)
    }

    /// The place in the icon for one in the square around it, which goes from 0 to 1.
    fn spot(&self, x: f32, y: f32) -> (f32, f32) {
        (self.middle.0 + (x * 2.0 - 1.0) * self.reach.0, self.middle.1 + (y * 2.0 - 1.0) * self.reach.1)
    }

    /// Whether it goes on into all four corners.
    fn is_square(&self) -> bool {
        (0..4).all(|corner| self.ends[WAYS / 8 + corner * WAYS / 4] > 1.2)
    }
}

impl Plate {
    /// Its colour at a place. Beyond the outline it stays as it is there.
    fn color(&self, place: (f32, f32)) -> [f32; 3] {
        toned(&self.tones, self.outline.along(self.outline.inside(place))).map(|value| value.clamp(0.0, 1.0))
    }

    /// Whether nobody would see it on the dark ground of a dock, or on the light one.
    pub fn is_lost(&self, dark: bool) -> bool {
        let ((x, y), (wide, high)) = (self.outline.middle, self.outline.reach);

        let places = [(0.0, 0.0), (-0.7, 0.0), (0.7, 0.0), (0.0, -0.7), (0.0, 0.7)];

        places.into_iter().map(|(across, down)| self.color((x + wide * across, y + high * down))).all(|color| {
            chroma(color) < 0.08 && if dark { brightness(color) < 0.18 } else { brightness(color) > 0.9 }
        })
    }
}

/// How a colour may change over a plate: not at all, across, down, in two ways between those, and from
/// the middle outwards.
const CURVES: usize = 6;

fn curves((x, y): (f32, f32)) -> [f32; CURVES] {
    [1.0, x, y, x * x - y * y, x * y, x * x + y * y]
}

type Tones = [[f32; CURVES]; 3];

/// A place on a plate, and the colour there.
type Sample = ((f32, f32), [f32; 3]);

fn toned(tones: &Tones, place: (f32, f32)) -> [f32; 3] {
    let curves = curves(place);

    tones.map(|tone| tone.iter().zip(curves).map(|(part, curve)| part * curve).sum())
}

fn off(tones: &Tones, (place, color): &Sample) -> f32 {
    differs(*color, toned(tones, *place))
}

/// The colour of a plate from what is at its outline, where it may turn into another one across or down.
/// None when it is of many colours.
fn fit(ring: &[Sample]) -> Option<Tones> {
    let mut kept = ring.to_vec();
    let mut tones = Tones::default();

    // a part of the drawing may reach the outline, so what does not fit is left out and it is done again
    for _ in 0..5 {
        tones = lay(&kept, 3);

        let mut all: Vec<f32> = kept.iter().map(|sample| off(&tones, sample)).collect();

        all.sort_by(f32::total_cmp);

        let usual = (all[all.len() / 2] * 2.5).max(ALIKE * 0.6);

        let next: Vec<_> = ring.iter().filter(|sample| off(&tones, sample) <= usual).copied().collect();

        if next.len() < WAYS / 2 {
            break;
        }

        kept = next;
    }

    let fits = ring.iter().filter(|sample| off(&tones, sample) < ALIKE).count();

    (fits as f32 >= ring.len() as f32 * MOST).then_some(tones)
}

/// The colours that come closest to all of these, made of this many of the curves.
fn lay(samples: &[Sample], count: usize) -> Tones {
    // on the left what every pair of curves has in common, on the right what they have with the colours
    let mut sums = [[0.0_f64; CURVES + 3]; CURVES];

    for (place, color) in samples {
        let curves = curves(*place).map(f64::from);

        for (row, first) in sums.iter_mut().zip(curves) {
            for (sum, second) in row.iter_mut().zip(curves.into_iter().chain(color.map(f64::from))) {
                *sum += first * second;
            }
        }
    }

    // one unknown after the other
    for at in 0..count {
        let first = sums[at][at];

        // nothing here tells how much of this one there is
        if first < samples.len() as f64 * 1e-6 {
            sums[at] = [0.0; CURVES + 3];

            continue;
        }

        let row = sums[at].map(|value| value / first);

        for (index, other) in sums.iter_mut().enumerate().take(count) {
            if index == at {
                *other = row;
            } else {
                let times = other[at];

                for (value, first) in other.iter_mut().zip(row) {
                    *value -= first * times;
                }
            }
        }
    }

    std::array::from_fn(|channel| std::array::from_fn(|curve| if curve < count { sums[curve][CURVES + channel] as f32 } else { 0.0 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [f32; 3] = [1.0; 3];

    /// A picture drawn point by point, from -1 to 1 both ways. None is left empty.
    fn drawn(color: impl Fn(f32, f32) -> Option<[f32; 3]>) -> Icon {
        let size = 96;

        let pixels = (0..size * size).map(|index| {
            let at = |pixel: usize| (pixel as f32 + 0.5) / size as f32 * 2.0 - 1.0;

            color(at(index % size), at(index / size)).map_or([0.0; 4], |[red, green, blue]| [red, green, blue, 1.0])
        });

        Icon { size, pixels: pixels.collect() }
    }

    fn close(one: [f32; 4], other: [f32; 3]) -> bool {
        differs([one[0], one[1], one[2]], other) < 0.03
    }

    fn plate(icon: &Icon) -> Plate {
        match icon.kind() {
            Kind::Plated(plate) => plate,
            Kind::Square(_) => panic!("taken for a square picture"),
            Kind::Free => panic!("taken for a drawing without a plate"),
        }
    }

    #[test]
    fn a_circle_with_a_letter_fills_a_square() {
        let dark = [0.12; 3];

        let icon = drawn(|x, y| match x.hypot(y) {
            _ if x.abs() < 0.3 && y.abs() < 0.4 => Some(WHITE),
            far if far < 0.9 => Some(dark),
            _ => None,
        });

        let plate = plate(&icon);

        assert!(close(icon.squared(&plate, 0.02, 0.02), dark), "the corners are filled");
        assert!(close(icon.squared(&plate, 0.5, 0.5), WHITE), "the letter stays");

        for letter in [icon.lifted(&plate), icon.raised(&plate)] {
            assert!(letter.at((48.0, 48.0))[3] > 0.99);
            assert!(letter.at((14.0, 48.0))[3] < 0.01, "nothing is left of the circle");

            let (left, top, right, bottom) = letter.bounds(0.5).unwrap();

            assert!((right - left - 0.6 * 48.0).abs() < 3.0 && (bottom - top - 0.8 * 48.0).abs() < 3.0);
        }
    }

    #[test]
    fn a_plate_like_the_ground_is_lost_on_it() {
        let on = |color: [f32; 3]| {
            let icon = drawn(|x, y| match x.hypot(y) {
                far if far < 0.4 => Some([0.9, 0.5, 0.1]),
                far if far < 0.9 => Some(color),
                _ => None,
            });

            let plate = plate(&icon);

            [true, false].map(|dark| plate.is_lost(dark))
        };

        assert_eq!([on([0.12; 3]), on([1.0; 3])], [[true, false], [false, true]]);
        assert_eq!([on([0.5; 3]), on([0.05, 0.1, 0.3])], [[false; 2]; 2]);
    }

    #[test]
    fn a_plate_may_turn_from_one_colour_into_another() {
        let ground = |y: f32| [0.2, 0.4 + 0.3 * y, 0.8 - 0.1 * y];

        let icon = drawn(|x, y| if x.hypot(y) < 0.4 { Some(WHITE) } else { Some(ground(y)) });

        let plate = plate(&icon);

        assert!(close(icon.squared(&plate, 0.5, 0.05), ground(-0.9)));
        assert!(close(icon.squared(&plate, 0.5, 0.95), ground(0.9)));
    }

    #[test]
    fn a_plate_may_be_lit_in_the_middle() {
        let icon = drawn(|x, y| match x.hypot(y) {
            _ if (x - 0.3).abs() < 0.15 && y.abs() < 0.5 => Some(WHITE),
            far if far < 0.95 => Some([0.5 - 0.3 * far * far; 3]),
            _ => None,
        });

        let letter = icon.lifted(&plate(&icon));

        assert!(letter.at((48.0, 48.0))[3] < 0.05, "the light is a part of the plate");
        assert!(letter.at((62.0, 48.0))[3] > 0.95);
    }

    #[test]
    fn a_frame_is_left_out() {
        let blue = [0.1, 0.3, 0.8];

        let icon = drawn(|x, y| match x.hypot(y) {
            _ if x.abs() < 0.2 && y.abs() < 0.3 => Some(WHITE),
            far if far < 0.8 => Some(blue),
            far if far < 0.95 => Some(WHITE),
            _ => None,
        });

        let plate = plate(&icon);

        for (x, y) in [(0.02, 0.5), (0.5, 0.02), (0.05, 0.05), (0.98, 0.5)] {
            assert!(close(icon.squared(&plate, x, y), blue), "{x} {y}: {:?}", icon.squared(&plate, x, y));
        }
    }

    #[test]
    fn a_picture_may_be_a_square_by_itself() {
        let stripes = |y: f32| if (y * 3.0).rem_euclid(1.0) < 0.5 { [0.9, 0.2, 0.2] } else { [0.2, 0.3, 0.9] };

        // with round corners
        let icon = drawn(|x, y| {
            let corner = ((x.abs() - 0.6).max(0.0)).hypot((y.abs() - 0.6).max(0.0));

            (corner < 0.3).then(|| stripes(y))
        });

        let Kind::Square(outline) = icon.kind() else {
            panic!("it is a square without a plate");
        };

        assert!(icon.spread(&outline, 0.01, 0.01)[3] > 0.99, "the corners are filled");
        assert!(close(icon.spread(&outline, 0.5, 0.55), stripes(0.09)));
    }

    #[test]
    fn a_drawing_stands_on_nothing() {
        let star = drawn(|x, y| (x.abs() + y.abs() < 0.9).then_some(WHITE));
        let disc = drawn(|x, y| (x.hypot(y) < 0.9).then_some(WHITE));
        let tall = drawn(|x, y| (x.abs() < 0.5 && y.abs() < 0.9).then_some(if y < 0.0 { WHITE } else { [0.0; 3] }));
        let wheel = drawn(|x, y| (x.hypot(y) < 0.9).then_some(if x * y > 0.0 { [0.9, 0.1, 0.1] } else { [0.1, 0.7, 0.2] }));

        for (name, icon) in [("star", star), ("disc", disc), ("tall", tall), ("wheel", wheel)] {
            assert!(matches!(icon.kind(), Kind::Free), "{name}");
        }
    }
}
