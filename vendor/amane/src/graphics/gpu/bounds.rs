use crate::graphics::path::Segment;
use crate::graphics::{Area, BezierPath, Transform};

/*
 * where on the window something may leave a mark, rather a bit too big than
 * too small: only this part is drawn apart, laid down or kept
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

// a part of the window in whole pixels, never empty
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Bounds {
    pub fn area(area: Area) -> Self {
        Self {
            left: area.x,
            top: area.y,
            right: area.x + area.width,
            bottom: area.y + area.height,
        }
    }

    // around the area's four corners, wherever the transform puts them
    pub fn mapped(area: Area, transform: Transform) -> Self {
        let right = area.x + area.width;
        let bottom = area.y + area.height;

        let corners = [
            (area.x, area.y),
            (right, area.y),
            (area.x, bottom),
            (right, bottom),
        ];

        let points = corners.map(|(x, y)| transform.map(x, y));

        Self::around(points).unwrap_or(Self::area(Area::new(0.0, 0.0, 0.0, 0.0)))
    }

    // a curve never leaves the box around its handles; reach is how far a line goes past its path
    pub fn path(path: &BezierPath, transform: Transform, reach: f32) -> Option<Self> {
        let points = path.segments.iter().flat_map(|segment| match *segment {
            Segment::MoveTo(x, y) | Segment::LineTo(x, y) => [(x, y); 3],
            Segment::QuadTo(x1, y1, x, y) => [(x1, y1), (x, y), (x, y)],
            Segment::CubicTo(x1, y1, x2, y2, x, y) => [(x1, y1), (x2, y2), (x, y)],

            // back to a point that is in the path already
            Segment::Close => [(f32::NAN, f32::NAN); 3],
        });

        let own = Self::around(points)?.grow(reach);

        let area = Area::new(
            own.left,
            own.top,
            own.right - own.left,
            own.bottom - own.top,
        );

        Some(Self::mapped(area, transform))
    }

    // min and max pass over what is not a number
    fn around(points: impl IntoIterator<Item = (f32, f32)>) -> Option<Self> {
        let mut bounds = Self {
            left: f32::INFINITY,
            top: f32::INFINITY,
            right: f32::NEG_INFINITY,
            bottom: f32::NEG_INFINITY,
        };

        for (x, y) in points {
            bounds.left = bounds.left.min(x);
            bounds.top = bounds.top.min(y);
            bounds.right = bounds.right.max(x);
            bounds.bottom = bounds.bottom.max(y);
        }

        (bounds.left <= bounds.right && bounds.top <= bounds.bottom).then_some(bounds)
    }

    pub fn grow(self, reach: f32) -> Self {
        Self {
            left: self.left - reach,
            top: self.top - reach,
            right: self.right + reach,
            bottom: self.bottom + reach,
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    // none when they don't meet
    pub fn common(self, other: Self) -> Option<Self> {
        let common = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };

        (common.left < common.right && common.top < common.bottom).then_some(common)
    }

    pub fn meets(self, other: Self) -> bool {
        self.common(other).is_some()
    }

    pub fn pixels(self) -> f32 {
        (self.right - self.left) * (self.bottom - self.top)
    }

    // the whole pixels it touches inside a region, and one more each way for soft edges
    pub fn region(self, within: Region) -> Option<Region> {
        let touched = self.grow(1.0).common(within.bounds())?;

        let x = touched.left.floor() as u32;
        let y = touched.top.floor() as u32;

        Some(Region {
            x,
            y,
            width: touched.right.ceil() as u32 - x,
            height: touched.bottom.ceil() as u32 - y,
        })
    }
}

impl Region {
    pub fn whole(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    pub fn bounds(self) -> Bounds {
        Bounds {
            left: self.x as f32,
            top: self.y as f32,
            right: (self.x + self.width) as f32,
            bottom: (self.y + self.height) as f32,
        }
    }

    // what turns a place in the window into one in the region
    pub fn shift(self) -> Transform {
        Transform::from_translate(-(self.x as f32), -(self.y as f32))
    }

    pub fn common(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);

        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);

        (x < right && y < bottom).then(|| Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{Corners, PathBuilder};

    const WINDOW: Region = Region {
        x: 0,
        y: 0,
        width: 100,
        height: 80,
    };

    #[test]
    fn a_region_holds_every_pixel_touched_and_stays_in_the_window() {
        let bounds = Bounds::area(Area::new(10.4, 20.6, 5.0, 5.0));

        let region = bounds.region(WINDOW).unwrap();

        assert_eq!((region.x, region.y), (9, 19));
        assert_eq!((region.width, region.height), (8, 8));

        let hanging = Bounds::area(Area::new(-20.0, 70.0, 500.0, 500.0));

        let region = hanging.region(WINDOW).unwrap();

        assert_eq!((region.x, region.y), (0, 69));
        assert_eq!((region.width, region.height), (100, 11));

        let outside = Bounds::area(Area::new(200.0, 0.0, 10.0, 10.0));

        assert_eq!(outside.region(WINDOW), None);
    }

    #[test]
    fn a_turned_line_stays_inside_its_bounds() {
        let mut path = PathBuilder::new();

        path.move_to(0.0, 0.0);
        path.line_to(10.0, 0.0);

        let path = path.finish().unwrap();

        let turned = Transform::from_rotate(90.0);

        let bounds = Bounds::path(&path, turned, 2.0).unwrap();

        assert!((bounds.left - -2.0).abs() < 0.001);
        assert!((bounds.right - 2.0).abs() < 0.001);
        assert!((bounds.top - -2.0).abs() < 0.001);
        assert!((bounds.bottom - 12.0).abs() < 0.001);
    }

    #[test]
    fn a_closed_path_is_not_pulled_to_the_corner() {
        let path = Area::new(30.0, 40.0, 10.0, 10.0)
            .trace(Corners::from(3.0))
            .unwrap();

        let bounds = Bounds::path(&path, Transform::IDENTITY, 0.0).unwrap();

        assert_eq!(bounds, Bounds::area(Area::new(30.0, 40.0, 10.0, 10.0)));
    }
}
