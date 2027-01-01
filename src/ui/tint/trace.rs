//! Turns a picture in one colour into lines: follows the edges, finds the corners, and lays straight lines
//! and curves between them.

use std::collections::HashMap;
use std::fmt::Write;

type Point = (f32, f32);

/// One on top of the other, as some signs have parts that are see-through.
pub struct Layer {
    opacity: f32,
    loops: Vec<Loop>,
}

struct Loop {
    start: Point,
    curves: Vec<[Point; 3]>,
}

fn add(a: Point, b: Point) -> Point {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: Point, b: Point) -> Point {
    (a.0 - b.0, a.1 - b.1)
}

fn times(a: Point, by: f32) -> Point {
    (a.0 * by, a.1 * by)
}

fn dot(a: Point, b: Point) -> f32 {
    a.0 * b.0 + a.1 * b.1
}

fn cross(a: Point, b: Point) -> f32 {
    a.0 * b.1 - a.1 * b.0
}

fn long(a: Point) -> f32 {
    a.0.hypot(a.1)
}

fn unit(a: Point) -> Point {
    times(a, 1.0 / long(a).max(1e-6))
}

/// Everything between nothing and full ink, in as many steps as the picture has.
pub fn layers(mask: &[f32], side: usize, grain: f32) -> Vec<Layer> {
    let mut before = 0.0;

    let mut levels = plateaus(mask, side, grain);

    levels.push(1.0);

    levels
        .into_iter()
        .map(|level| {
            let loops = contours(mask, side, f32::midpoint(before, level)).iter().filter_map(|points| smooth(points, grain)).collect();

            let opacity = (level - before) / (1.0 - before);

            before = level;

            Layer { opacity, loops }
        })
        .filter(|layer| !layer.loops.is_empty())
        .collect()
}

const BINS: usize = 20;

/// How often each shade fills an area and is not only the soft edge of a line.
fn tones(mask: &[f32], side: usize, grain: f32) -> [u32; BINS + 1] {
    let reach = (grain * 0.75).round().max(2.0) as usize;

    let mut seen = [0; BINS + 1];

    for y in reach..side - reach {
        for x in reach..side - reach {
            let here = mask[y * side + x];

            if !(0.1..0.9).contains(&here) {
                continue;
            }

            let around = [(x - reach, y), (x + reach, y), (x, y - reach), (x, y + reach)];

            if around.iter().filter(|(x, y)| (mask[y * side + x] - here).abs() < 0.03).count() >= 3 {
                seen[(here * BINS as f32).round() as usize] += 1;
            }
        }
    }

    seen
}

/// A picture with a whole gradient in it, as if it were drawn with ink only. None when it has none.
pub fn without_shades(mask: &[f32], side: usize, grain: f32) -> Option<Vec<f32>> {
    const LEAST: f32 = 0.04;
    const MOST_IN_ONE: f32 = 0.6;
    const THERE: f32 = 0.16;

    let seen = tones(mask, side, grain);

    let all: u32 = seen.iter().sum();
    let most = seen.windows(3).map(|near| near.iter().sum::<u32>()).max().unwrap_or(0);

    let is_shaded = all as f32 > mask.iter().sum::<f32>() * LEAST && (most as f32) < all as f32 * MOST_IN_ONE;

    is_shaded.then(|| mask.iter().map(|part| (part / THERE - 0.5).clamp(0.0, 1.0)).collect())
}

/// The shades the picture is made of, apart from full ink.
fn plateaus(mask: &[f32], side: usize, grain: f32) -> Vec<f32> {
    const LEAST: f32 = 0.05;

    let seen = tones(mask, side, grain);

    let ink: f32 = mask.iter().sum();

    let mut found: Vec<f32> = Vec::new();

    for bin in 1..BINS {
        let near = seen[bin - 1] + seen[bin] + seen[bin + 1];

        let is_peak = seen[bin] >= seen[bin - 1] && seen[bin] > seen[bin + 1];

        if is_peak && near as f32 > ink * LEAST && found.last().is_none_or(|last| bin as f32 / BINS as f32 - last > 0.15) {
            found.push(bin as f32 / BINS as f32);
        }
    }

    found.truncate(3);

    found
}

