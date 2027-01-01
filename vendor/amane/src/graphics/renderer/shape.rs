use std::sync::Arc;

use crate::graphics::image::Picture;
use crate::graphics::{Area, BezierPath, Cap, Color, Corners, Gradient, Renderer, Transform};

use super::Command;

impl Renderer {
    pub fn rectangle(&mut self, area: Area, color: Color, radius: Corners) {
        /*
         * an invisible fill still counts as drawing, and one before a shader
         * makes the gpu run a whole extra drawing pass each frame
         */
        if color.a == 0 {
            return;
        }

        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }

        self.commands.push(Command::Rectangle {
            area,
            radius,
            transform: self.transform,
            color,
        });
    }

    pub fn border(&mut self, area: Area, radius: Corners, thickness: f32, color: Color) {
        // a zero width line would still draw as a hairline
        if thickness == 0.0 || color.a == 0 {
            return;
        }

        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }

        self.commands.push(Command::Border {
            area,
            radius,
            thickness,
            transform: self.transform,
            color,
        });
    }

    // the gradient spreads across the rectangle, not the whole window
    pub fn gradient(&mut self, area: Area, gradient: &Gradient, radius: Corners) {
        let Some(path) = area.trace(radius) else {
            return;
        };

        self.commands.push(Command::Gradient {
            path,
            area,
            transform: self.transform,
            gradient: gradient.clone(),
        });
    }

    pub fn image(
        &mut self,
        area: Area,
        radius: Corners,
        image: Arc<Picture>,
        placement: Area,
        flipped: (bool, bool),
    ) {
        // an empty rectangle shows none of the image
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }

        let (area, placement) = self.on_whole_pixels(area, placement);

        // a flipped side is drawn from its other end backwards
        let along = |start: f32, long: f32, pixels: u32, flipped: bool| {
            let scale = long / pixels as f32;

            if flipped {
                (-scale, start + long)
            } else {
                (scale, start)
            }
        };

        let (horizontal_scale, x) = along(placement.x, placement.width, image.width(), flipped.0);
        let (vertical_scale, y) = along(placement.y, placement.height, image.height(), flipped.1);

        let image_transform = Transform::from_row(horizontal_scale, 0.0, 0.0, vertical_scale, x, y);

        let transform = image_transform.post_concat(self.transform);

        // the image can reach past the rectangle, the clip keeps it inside the rounded shape
        self.commands.push(Command::Image {
            image,
            transform,
            area,
            radius,
            clip_transform: self.transform,
        });
    }

    // the pixels of the screen that a small area takes, none for a large one or one in motion
    pub fn whole(&self, area: Area) -> Option<(Area, u32, u32)> {
        const MOST: f32 = 192.0;

        let scale = self
            .transform
            .even_scale()
            .filter(|scale| (scale - self.scale).abs() < 0.0001)?;

        let (width, height) = ((area.width * scale).round(), (area.height * scale).round());

        if width < 1.0 || height < 1.0 || width > MOST || height > MOST {
            return None;
        }

        let (x, y) = self.transform.map(area.x, area.y);

        let place = |start: f32, long: f32, whole: f32| {
            (start + (long * scale - whole) / 2.0).round() - start
        };

        let (right, down) = (place(x, area.width, width), place(y, area.height, height));

        let whole = Area::new(
            area.x + right / scale,
            area.y + down / scale,
            width / scale,
            height / scale,
        );

        Some((whole, width as u32, height as u32))
    }

    // a small picture moves by less than a pixel to start on one, as text does
    fn on_whole_pixels(&self, area: Area, placement: Area) -> (Area, Area) {
        const SMALL: f32 = 64.0;

        let Some(scale) = self.transform.even_scale() else {
            return (area, placement);
        };

        let off = |start: f32, long: f32| {
            let pixels = long * scale;

            let is_whole = pixels <= SMALL && (pixels - pixels.round()).abs() < 0.02;

            if is_whole {
                (start.round() - start) / scale
            } else {
                0.0
            }
        };

        let (x, y) = self.transform.map(placement.x, placement.y);

        let (right, down) = (off(x, placement.width), off(y, placement.height));

        let moved = |area: Area| Area::new(area.x + right, area.y + down, area.width, area.height);

        (moved(area), moved(placement))
    }

    // the path is in the area's own coordinates, with 0,0 at its top left corner
    pub fn fill_path(&mut self, path: &BezierPath, area: Area, color: Color) {
        self.commands.push(Command::Fill {
            path: path.clone(),
            transform: self.inside(area),
            color,
        });
    }

    pub fn stroke_path(
        &mut self,
        path: &BezierPath,
        area: Area,
        thickness: f32,
        color: Color,
        cap: Cap,
    ) {
        self.commands.push(Command::Stroke {
            path: path.clone(),
            transform: self.inside(area),
            thickness,
            color,
            cap,
        });
    }

    // moves the path to where the area sits before scaling it like everything else
    fn inside(&self, area: Area) -> Transform {
        let offset = Transform::from_row(1.0, 0.0, 0.0, 1.0, area.x, area.y);

        offset.post_concat(self.transform)
    }
}
