use std::sync::Arc;

use vello::Scene;
use vello::peniko::{Fill, ImageAlphaType, ImageBrush, ImageData, ImageQuality};
use vello::wgpu::Texture;

use crate::graphics::image::Picture;
use crate::graphics::{Area, Corners, Transform};

use super::convert::{affine, bezier};
use super::{Painter, picture};

impl Painter {
    pub(super) fn draw_image(
        &mut self,
        scene: &mut Scene,
        image: &Arc<Picture>,
        transform: Transform,
        area: Area,
        radius: Corners,
        clip_transform: Transform,
    ) {
        let Some(clip) = area.trace(radius) else {
            return;
        };

        self.note_shown(image);

        let is_exact = transform
            .even_scale()
            .is_some_and(|scale| (scale - 1.0).abs() < 0.0001);

        // bicubic keeps a large image smooth when it shrinks to fit
        let quality = if is_exact {
            ImageQuality::Low
        } else {
            ImageQuality::High
        };

        let brush = ImageBrush::new(self.image(image)).with_quality(quality);

        scene.push_clip_layer(Fill::NonZero, affine(clip_transform), &bezier(&clip));

        scene.draw_image(&brush, affine(transform));

        scene.pop_layer();
    }

    // most images were sent already by the thread that decoded them
    pub(super) fn texture(&mut self, image: &Picture) -> Texture {
        image.texture(|bitmap| picture::upload(&self.device, &self.queue, bitmap))
    }

    /*
     * vello throws its image atlas away after a scene without images, but
     * still counts the images in it as uploaded, so they are sent again
     */
    pub(super) fn keep_atlas(&mut self, scene: &Scene) {
        if scene.encoding().resources.patches.is_empty() {
            self.atlas_dropped = true;

            return;
        }

        if !self.atlas_dropped {
            return;
        }

        self.atlas_dropped = false;

        let Some(vello) = &mut self.vello else {
            return;
        };

        for image in self.images.values() {
            vello.mark_override_image_dirty(image);
        }

        for glyph in self.glyphs.values().flatten() {
            vello.mark_override_image_dirty(glyph.image());
        }
    }

    // the texture the quads draw from, in the form vello knows images in
    fn image(&mut self, image: &Picture) -> ImageData {
        if let Some(known) = self.images.get(&image.key()) {
            return known.clone();
        }

        let texture = self.texture(image);

        let mut data = self.vello().register_texture(texture);

        data.alpha_type = ImageAlphaType::AlphaPremultiplied;

        self.images.insert(image.key(), data.clone());

        data
    }
}