/// The lines along which the ink goes through this level.
fn contours(mask: &[f32], side: usize, level: f32) -> Vec<Vec<Point>> {
    let wide = side + 2;

    let at = |x: usize, y: usize| if (1..=side).contains(&x) && (1..=side).contains(&y) { mask[(y - 1) * side + x - 1] } else { 0.0 };

    let crossing = |edge: usize| {
        let (x, y) = (edge / 2 % wide, edge / 2 / wide);
        let (other_x, other_y) = if edge.is_multiple_of(2) { (x + 1, y) } else { (x, y + 1) };

        let (from, to) = (at(x, y), at(other_x, other_y));

        let part = if (to - from).abs() < 1e-6 { 0.5 } else { ((level - from) / (to - from)).clamp(0.0, 1.0) };

        let along = |from: usize, to: usize| from as f32 + (to as f32 - from as f32) * part - 0.5;

        (along(x, other_x), along(y, other_y))
    };

    let mut next: HashMap<usize, usize> = HashMap::new();

    for y in 0..wide - 1 {
        for x in 0..wide - 1 {
            let corners = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
            let inside = corners.map(|value| value > level);

            let across = |x: usize, y: usize| (y * wide + x) * 2;

            let edges = [across(x, y), across(x + 1, y) + 1, across(x, y + 1), across(x, y) + 1];

            let is_joined = corners.iter().sum::<f32>() / 4.0 > level;

            for from in 0..4 {
                if inside[from] || !inside[(from + 1) % 4] {
                    continue;
                }

                let steps = (1..4).map(|step| (from + step) % 4);
                let ends: Vec<usize> = steps.filter(|edge| inside[*edge] && !inside[(edge + 1) % 4]).collect();

                let end = if is_joined { ends[ends.len() - 1] } else { ends[0] };

                next.insert(edges[from], edges[end]);
            }
        }
    }

    let mut starts: Vec<usize> = next.keys().copied().collect();

    starts.sort_unstable();

    let mut found = Vec::new();

    for start in starts {
        let mut points = Vec::new();
        let mut edge = start;

        while let Some(after) = next.remove(&edge) {
            points.push(crossing(edge));

            edge = after;
        }

        if points.len() > 3 {
            found.push(points);
        }
    }

    found
}

/// The same line with points that are equally far apart.
fn evenly(points: &[Point], step: f32) -> Vec<Point> {
    let count = points.len();

    let whole: f32 = (0..count).map(|index| long(sub(points[(index + 1) % count], points[index]))).sum();

    let wanted = (whole / step).round().max(8.0) as usize;
    let step = whole / wanted as f32;

    let mut made = Vec::with_capacity(wanted);

    let (mut passed, mut goal) = (0.0, 0.0);

    for index in 0..count {
        let (from, to) = (points[index], points[(index + 1) % count]);
        let length = long(sub(to, from));

        while made.len() < wanted && goal <= passed + length {
            made.push(add(from, times(sub(to, from), (goal - passed) / length.max(1e-6))));

            goal += step;
        }

        passed += length;
    }

    made
}

fn smooth(points: &[Point], grain: f32) -> Option<Loop> {
    let count = points.len();

    let area = (0..count).map(|index| cross(points[index], points[(index + 1) % count])).sum::<f32>() / 2.0;

    if area.abs() < (grain * grain * 0.35).max(3.0) {
        return None;
    }

    let points = evenly(points, (grain * 0.2).max(1.0));

    let trace = Trace { step: spacing(&points), points, grain };

    let pieces = trace.pieces();

    if pieces.is_empty() {
        return Some(round(&trace.points, trace.slack()));
    }

    Some(trace.joined(pieces))
}

