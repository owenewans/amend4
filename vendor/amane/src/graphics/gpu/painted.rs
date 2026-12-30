use vello::wgpu::{Texture, TextureView};

use crate::graphics::renderer::Command;

use super::Painter;
use super::bounds::Region;
use super::quads::Clips;

// what vello drew for some shapes, kept with the shapes it drew
pub(super) struct Painted {
    shapes: Vec<(Command, Clips)>,
    region: Region,

    texture: Texture,
    view: TextureView,

    // the frame being drawn shows it too
    used: bool,
}

/*
 * vello costs about the same however little it draws, and most frames
 * draw the same shapes as the frame before, like a ring that didn't move,
 * so unchanged shapes lay last frame's result again instead
 */
impl Painter {
    // last frame's result for the same shapes, if there is one
    pub(super) fn unchanged(
        &mut self,
        shapes: &[(&Command, Clips)],
        region: Region,
    ) -> Option<TextureView> {
        let kept = self.own.painted.iter_mut().find(|painted| {
            !painted.used && painted.region == region && same(&painted.shapes, shapes)
        })?;

        kept.used = true;

        Some(kept.view.clone())
    }

    pub(super) fn keep(
        &mut self,
        shapes: &[(&Command, Clips)],
        region: Region,
        texture: Texture,
        view: TextureView,
    ) {
        let shapes = shapes
            .iter()
            .map(|(command, clips)| ((*command).clone(), *clips))
            .collect();

        self.own.painted.push(Painted {
            shapes,
            region,
            texture,
            view,
            used: true,
        });
    }

    // results this frame didn't use are of shapes that are gone or changed
    pub(super) fn forget_unpainted(&mut self) {
        let painted = std::mem::take(&mut self.own.painted);

        for mut painted in painted {
            if painted.used {
                painted.used = false;

                self.own.painted.push(painted);
            } else {
                self.give_back(painted.texture);
            }
        }
    }
}

fn same(kept: &[(Command, Clips)], shapes: &[(&Command, Clips)]) -> bool {
    kept.len() == shapes.len()
        && kept
            .iter()
            .zip(shapes)
            .all(|((kept, kept_clips), (shape, clips))| kept_clips == clips && kept == *shape)
}
