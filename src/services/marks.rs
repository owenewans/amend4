//! What is drawn on a screenshot: strokes, arrows, boxes and blurred areas.

use amane::{Color, Point};
use resvg::tiny_skia::{
    self, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Stroke, Transform,
};

use super::frames::{Area, Frame};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pen,
    Arrow,
    Box,
    Marker,
    Blur,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mark {
    pub tool: Tool,
    pub color: Color,
    /// Where the pointer went, in the units of the screen. Only the pen and the marker need more
    /// than the first and the last one.
    pub points: Vec<Point>,
}

impl Mark {
    pub fn width(&self) -> f32 {
        match self.tool {
            Tool::Marker => 18.0,
            Tool::Blur => 0.0,
            _ => 4.0,
        }
    }

    pub fn ends(&self) -> (Point, Point) {
        (self.points.first().copied().unwrap_or_default(), self.points.last().copied().unwrap_or_default())
    }

    /// The area between where it began and where it ended.
    pub fn area(&self) -> Area {
        let (from, to) = self.ends();

        Area::new(from.x.min(to.x), from.y.min(to.y), (from.x - to.x).abs(), (from.y - to.y).abs())
    }

    /// The two short lines at the tip of an arrow, as their outer ends.
    pub fn tip(&self) -> [Point; 2] {
        let (from, to) = self.ends();

        let angle = (to.y - from.y).atan2(to.x - from.x);
        let size = (from.x - to.x).hypot(from.y - to.y).min(18.0);

        [0.6_f32, -0.6].map(|side| Point {
            x: to.x - size * (angle + side).cos(),
            y: to.y - size * (angle + side).sin(),
        })
    }

    /// See-through, so what it marks can still be read.
    pub fn ink(&self) -> Color {
        if self.tool == Tool::Marker { crate::theme::alpha(self.color, 0.42) } else { self.color }
    }
}

/// How coarse a blurred area is, in the units of the screen.
const COARSE: f32 = 12.0;

/// Cuts an area out of a frame with everything drawn on it.
pub fn render(frame: &Frame, area: Area, scale: f32, marks: &[Mark]) -> Frame {
    let mut frame = frame.clone();

    // what is hidden goes first: lines may be drawn over it
    for mark in marks.iter().filter(|mark| mark.tool == Tool::Blur) {
        hide(&mut frame, mark.area().times(scale), scale);
    }

    let cut = area.times(scale);

    let mut cropped = frame.crop(cut);

    let drawn: Vec<&Mark> = marks.iter().filter(|mark| mark.tool != Tool::Blur && mark.points.len() > 1).collect();

    if drawn.is_empty() || cropped.pixels.is_empty() {
        return cropped;
    }

    let Some(mut canvas) = Pixmap::new(cropped.width as u32, cropped.height as u32) else {
        return cropped;
    };

    for (pixel, color) in canvas.pixels_mut().iter_mut().zip(cropped.pixels.chunks_exact(3)) {
        *pixel = PremultipliedColorU8::from_rgba(color[0], color[1], color[2], 255).expect("opaque colours are valid");
    }

    let onto = Transform::from_translate(-area.x, -area.y).post_scale(scale, scale);

    for mark in drawn {
        let ink = mark.ink();

        let mut paint = Paint::default();

        paint.set_color_rgba8(ink.red(), ink.green(), ink.blue(), ink.alpha());
        paint.anti_alias = true;

        let stroke = Stroke { width: mark.width(), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };

        if let Some(path) = path(mark) {
            canvas.stroke_path(&path, &paint, &stroke, onto, None);
        }
    }

    cropped.pixels = canvas.pixels().iter().flat_map(|pixel| [pixel.red(), pixel.green(), pixel.blue()]).collect();

    cropped
}