fn spacing(points: &[Point]) -> f32 {
    let count = points.len();

    (0..count).map(|index| long(sub(points[(index + 1) % count], points[index]))).sum::<f32>() / count as f32
}

#[derive(Clone, Copy)]
struct Piece {
    from: usize,
    gap: usize,
    start: Point,
    end: Point,
    way: Option<Point>,
}

struct Trace {
    points: Vec<Point>,
    grain: f32,
    step: f32,
}

impl Trace {
    /// How far a line may be off.
    fn slack(&self) -> f32 {
        self.grain * 0.2 + 0.25
    }

    fn at(&self, index: usize) -> Point {
        self.points[index % self.points.len()]
    }

    fn steps(&self, length: f32) -> usize {
        (length / self.step).round().max(1.0) as usize
    }

    /// The straight parts of the line, longest first.
    fn pieces(&self) -> Vec<Piece> {
        let count = self.points.len();

        let mut pieces = self.runs();

        pieces.sort_unstable_by_key(|piece| piece.from);

        let mut taken = vec![false; count];

        for piece in &pieces {
            (0..=piece.gap).for_each(|step| taken[(piece.from + step) % count] = true);
        }

        for index in 0..pieces.len() {
            let next = (index + 1) % pieces.len();

            if next == index {
                break;
            }

            let (one, other) = (pieces[index], pieces[next]);

            let end = one.from + one.gap;
            let gap = (other.from + count * 2 - end) % count;

            if let Some(tip) = self.meeting(&one, &other, gap) {
                (pieces[index].end, pieces[next].start) = (tip, tip);

                (0..=gap).for_each(|step| taken[(end + step) % count] = true);
            }
        }

        let near = self.steps(self.grain * 0.5);

        for corner in self.corners() {
            let is_free = (0..=near).all(|step| !taken[(corner + step) % count] && !taken[(corner + count - step) % count]);

            if is_free {
                let tip = self.tip(corner);

                pieces.push(Piece { from: corner, gap: 0, start: tip, end: tip, way: None });
            }
        }

        pieces.sort_unstable_by_key(|piece| piece.from);

        pieces
    }

    /// The corner in which two straight parts would meet.
    fn meeting(&self, one: &Piece, other: &Piece, gap: usize) -> Option<Point> {
        let (along, across) = (one.way?, other.way?);

        let turn = cross(along, across);

        if gap as f32 * self.step > self.grain * 3.2 + 3.0 || turn.abs() < 0.25 {
            return None;
        }

        let tip = add(one.end, times(along, cross(sub(other.start, one.end), across) / turn));

        let middle = self.at(one.from + one.gap + gap / 2);

        (long(sub(tip, middle)) < self.grain * 0.62 + 0.6).then_some(tip)
    }

    fn off(&self, from: usize, gap: usize) -> f32 {
        let start = self.at(from);
        let way = unit(sub(self.at(from + gap), start));

        (1..gap).map(|step| cross(way, sub(self.at(from + step), start)).abs()).fold(0.0, f32::max)
    }

    fn bulge(&self, from: usize, gap: usize) -> f32 {
        let start = self.at(from);
        let way = unit(sub(self.at(from + gap), start));

        let cut = gap / 10;
        let inside = || (cut..=gap - cut).map(|step| (step as f32 / gap as f32 * 2.0 - 1.0, cross(way, sub(self.at(from + step), start))));

        let count = inside().count() as f32;

        let square = inside().map(|(place, _)| place * place).sum::<f32>() / count;
        let mean = inside().map(|(_, off)| off).sum::<f32>() / count;

        let both: f32 = inside().map(|(place, off)| (place * place - square) * (off - mean)).sum();
        let alone: f32 = inside().map(|(place, _)| (place * place - square).powi(2)).sum();

        (both / alone.max(1e-6)).abs()
    }

