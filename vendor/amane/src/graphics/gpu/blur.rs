use vello::Scene;
use vello::kurbo::{Affine, Point, Shape};
use vello::peniko::{Fill, ImageAlphaType, ImageBrush, ImageQuality};
use vello::wgpu::{Extent3d, Origin3d, TexelCopyTextureInfo, TextureAspect, TextureFormat};

use crate::graphics::{BezierPath, Transform};

use super::bounds::Region;
use super::canvas::Canvas;
use super::convert::{affine, bezier};
use super::flush::Look;
use super::pass::{Pass, Settings};
use super::{Painter, texture};

impl Painter {
    // blurs a copy of what the canvas holds inside the path, and lays it over that part
    pub(super) fn blur(
        &mut self,
        canvas: &Canvas,
        path: &BezierPath,
        transform: Transform,
        amount: f32,
    ) {
        // the amount is in logical pixels, the copy is in real ones
        let amount = f64::from(amount);

        let reach = affine(transform);
        let reach = reach * Point::new(amount, amount) - reach * Point::ZERO;

        let shift = canvas.region.shift();

        let shape = affine(transform.post_concat(shift)) * bezier(path);

        let bounds = shape.bounding_box();

        // a rectangle hanging past the window edge only blurs the part inside
        let left = f64::max(bounds.x0.floor(), 0.0);
        let top = f64::max(bounds.y0.floor(), 0.0);
        let right = f64::min(bounds.x1.ceil(), f64::from(canvas.region.width));
        let bottom = f64::min(bounds.y1.ceil(), f64::from(canvas.region.height));

        if right <= left || bottom <= top {
            return;
        }

        let x = left as u32;
        let y = top as u32;
        let width = (right - left) as u32;
        let height = (bottom - top) as u32;

        let whole = Region::whole(width, height);

        let first = Canvas::new(texture::blur(&self.device, width, height), whole);
        let second = Canvas::new(texture::blur(&self.device, width, height), whole);

        self.settle(canvas);

        let mut encoder = self.take_encoder();

        let area = TexelCopyTextureInfo {
            texture: &canvas.texture,
            mip_level: 0,
            origin: Origin3d { x, y, z: 0 },
            aspect: TextureAspect::All,
        };

        let size = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        encoder.copy_texture_to_texture(area, first.texture.as_image_copy(), size);

        let horizontal_reach = reach.x.round() as f32;
        let vertical_reach = reach.y.round() as f32;

        let box_blur = self.box_blur.get_or_insert_with(|| {
            Pass::new(&self.device, "box_blur", TextureFormat::Rgba8Unorm, None)
        });

        let settings = |numbers| Settings {
            numbers,
            clip: None,
            part: None,
        };

        // three box blurs in a row look close to a gaussian blur
        for _ in 0..3 {
            let along_row = settings([1.0, 0.0, horizontal_reach, 0.0]);
            let along_column = settings([0.0, 1.0, vertical_reach, 0.0]);

            box_blur.run(&self.device, &mut encoder, &first.view, &second, along_row);

            box_blur.run(
                &self.device,
                &mut encoder,
                &second.view,
                &first,
                along_column,
            );
        }

        self.keep_encoder(encoder);

        let mut blurred = self.vello().register_texture(first.texture);

        // the copy came from the canvas, which keeps its colors premultiplied
        blurred.alpha_type = ImageAlphaType::AlphaPremultiplied;

        // the copy lines up with real pixels, so no smoothing is needed
        let brush = ImageBrush::new(blurred.clone()).with_quality(ImageQuality::Low);

        // the scene starts where the copy does
        let start = Affine::translate((-left, -top));

        let mut scene = Scene::new();

        scene.push_clip_layer(Fill::NonZero, start, &shape);

        scene.draw_image(&brush, Affine::IDENTITY);

        scene.pop_layer();

        let region = Region {
            x: canvas.region.x + x,
            y: canvas.region.y + y,
            ..whole
        };

        let (cut_out, view) = self.render(&scene, region);

        self.vello().unregister_texture(blurred);

        let look = Look {
            plain: true,
            ..Look::default()
        };

        self.lay(&view, region, canvas, look);

        self.give_back(cut_out);
    }
}
