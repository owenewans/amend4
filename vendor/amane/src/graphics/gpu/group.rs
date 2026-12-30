use vello::Scene;
use vello::kurbo::{self, Affine};
use vello::peniko::{Fill, Mix};

use crate::graphics::Transform;
use crate::graphics::renderer::Command;

use super::Painter;

// far bigger than any window, on every side
const EVERYTHING: kurbo::Rect = kurbo::Rect::new(-1.0e5, -1.0e5, 1.0e5, 1.0e5);

impl Painter {
    // the commands are drawn into a group that is then faded as one
    pub(super) fn group(
        &mut self,
        scene: &mut Scene,
        commands: &[Command],
        opacity: f32,
        shift: Transform,
    ) {
        scene.push_layer(
            Fill::NonZero,
            Mix::Normal,
            opacity,
            Affine::IDENTITY,
            &EVERYTHING,
        );

        for command in commands {
            self.add(scene, command, shift);
        }

        scene.pop_layer();
    }
}