    fn ends(&self, from: usize, gap: usize, straight: f32) -> bool {
        const CLEARLY: f32 = 9.0;

        let count = self.points.len();

        let way = sub(self.at(from + gap), self.at(from));
        let least = CLEARLY * straight / long(way).max(1e-6);

        let short = self.steps(self.grain * 1.2 + 1.0);

        let turned = |step: usize, back: bool| {
            let place = |step: usize| if back { self.at(from + count - step % count) } else { self.at(from + gap + step) };

            let beside = if back { sub(place(step), place(step + short)) } else { sub(place(step + short), place(step)) };

            cross(way, beside).atan2(dot(way, beside)).abs()
        };

        [true, false].into_iter().all(|back| (1..=(gap / 2).max(2)).any(|step| turned(step, back) > least))
    }

    fn runs(&self) -> Vec<Piece> {
        let count = self.points.len();

        let straight = self.grain * 0.14 + 0.16;
        let least = self.steps((self.grain * 3.0).max(7.0));

        let most = count * 3 / 4;

        if most <= least {
            return Vec::new();
        }

        let mut found: Vec<(usize, usize)> = (0..count)
            .filter_map(|from| {
                if self.off(from, least) > straight {
                    return None;
                }

                let (mut fits, mut over) = (least, most + 1);

                while over - fits > 1 {
                    let middle = usize::midpoint(fits, over);

                    if self.off(from, middle) <= straight { fits = middle } else { over = middle }
                }

                (self.bulge(from, fits) < straight * 0.4 && self.ends(from, fits, straight)).then_some((from, fits))
            })
            .collect();

        found.sort_by_key(|(from, gap)| (std::cmp::Reverse(*gap), *from));

        let mut taken = vec![false; count];
        let mut runs = Vec::new();

        for (from, gap) in found {
            if (0..=gap).any(|step| taken[(from + step) % count]) {
                continue;
            }

            (0..=gap).for_each(|step| taken[(from + step) % count] = true);

            let trim = self.steps(self.grain * 0.6).min(gap / 5);

            let (from, gap) = ((from + trim) % count, gap - trim * 2);

            runs.push(self.run(from, gap));
        }

        runs
    }

    fn run(&self, from: usize, gap: usize) -> Piece {
        let points: Vec<Point> = (0..=gap).map(|step| self.at(from + step)).collect();

        let (first, last) = (points[0], points[gap]);

        let (middle, mut way) = line(&points);

        if dot(way, sub(last, first)) < 0.0 {
            way = times(way, -1.0);
        }

        let length = long(sub(last, first));

        let level = |off: f32| off.abs() < 0.06 && off.abs() * length < self.grain * 0.4 + 0.4;

        if level(way.1) {
            way = (way.0.signum(), 0.0);
        } else if level(way.0) {
            way = (0.0, way.1.signum());
        }

        let onto = |point: Point| add(middle, times(way, dot(sub(point, middle), way)));

        Piece { from, gap, start: onto(first), end: onto(last), way: Some(way) }
    }

    /// Where the line turns more sharply than a curve would.
    fn corners(&self) -> Vec<usize> {
        const SHARP: f32 = 0.8;
        const SUDDEN: f32 = 0.8;

        let count = self.points.len();

        let near = self.steps(self.grain * 0.9 + 0.6);
        let far = self.steps(self.grain * 2.2 + 1.5);
        let short = self.steps(self.grain * 0.5).max(1);

        if count < far * 3 {
            return Vec::new();
        }

        let turn = |index: usize, reach: usize| {
            let into = sub(self.at(index + count - reach), self.at(index + count - reach - short));
            let out = sub(self.at(index + reach + short), self.at(index + reach));

            cross(into, out).atan2(dot(into, out))
        };

        let turns: Vec<f32> = (0..count).map(|index| turn(index, near)).collect();

        (0..count)
            .filter(|index| {
                let here = turns[*index];

                let around = (1..=near).flat_map(|step| [(index + step) % count, (index + count - step) % count]);

                let is_most = around.clone().all(|other| turns[other].abs() < here.abs() || (turns[other] == here && other > *index));

                here.abs() > SHARP && is_most && here.abs() > turn(*index, far).abs() * SUDDEN
            })
            .collect()
    }

