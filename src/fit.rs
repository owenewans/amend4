//! Pictures made to measure, point for point as large as they are shown.

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::thread;

/// How far around a point it looks for what that is made of, in points of the coarser picture.
const REACH: f32 = 3.0;

/// A colour that can be blended, with how solid it is as the last part.
type Point = [f32; 4];

pub struct Raw<'a> {
    pub width: usize,
    pub height: usize,
    /// One for grey and three for colours, and one more when parts of it are see-through.
    pub channels: usize,
    pub pixels: &'a [u8],
}

impl Raw<'_> {
    fn see_through(&self) -> bool {
        self.channels.is_multiple_of(2) && self.pixels.chunks_exact(self.channels).any(|pixel| pixel[self.channels - 1] < 255)
    }

    /// A line of it, `wide` points long by these taps.
    fn line(&self, y: usize, across: &[Tap]) -> Vec<Point> {
        let row = self.width * self.channels;

        let points: Vec<Point> = self.pixels[y * row..(y + 1) * row]
            .chunks_exact(self.channels)
            .map(|pixel| {
                let part = |at: usize| f32::from(pixel[at]);

                match self.channels {
                    1 => [part(0), part(0), part(0), 255.0],
                    // what cannot be seen must not colour what is beside it
                    2 => {
                        let grey = part(0) * part(1) / 255.0;

                        [grey, grey, grey, part(1)]
                    }
                    3 => [part(0), part(1), part(2), 255.0],
                    _ => [part(0) * part(3) / 255.0, part(1) * part(3) / 255.0, part(2) * part(3) / 255.0, part(3)],
                }
            })
            .collect();

        across.iter().map(|tap| tap.points(points[tap.from..].iter())).collect()
    }
}

/// What a point is made of: some of those before, beginning with one, and how much of each.
struct Tap {
    from: usize,
    weights: Vec<f32>,
}

impl Tap {
    fn points<'a>(&self, points: impl Iterator<Item = &'a Point>) -> Point {
        let mut sum = [0.0; 4];

        for (point, weight) in points.zip(&self.weights) {
            for (sum, part) in sum.iter_mut().zip(point) {
                *sum += part * weight;
            }
        }

        sum
    }
}

/// Lanczos, which keeps small things as sharp as they can be without steps on slanted lines.
fn weight(away: f32) -> f32 {
    if away.abs() < 1e-4 {
        return 1.0;
    }

    if away.abs() >= REACH {
        return 0.0;
    }

    let turn = PI * away;

    REACH * turn.sin() * (turn / REACH).sin() / (turn * turn)
}

/// For a side of so many points, of which `span` in the middle become `count`.
fn taps(whole: usize, span: f64, count: usize) -> Vec<Tap> {
    let step = span / count as f64;
    let wide = step.max(1.0);
    let start = (whole as f64 - span) / 2.0;

    (0..count)
        .map(|index| {
            let middle = start + (index as f64 + 0.5) * step;
            let reach = f64::from(REACH) * wide;

            let from = (middle - reach).floor().max(0.0) as usize;
            let to = ((middle + reach).ceil() as usize).min(whole);

            let mut weights: Vec<f32> = (from..to).map(|at| weight(((at as f64 + 0.5 - middle) / wide) as f32)).collect();

            let sum: f32 = weights.iter().sum();

            weights.iter_mut().for_each(|weight| *weight /= sum);

            Tap { from, weights }
        })
        .collect()
}

/// The middle of a picture, as much of it as fills this size. With three channels, or with four when
/// parts of it are see-through.
pub fn cover(raw: &Raw, wide: usize, tall: usize) -> (usize, Vec<u8>) {
    let scale = (wide as f64 / raw.width as f64).max(tall as f64 / raw.height as f64);

    let across = taps(raw.width, wide as f64 / scale, wide);
    let down = taps(raw.height, tall as f64 / scale, tall);

    let channels = if raw.see_through() { 4 } else { 3 };

    let mut pixels = vec![0; wide * tall * channels];

    let threads = thread::available_parallelism().map_or(4, |count| count.get().min(16));
    let band = tall.div_ceil(threads);

    thread::scope(|scope| {
        for (down, pixels) in down.chunks(band).zip(pixels.chunks_mut(band * wide * channels)) {
            let across = &across;

            scope.spawn(move || {
                // the lines the next one is made of, and which the first of them is
                let mut lines: VecDeque<Vec<Point>> = VecDeque::new();
                let mut first = 0;

                for (tap, row) in down.iter().zip(pixels.chunks_exact_mut(wide * channels)) {
                    while first < tap.from && lines.pop_front().is_some() {
                        first += 1;
                    }

                    if lines.is_empty() {
                        first = tap.from;
                    }

                    while first + lines.len() < tap.from + tap.weights.len() {
                        lines.push_back(raw.line(first + lines.len(), across));
                    }

                    let mut sums = vec![[0.0; 4]; wide];

                    for (line, weight) in lines.iter().zip(&tap.weights) {
                        for (sum, point) in sums.iter_mut().zip(line) {
                            for (sum, part) in sum.iter_mut().zip(point) {
                                *sum += part * weight;
                            }
                        }
                    }

                    for (sum, pixel) in sums.iter().zip(row.chunks_exact_mut(channels)) {
                        let solid = sum[3].clamp(0.0, 255.0);

                        let back = if channels == 4 && solid > 0.0 { 255.0 / solid } else { 1.0 };

                        for (part, sum) in pixel.iter_mut().zip(sum) {
                            *part = (sum * back).round() as u8;
                        }

                        if channels == 4 {
                            pixel[3] = solid.round() as u8;
                        }
                    }
                }
            });
        }
    });

    (channels, pixels)
}

