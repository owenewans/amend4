use vello::Scene;
use vello::kurbo::{self, Affine, Shape};
use vello::peniko::{Fill, Mix};

use crate::graphics::renderer::Command;
use crate::graphics::{Area, BezierPath, Color, Corners, Transform};

use super::Painter;
use super::canvas::Canvas;
use super::convert::{affine, bezier, paint};

impl Painter {
    // the commands are drawn into a group that vello only shows inside the rounded rectangle
    pub(super) fn clip(
        &mut self,
        scene: &mut Scene,
        area: Area,
        radius: Corners,
        transform: Transform,
        commands: &[Command],
        shift: Transform,
    ) {
        let Some(path) = area.trace(radius) else {
            return;
        };

        scene.push_layer(
            Fill::NonZero,
            Mix::Normal,
            1.0,
            affine(transform),
            &bezier(&path),
        );

        for command in commands {
            self.add(scene, command, shift);
        }

        scene.pop_layer();
    }

    // erases everything on the canvas that lies outside the path
    pub(super) fn trim(&mut self, canvas: &Canvas, path: &BezierPath, transform: Transform) {
        let region = canvas.region;

        let whole = kurbo::Rect::new(0.0, 0.0, f64::from(region.width), f64::from(region.height));

        let mut outside = affine(transform.post_concat(region.shift())) * bezier(path);

        for element in whole.path_elements(0.1) {
            outside.push(element);
        }

        // with the canvas around the path, even-odd fills only the part between them
        let mut scene = Scene::new();

        scene.fill(
            Fill::EvenOdd,
            Affine::IDENTITY,
            paint(Color::WHITE),
            None,
            &outside,
        );

        self.erase_covered(&scene, region, canvas, 1.0);
    }
}