    fn tip(&self, here: usize) -> Point {
        let count = self.points.len();

        let (near, far) = (self.steps(self.grain * 0.8), self.steps(self.grain * 1.9 + 1.0).max(3));

        let side = |back: bool| {
            let some: Vec<Point> = (near.min(far - 2)..=far).map(|step| self.at(if back { here + count - step % count } else { here + step })).collect();

            line(&some)
        };

        let ((first, along), (second, across)) = (side(true), side(false));

        let turn = cross(along, across);

        if turn.abs() < 0.35 {
            return self.at(here);
        }

        let tip = add(first, times(along, cross(sub(second, first), across) / turn));

        if long(sub(tip, self.at(here))) < self.grain * 0.9 + 0.6 { tip } else { self.at(here) }
    }

    /// Puts curves between the straight parts.
    fn joined(&self, pieces: Vec<Piece>) -> Loop {
        let count = self.points.len();

        let mut curves = Vec::new();

        for (index, piece) in pieces.iter().enumerate() {
            let next = pieces[(index + 1) % pieces.len()];

            if piece.way.is_some() {
                curves.push([piece.start, piece.end, piece.end]);
            }

            if piece.end == next.start && pieces.len() > 1 {
                continue;
            }

            let from = piece.from + piece.gap;

            let gap = match (next.from + count * 2 - from) % count {
                0 => count,
                gap => gap,
            };

            let skip = |piece: &Piece| if piece.way.is_some() { 1 } else { self.steps(self.grain * 0.7).min(gap / 4).max(1) };

            let mut span = vec![piece.end];

            span.extend((skip(piece)..=gap.saturating_sub(skip(&next))).map(|step| self.at(from + step)));
            span.push(next.start);

            between(&span, (piece.way, next.way.map(|way| times(way, -1.0))), self.slack(), &mut curves);
        }

        Loop { start: pieces[0].start, curves }
    }
}

fn line(points: &[Point]) -> (Point, Point) {
    let count = points.len() as f32;

    let middle = times(points.iter().fold((0.0, 0.0), |sum, point| add(sum, *point)), 1.0 / count);

    let (mut wide, mut tall, mut both) = (0.0, 0.0, 0.0);

    for point in points {
        let (x, y) = sub(*point, middle);

        wide += x * x;
        tall += y * y;
        both += x * y;
    }

    let angle = (2.0 * both).atan2(wide - tall) / 2.0;

    (middle, (angle.cos(), angle.sin()))
}

fn round(points: &[Point], slack: f32) -> Loop {
    let count = points.len();

    let furthest = |way: Point| (0..count).max_by(|a, b| dot(points[*a], way).total_cmp(&dot(points[*b], way))).unwrap_or(0);

    let mut stops: Vec<(usize, bool)> =
        [((-1.0, 0.0), true), ((0.0, -1.0), false), ((1.0, 0.0), true), ((0.0, 1.0), false)].map(|(way, is_side)| (furthest(way), is_side)).to_vec();

    stops.sort_unstable();
    stops.dedup_by_key(|(at, _)| *at);

    let way = |(at, is_side): (usize, bool)| {
        let across = sub(points[(at + 2) % count], points[(at + count - 2) % count]);

        if is_side { (0.0, 1.0_f32.copysign(across.1)) } else { (1.0_f32.copysign(across.0), 0.0) }
    };

    let mut curves = Vec::new();

    for index in 0..stops.len() {
        let (from, to) = (stops[index], stops[(index + 1) % stops.len()]);

        let gap = if to.0 == from.0 { count } else { (to.0 + count - from.0) % count };

        let span: Vec<Point> = (from.0..=from.0 + gap).map(|at| points[at % count]).collect();

        fit(&span, way(from), times(way(to), -1.0), slack, &mut curves);
    }

    Loop { start: points[stops[0].0], curves }
}

