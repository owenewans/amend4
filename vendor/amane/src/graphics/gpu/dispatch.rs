use vello::Scene;

use crate::graphics::Transform;
use crate::graphics::renderer::Command;

use super::{Painter, gradient, shadow, shape};

impl Painter {
    /*
     * hands each command to the file that knows how vello draws it; the shift comes
     * last, it moves the part of the window the scene shows to where the scene starts
     */
    pub(super) fn add(&mut self, scene: &mut Scene, command: &Command, shift: Transform) {
        match command {
            Command::Rectangle {
                area,
                radius,
                transform,
                color,
            } => shape::rectangle(scene, *area, *radius, transform.post_concat(shift), *color),

            Command::Border {
                area,
                radius,
                thickness,
                transform,
                color,
            } => shape::border(
                scene,
                *area,
                *radius,
                *thickness,
                transform.post_concat(shift),
                *color,
            ),

            Command::Glyph {
                font,
                id,
                size,
                color,
                x,
                y,
            } => {
                let (x, y) = shift.map(*x, *y);

                self.draw_glyph(scene, font.0, *id, *size, *color, x, y);
            }

            Command::Fill {
                path,
                transform,
                color,
            } => shape::fill(scene, path, transform.post_concat(shift), *color),

            Command::Gradient {
                path,
                area,
                transform,
                gradient,
            } => gradient::fill(scene, path, *area, transform.post_concat(shift), gradient),

            Command::Stroke {
                path,
                transform,
                thickness,
                color,
                cap,
            } => shape::stroke(
                scene,
                path,
                transform.post_concat(shift),
                *thickness,
                *color,
                *cap,
            ),

            Command::Image {
                image,
                transform,
                area,
                radius,
                clip_transform,
            } => self.draw_image(
                scene,
                image,
                transform.post_concat(shift),
                *area,
                *radius,
                clip_transform.post_concat(shift),
            ),

            Command::Shadow {
                area,
                radius,
                transform,
                color,
                blur,
            } => shadow::drop_shadow(
                scene,
                *area,
                *radius,
                transform.post_concat(shift),
                *color,
                *blur,
            ),

            Command::InnerShadow {
                clip,
                hole,
                radius,
                transform,
                color,
                blur,
            } => shadow::inner_shadow(
                scene,
                clip,
                *hole,
                *radius,
                transform.post_concat(shift),
                *color,
                *blur,
            ),

            Command::Group { commands, opacity } => self.group(scene, commands, *opacity, shift),

            Command::Clip {
                area,
                radius,
                transform,
                commands,
            } => self.clip(
                scene,
                *area,
                *radius,
                transform.post_concat(shift),
                commands,
                shift,
            ),

            // blurs, cuts and shaders split the drawing, so run handles them before they get here
            Command::Blur { .. } | Command::Cut { .. } | Command::Shader { .. } => {}
        }
    }
}
