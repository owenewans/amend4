use std::cell::Cell;

use vello::wgpu::{
    Color, CommandEncoder, LoadOp, Operations, RenderPass, RenderPassColorAttachment,
    RenderPassDescriptor, StoreOp, Texture, TextureFormat, TextureView,
};

use super::bounds::Region;
use super::texture;

// what commands are drawn onto: the window's own frame, or a part of the window kept apart
pub struct Canvas {
    pub texture: Texture,
    pub view: TextureView,

    // the part of the window it shows; the texture can be bigger, and only its start is used then
    pub region: Region,

    // nothing was drawn yet, so what the texture held before still has to go
    untouched: Cell<bool>,
}

impl Canvas {
    pub fn new(texture: Texture, region: Region) -> Self {
        Self {
            view: texture::view(&texture),
            texture,
            region,
            untouched: Cell::new(true),
        }
    }

    pub fn format(&self) -> TextureFormat {
        self.texture.format()
    }

    // the first thing drawn clears the canvas on the way, the rest lands on top
    pub fn begin<'pass>(&self, encoder: &'pass mut CommandEncoder) -> RenderPass<'pass> {
        let load = if self.untouched.replace(false) {
            LoadOp::Clear(Color::TRANSPARENT)
        } else {
            LoadOp::Load
        };

        let attachment = RenderPassColorAttachment {
            view: &self.view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load,
                store: StoreOp::Store,
            },
        };

        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(attachment)],
            ..Default::default()
        });

        let Region { width, height, .. } = self.region;

        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);

        pass
    }

    // before the texture is read: a canvas nothing was drawn on still has to be cleared
    pub fn settle(&self, encoder: &mut CommandEncoder) {
        if self.untouched.get() {
            drop(self.begin(encoder));
        }
    }
}