fn between(span: &[Point], (first, last): (Option<Point>, Option<Point>), slack: f32, curves: &mut Vec<[Point; 3]>) {
    let (from, to) = (span[0], span[span.len() - 1]);

    let way = unit(sub(to, from));

    let is_line = first.is_none() && last.is_none() && span.iter().all(|point| cross(way, sub(*point, from)).abs() <= slack);

    if is_line || span.len() < 3 {
        curves.push([from, to, to]);

        return;
    }

    let near = (span.len() / 6).clamp(1, 4);

    if let (Some(first), Some(last)) = (first, last)
        && let Some(curve) = single(span, first, last, slack * 2.0).ok()
    {
        curves.push(curve);

        return;
    }

    let first = first.unwrap_or_else(|| unit(sub(span[near], from)));
    let last = last.unwrap_or_else(|| unit(sub(span[span.len() - 1 - near], to)));

    fit(span, first, last, slack, curves);
}

fn spot(curve: &[Point; 4], at: f32) -> Point {
    let rest = 1.0 - at;

    let parts = [rest * rest * rest, 3.0 * rest * rest * at, 3.0 * rest * at * at, at * at * at];

    curve.iter().zip(parts).fold((0.0, 0.0), |sum, (point, part)| add(sum, times(*point, part)))
}

/// One curve that is close enough everywhere, or else the point where it is furthest off.
fn single(points: &[Point], first: Point, last: Point, slack: f32) -> Result<[Point; 3], usize> {
    const ROUNDS: usize = 6;

    let end = points.len() - 1;

    let mut places = vec![0.0];

    for pair in points.windows(2) {
        places.push(places[places.len() - 1] + long(sub(pair[1], pair[0])));
    }

    let whole = places[end].max(1e-6);

    places.iter_mut().for_each(|place| *place /= whole);

    let mut worst = end / 2;

    for _ in 0..ROUNDS {
        let curve = nearest(points, &places, first, last);

        let (at, off) = points
            .iter()
            .zip(&places)
            .map(|(point, place)| long(sub(spot(&curve, *place), *point)))
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((end / 2, 0.0));

        if off <= slack {
            return Ok([curve[1], curve[2], curve[3]]);
        }

        worst = at;

        if off > slack * 6.0 {
            break;
        }

        for (point, place) in points.iter().zip(&mut places) {
            *place = closer(&curve, *point, *place);
        }
    }

    Err(worst)
}

/// As few curves as it takes, parting the line where one is not enough.
fn fit(points: &[Point], first: Point, last: Point, slack: f32, curves: &mut Vec<[Point; 3]>) {
    const BESIDE: usize = 3;

    let end = points.len() - 1;
    let (from, to) = (points[0], points[end]);

    if points.len() < 4 {
        let third = long(sub(to, from)) / 3.0;

        curves.push([add(from, times(first, third)), add(to, times(last, third)), to]);

        return;
    }

    match single(points, first, last, slack) {
        Ok(curve) => curves.push(curve),
        Err(worst) => {
            let edge = (end / 4).min(BESIDE);
            let worst = worst.clamp(edge.max(1), end - edge.max(1));

            let way = unit(sub(points[(worst + BESIDE).min(end)], points[worst.saturating_sub(BESIDE)]));

            fit(&points[..=worst], first, times(way, -1.0), slack, curves);
            fit(&points[worst..], way, last, slack, curves);
        }
    }
}

