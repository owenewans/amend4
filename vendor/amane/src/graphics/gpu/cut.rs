use vello::Scene;
use vello::wgpu::{BlendComponent, BlendFactor, BlendOperation, BlendState, Device, TextureFormat};

use crate::graphics::{BezierPath, Color, Transform};

use super::bounds::{Bounds, Region};
use super::canvas::Canvas;
use super::flush::{Look, place};
use super::pass::Pass;
use super::{Painter, shape};

impl Painter {
    // the shape is drawn alone, then as much as it covers is taken away from the canvas
    pub(super) fn cut(
        &mut self,
        canvas: &Canvas,
        path: &BezierPath,
        transform: Transform,
        strength: f32,
    ) {
        let bounds = Bounds::path(path, transform, 0.0);

        let Some(region) = bounds.and_then(|bounds| bounds.region(canvas.region)) else {
            return;
        };

        let mut scene = Scene::new();

        shape::fill(
            &mut scene,
            path,
            transform.post_concat(region.shift()),
            Color::WHITE,
        );

        self.erase_covered(&scene, region, canvas, strength);
    }

    // takes away from the canvas as much as the scene covers
    pub(super) fn erase_covered(
        &mut self,
        scene: &Scene,
        region: Region,
        canvas: &Canvas,
        strength: f32,
    ) {
        // the shape's alpha is scaled by the strength
        let look = Look {
            opacity: strength,
            plain: true,
            clip: None,
        };

        let Some(settings) = place(region, canvas.region, look) else {
            return;
        };

        let (coverage, view) = self.render(scene, region);

        let mut encoder = self.take_encoder();

        let format = canvas.format();

        self.erase
            .entry(format)
            .or_insert_with(|| erase(&self.device, format))
            .run(&self.device, &mut encoder, &view, canvas, settings);

        self.keep_encoder(encoder);

        self.give_back(coverage);
    }
}

// keeps only the part of the canvas the shape leaves uncovered, whatever color the shape is
fn erase(device: &Device, format: TextureFormat) -> Pass {
    Pass::new(device, "composite", format, Some(erase_blend()))
}

pub(super) fn erase_blend() -> BlendState {
    let keep_uncovered = BlendComponent {
        src_factor: BlendFactor::Zero,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
        operation: BlendOperation::Add,
    };

    BlendState {
        color: keep_uncovered,
        alpha: keep_uncovered,
    }
}