/// Turns a picture into its reflection, below it or beside it.
pub fn mirror(pixels: &mut [u8], width: usize, channels: usize, upright: bool) {
    let row = width * channels;

    if !upright {
        for line in pixels.chunks_exact_mut(row) {
            for at in 0..width / 2 {
                for channel in 0..channels {
                    line.swap(at * channels + channel, (width - 1 - at) * channels + channel);
                }
            }
        }

        return;
    }

    let height = pixels.len() / row;

    for at in 0..height / 2 {
        let (above, below) = pixels.split_at_mut((height - 1 - at) * row);

        above[at * row..(at + 1) * row].swap_with_slice(&mut below[..row]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(width: usize, channels: usize, pixels: &[u8]) -> Raw<'_> {
        Raw { width, height: pixels.len() / width / channels, channels, pixels }
    }

    #[test]
    fn a_picture_of_the_right_size_stays_as_it_is() {
        let pixels: Vec<u8> = (0..40 * 30 * 3).map(|at| (at * 7919 % 251) as u8).collect();

        assert_eq!(cover(&raw(40, 3, &pixels), 40, 30), (3, pixels));
    }

    #[test]
    fn a_plain_colour_stays_the_same_in_any_size() {
        let pixels = [200, 30, 90].repeat(97 * 61);

        for (wide, tall) in [(31, 20), (96, 61), (200, 113), (7, 60)] {
            let (channels, smaller) = cover(&raw(97, 3, &pixels), wide, tall);

            assert_eq!(smaller.len(), wide * tall * channels);
            assert!(smaller.chunks_exact(3).all(|pixel| pixel == [200, 30, 90]), "{wide}x{tall}");
        }
    }

    #[test]
    fn what_does_not_fit_is_cut_off_on_both_sides() {
        // black, white in the middle, black
        let line: Vec<u8> = (0..90).map(|x| if (30..60).contains(&x) { 255 } else { 0 }).collect();

        let (_, middle) = cover(&raw(90, 1, &line.repeat(30)), 10, 10);

        for pixel in middle.chunks_exact(3 * 10).flat_map(|row| row[6..24].iter()) {
            assert!(*pixel > 235, "{pixel}");
        }
    }

    #[test]
    fn fine_lines_stay_apart() {
        // lines four points wide become ones of less than three
        let line: Vec<u8> = (0..400).map(|x| if x / 4 % 2 == 0 { 0 } else { 255 }).collect();

        let (_, smaller) = cover(&raw(400, 1, &line.repeat(100)), 280, 70);

        let row: Vec<u8> = smaller[..280 * 3].iter().step_by(3).copied().collect();

        for lines in row[20..260].windows(6) {
            let (least, most) = (lines.iter().min().unwrap(), lines.iter().max().unwrap());

            assert!(most - least > 200, "{lines:?}");
        }
    }

    #[test]
    fn what_is_see_through_does_not_bleed() {
        // red on nothing, and that nothing is green underneath
        let line: Vec<u8> = (0..40).flat_map(|x| if x < 20 { [255, 0, 0, 255] } else { [0, 255, 0, 0] }).collect();

        let (channels, smaller) = cover(&raw(40, 4, &line.repeat(40)), 13, 13);

        assert_eq!(channels, 4);

        for pixel in smaller.chunks_exact(4).filter(|pixel| pixel[3] > 8) {
            assert!(pixel[0] > 250 && pixel[1] < 5, "{pixel:?}");
        }

        // and nothing is kept about it when all of it is solid
        assert_eq!(cover(&raw(2, 4, &[9; 3].iter().copied().chain([255]).collect::<Vec<_>>().repeat(4)), 2, 2).0, 3);
    }

    #[test]
    fn a_reflection_goes_the_right_way() {
        let mut beside = vec![1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6];

        mirror(&mut beside, 3, 2, false);

        assert_eq!(beside, [3, 3, 2, 2, 1, 1, 6, 6, 5, 5, 4, 4]);

        let mut below = vec![1, 2, 3, 4, 5, 6];

        mirror(&mut below, 2, 1, true);

        assert_eq!(below, [5, 6, 3, 4, 1, 2]);
    }

    /// How long a large picture takes: `cargo test --release how_long -- --ignored --nocapture`
    #[test]
    #[ignore = "only says how long it takes"]
    fn how_long_it_takes() {
        let pixels = vec![120; 5760 * 3240 * 3];

        let began = std::time::Instant::now();

        cover(&raw(5760, 3, &pixels), 1920, 1080);

        println!("{:?}", began.elapsed());
    }
}