fn nearest(points: &[Point], places: &[f32], first: Point, last: Point) -> [Point; 4] {
    let (from, to) = (points[0], points[points.len() - 1]);

    let (mut a, mut b, mut c, mut x, mut y) = (0.0, 0.0, 0.0, 0.0, 0.0);

    for (point, at) in points.iter().zip(places) {
        let rest = 1.0 - at;

        let (one, two) = (times(first, 3.0 * rest * rest * at), times(last, 3.0 * rest * at * at));

        let ends = rest * rest * rest + 3.0 * rest * rest * at;

        let off = sub(*point, add(times(from, ends), times(to, 1.0 - ends)));

        a += dot(one, one);
        b += dot(one, two);
        c += dot(two, two);
        x += dot(one, off);
        y += dot(two, off);
    }

    let chord = long(sub(to, from));
    let base = a * c - b * b;

    let (mut out, mut into) = if base.abs() > 1e-6 { ((x * c - y * b) / base, (a * y - b * x) / base) } else { (0.0, 0.0) };

    if out < chord * 0.01 || into < chord * 0.01 || out > chord * 3.0 || into > chord * 3.0 {
        (out, into) = (chord / 3.0, chord / 3.0);
    }

    [from, add(from, times(first, out)), add(to, times(last, into)), to]
}

fn closer(curve: &[Point; 4], point: Point, at: f32) -> f32 {
    let rest = 1.0 - at;

    let ways = [sub(curve[1], curve[0]), sub(curve[2], curve[1]), sub(curve[3], curve[2])];
    let bends = [sub(ways[1], ways[0]), sub(ways[2], ways[1])];

    let speed = add(add(times(ways[0], 3.0 * rest * rest), times(ways[1], 6.0 * rest * at)), times(ways[2], 3.0 * at * at));
    let bend = add(times(bends[0], 6.0 * rest), times(bends[1], 6.0 * at));

    let off = sub(spot(curve, at), point);

    let slope = dot(speed, speed) + dot(off, bend);

    if slope.abs() < 1e-6 { at } else { (at - dot(off, speed) / slope).clamp(0.0, 1.0) }
}

fn bounds(layers: &[Layer]) -> Option<(Point, Point)> {
    const PARTS: usize = 8;

    let mut found: Option<(Point, Point)> = None;

    for each in layers.iter().flat_map(|layer| &layer.loops) {
        let mut from = each.start;

        for [first, second, to] in &each.curves {
            for part in 0..=PARTS {
                let (x, y) = spot(&[from, *first, *second, *to], part as f32 / PARTS as f32);

                let ((left, top), (right, bottom)) = found.unwrap_or(((x, y), (x, y)));

                found = Some(((left.min(x), top.min(y)), (right.max(x), bottom.max(y))));
            }

            from = *to;
        }
    }

    found
}

/// The signs in the middle, as large as this part of the side.
pub fn svg(layers: &[Layer], ink: [u8; 3], part: f32, side: f32) -> Option<String> {
    let ((left, top), (right, bottom)) = bounds(layers)?;

    let scale = side * part / (right - left).max(bottom - top).max(1e-6);

    let place = |(x, y): Point| ((x - f32::midpoint(left, right)) * scale + side / 2.0, (y - f32::midpoint(top, bottom)) * scale + side / 2.0);

    written(layers, ink, side, &place)
}

/// The same where and as large as it was, to compare it.
pub fn as_it_was(layers: &[Layer], side: usize) -> Option<String> {
    written(layers, [255; 3], side as f32, &|point| point)
}

/// How much of the ink is somewhere else, 0 for none.
pub fn differs(mask: &[f32], made: &[f32], side: usize, grain: f32) -> f32 {
    let cells = (side as f32 / grain.max(2.0)).round().max(1.0) as usize;

    let mut sums = vec![0.0_f32; cells * cells];

    for (index, (was, is)) in mask.iter().zip(made).enumerate() {
        sums[index / side * cells / side * cells + index % side * cells / side] += is - was;
    }

    sums.iter().map(|sum| sum.abs()).sum::<f32>() / mask.iter().sum::<f32>().max(1.0)
}