fn path(mark: &Mark) -> Option<tiny_skia::Path> {
    let mut path = PathBuilder::new();

    let (from, to) = mark.ends();

    match mark.tool {
        Tool::Pen | Tool::Marker => {
            for (index, (x, y)) in smooth(&mark.points).into_iter().enumerate() {
                if index == 0 { path.move_to(x, y) } else { path.line_to(x, y) }
            }
        }
        Tool::Arrow => {
            let [left, right] = mark.tip();

            path.move_to(from.x, from.y);
            path.line_to(to.x, to.y);
            path.move_to(left.x, left.y);
            path.line_to(to.x, to.y);
            path.line_to(right.x, right.y);
        }
        Tool::Box => {
            let area = mark.area();

            path.push_rect(tiny_skia::Rect::from_xywh(area.x, area.y, area.width, area.height)?);
        }
        Tool::Blur => {}
    }

    path.finish()
}

/// A hand-drawn line with its corners cut, twice, which is what makes it look drawn in one go.
pub fn smooth(points: &[Point]) -> Vec<(f32, f32)> {
    let mut line: Vec<(f32, f32)> = points.iter().map(|point| (point.x, point.y)).collect();

    for _ in 0..2 {
        if line.len() < 3 {
            break;
        }

        let mut cut = vec![line[0]];

        for pair in line.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);

            cut.push((ax * 0.75 + bx * 0.25, ay * 0.75 + by * 0.25));
            cut.push((ax * 0.25 + bx * 0.75, ay * 0.25 + by * 0.75));
        }

        cut.push(line[line.len() - 1]);

        line = cut;
    }

    line
}

type Cut = (usize, usize, usize, usize);

/// Large squares of the average colours in an area. What they stand for cannot be got back.
pub fn tiles(frame: &Frame, (left, top, width, height): Cut, scale: f32) -> Vec<(Cut, [u8; 3])> {
    let (right, bottom) = ((left + width).min(frame.width), (top + height).min(frame.height));

    // a large area gets larger squares, or drawing them all would take too long
    let size = (COARSE * scale).max((width as f32 * height as f32 / 700.0).sqrt()).max(2.0) as usize;

    let mut found = Vec::new();

    for y in (top..bottom).step_by(size) {
        for x in (left..right).step_by(size) {
            let (end_x, end_y) = ((x + size).min(right), (y + size).min(bottom));

            let mut sums = [0_u32; 3];

            for row in y..end_y {
                for column in x..end_x {
                    for (sum, value) in sums.iter_mut().zip(frame.at(column, row)) {
                        *sum += u32::from(value);
                    }
                }
            }

            let count = ((end_x - x) * (end_y - y)) as u32;

            found.push(((x, y, end_x - x, end_y - y), sums.map(|sum| (sum / count) as u8)));
        }
    }

    found
}

fn hide(frame: &mut Frame, cut: Cut, scale: f32) {
    for ((x, y, width, height), color) in tiles(frame, cut, scale) {
        for row in y..y + height {
            for column in x..x + width {
                let at = (row * frame.width + column) * 3;

                frame.pixels[at..at + 3].copy_from_slice(&color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    #[test]
    fn marks_end_up_where_they_were_drawn() {
        let frame = Frame { width: 80, height: 60, pixels: vec![0; 80 * 60 * 3] };

        let red = Color::rgb(255, 0, 0);

        let line = Mark { tool: Tool::Pen, color: red, points: vec![point(12.0, 20.0), point(38.0, 20.0)] };

        // twice as many pixels as units, cut from the middle
        let made = render(&frame, Area::new(10.0, 10.0, 28.0, 20.0), 2.0, &[line]);

        assert_eq!((made.width, made.height), (56, 40));
        assert_eq!(made.at(20, 20), [255, 0, 0]);
        assert_eq!(made.at(20, 32), [0, 0, 0]);
    }

    #[test]
    fn hidden_areas_hold_one_colour() {
        let pixels = (0..40 * 40).flat_map(|at| if at % 2 == 0 { [200, 200, 200] } else { [0, 0, 0] }).collect();

        let frame = Frame { width: 40, height: 40, pixels };

        let mark = Mark { tool: Tool::Blur, color: Color::BLACK, points: vec![point(0.0, 0.0), point(24.0, 24.0)] };

        let made = render(&frame, Area::new(0.0, 0.0, 40.0, 40.0), 1.0, &[mark]);

        assert_eq!(made.at(3, 3), made.at(10, 7));
        assert_ne!(made.at(30, 30), made.at(31, 30));
    }
}
