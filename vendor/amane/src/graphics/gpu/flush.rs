use vello::peniko;
use vello::wgpu::{BlendState, Texture, TextureFormat, TextureView};
use vello::{AaConfig, RenderParams, Scene};

use super::bounds::Region;
use super::canvas::Canvas;
use super::pass::{Pass, Settings};
use super::quads::Clip;
use super::{Painter, shared, texture};

// how a finished texture is laid onto a canvas
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub opacity: f32,

    // vello hands out plain colors, a canvas holds premultiplied ones already
    pub plain: bool,

    // it only shows inside this rounded rectangle, in window pixels
    pub clip: Option<Clip>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            plain: false,
            clip: None,
        }
    }
}

impl Painter {
    pub(super) fn vello(&mut self) -> &mut vello::Renderer {
        self.vello
            .get_or_insert_with(|| shared::start_vello(&self.device))
    }

    /*
     * the scene alone, on a texture of its own that the caller gives back; its first
     * pixel is the region's first, and it holds plain colors
     */
    pub(super) fn render(&mut self, scene: &Scene, region: Region) -> (Texture, TextureView) {
        self.keep_atlas(scene);

        let scratch = self.take_scratch(region);

        let view = texture::view(&scratch);

        self.submit();

        let params = RenderParams {
            base_color: peniko::Color::TRANSPARENT,
            width: region.width,
            height: region.height,
            antialiasing_method: AaConfig::Area,
        };

        // so vello does not set memory aside for the biggest scene there could be
        vello_encoding::expect(&scene.bump_estimate(None));

        self.vello
            .get_or_insert_with(|| shared::start_vello(&self.device))
            .render_to_texture(&self.device, &self.queue, scene, &view, &params)
            .expect("failed to draw scene");

        (scratch, view)
    }

    // puts what a texture holds of the region in its place on the canvas, over what is there
    pub(super) fn lay(&mut self, source: &TextureView, from: Region, canvas: &Canvas, look: Look) {
        let Some(settings) = place(from, canvas.region, look) else {
            return;
        };

        let mut encoder = self.take_encoder();

        let format = canvas.format();

        self.composite
            .entry(format)
            .or_insert_with(|| composite(&self.device, format))
            .run(&self.device, &mut encoder, source, canvas, settings);

        self.keep_encoder(encoder);
    }

    // a canvas that is finished goes onto another one, and its texture back to the spare ones
    pub(super) fn lay_canvas(&mut self, own: Canvas, canvas: &Canvas, look: Look) {
        self.settle(&own);

        self.lay(&own.view, own.region, canvas, look);

        self.give_back(own.texture);
    }
}

// the canvas and the surface hold premultiplied colors
fn composite(device: &vello::wgpu::Device, format: TextureFormat) -> Pass {
    let over = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);

    Pass::new(device, "composite", format, over)
}

// what composite in passes.wgsl needs to know, none when the two don't meet
pub(super) fn place(from: Region, onto: Region, look: Look) -> Option<Settings> {
    let mut part = from.common(onto)?;

    if let Some(clip) = look.clip {
        part = super::bounds::Bounds::area(clip.area).region(part)?;
    }

    let plain = if look.plain { 1.0 } else { 0.0 };

    // window pixels turn into the canvas' own
    let clip = look.clip.map(|mut clip| {
        clip.area.x -= onto.x as f32;
        clip.area.y -= onto.y as f32;

        clip
    });

    Some(Settings {
        numbers: [
            look.opacity,
            plain,
            onto.x as f32 - from.x as f32,
            onto.y as f32 - from.y as f32,
        ],
        clip,
        part: Some(Region {
            x: part.x - onto.x,
            y: part.y - onto.y,
            ..part
        }),
    })
}