fn written(layers: &[Layer], [red, green, blue]: [u8; 3], side: f32, place: &dyn Fn(Point) -> Point) -> Option<String> {
    let mut text = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{side}\" height=\"{side}\" fill=\"#{red:02x}{green:02x}{blue:02x}\">");

    for layer in layers {
        write!(text, "<path opacity=\"{:.2}\" d=\"", layer.opacity).ok()?;

        for each in &layer.loops {
            let (x, y) = place(each.start);

            write!(text, "M{x:.2} {y:.2}").ok()?;

            let mut from = each.start;

            for [first, second, to] in &each.curves {
                let (x, y) = place(*to);

                if *first == from && second == to {
                    write!(text, "L{x:.2} {y:.2}").ok()?;
                } else {
                    let ((a, b), (c, d)) = (place(*first), place(*second));

                    write!(text, "C{a:.2} {b:.2} {c:.2} {d:.2} {x:.2} {y:.2}").ok()?;
                }

                from = *to;
            }

            text.push('Z');
        }

        text.push_str("\"/>");
    }

    text.push_str("</svg>\n");

    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(side: usize, inside: impl Fn(f32, f32) -> bool) -> Vec<f32> {
        const FINE: usize = 8;

        (0..side * side)
            .map(|index| {
                let place = |pixel: usize, part: usize| pixel as f32 + (part as f32 + 0.5) / FINE as f32;

                let hits = (0..FINE * FINE).filter(|part| inside(place(index % side, part % FINE), place(index / side, part / FINE))).count();

                hits as f32 / (FINE * FINE) as f32
            })
            .collect()
    }

    #[test]
    fn a_square_is_four_lines() {
        let found = layers(&mask(64, |x, y| (10.0..50.0).contains(&x) && (20.0..44.0).contains(&y)), 64, 1.0);

        assert_eq!((found.len(), found[0].loops.len(), found[0].loops[0].curves.len()), (1, 1, 4));

        let ((left, top), (right, bottom)) = bounds(&found).unwrap();

        for (is, wanted) in [(left, 10.0), (top, 20.0), (right, 50.0), (bottom, 44.0)] {
            assert!((is - wanted).abs() < 0.3, "{is} is not {wanted}");
        }
    }

    #[test]
    fn a_ring_is_two_round_loops() {
        let found = layers(&mask(64, |x, y| (12.0..24.0).contains(&(x - 32.0).hypot(y - 32.0))), 64, 1.0);

        let loops = &found[0].loops;

        assert_eq!(loops.len(), 2);

        for each in loops {
            assert!(each.curves.len() <= 8, "{} curves", each.curves.len());

            let mut from = each.start;

            for [first, second, to] in &each.curves {
                let far = long(sub(spot(&[from, *first, *second, *to], 0.5), (32.0, 32.0)));

                assert!((far - 12.0).abs() < 0.5 || (far - 24.0).abs() < 0.5, "{far}");

                from = *to;
            }
        }
    }

    #[test]
    fn a_pale_part_stays_pale() {
        let whole = mask(64, |x, _| (8.0..56.0).contains(&x));

        let found = layers(&whole.iter().enumerate().map(|(index, part)| if index % 64 < 32 { part * 0.4 } else { *part }).collect::<Vec<_>>(), 64, 1.0);

        assert_eq!(found.len(), 2);
        assert!((found[0].opacity - 0.4).abs() < 0.03 && (found[1].opacity - 1.0).abs() < 0.001);
    }

    #[test]
    fn a_part_that_fades_becomes_whole() {
        let whole = mask(64, |x, _| (8.0..56.0).contains(&x));

        let fading: Vec<f32> = whole.iter().enumerate().map(|(index, part)| part * (0.3 + (index / 64) as f32 / 90.0)).collect();

        let even = without_shades(&fading, 64, 1.0).unwrap();

        assert!(even[10 * 64 + 30] > 0.6 && even[40 * 64 + 30] == 1.0 && even[2] == 0.0);
        assert!(without_shades(&whole, 64, 1.0).is_none());

        let pale: Vec<f32> = whole.iter().enumerate().map(|(index, part)| if index % 64 < 32 { part * 0.4 } else { *part }).collect();

        assert!(without_shades(&pale, 64, 1.0).is_none());
    }

    #[test]
    fn nothing_is_nothing() {
        assert!(layers(&[0.0; 32 * 32], 32, 1.0).is_empty());
    }
}
