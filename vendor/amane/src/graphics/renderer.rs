mod command;
mod effect;
mod shape;
mod text;

use super::{Area, Corners, Transform};

pub use command::Command;
pub use effect::{VALUE_ROWS, reads_time};

/*
 * collects what widgets draw as commands,
 * so no part of amane outside the gpu backend knows how drawing is done
 */
pub struct Renderer {
    commands: Vec<Command>,
    transform: Transform,
    scale: f32,
}

impl Renderer {
    pub fn new(scale: f32) -> Self {
        // widgets measure in logical pixels, the buffer in real ones
        let horizontal_scale = scale;
        let vertical_scale = scale;

        let transform = Transform::from_scale(horizontal_scale, vertical_scale);

        Self {
            commands: Vec::new(),
            transform,
            scale,
        }
    }

    pub fn finish(self) -> Vec<Command> {
        self.commands
    }

    pub fn group(&self) -> Self {
        Self {
            commands: Vec::new(),
            transform: self.transform,
            scale: self.scale,
        }
    }

    pub fn blend(&mut self, group: Renderer, opacity: f32) {
        // rendering an invisible object is a waste of resource
        if opacity <= 0.0 {
            return;
        }

        let cuts = group.commands.iter().any(|command| {
            matches!(
                command,
                Command::Cut { .. } | Command::Shader { erases: true, .. }
            )
        });

        // a plain group draws the same inline, and only a separate group costs the gpu extra
        if opacity == 1.0 && !cuts {
            self.commands.extend(group.commands);

            return;
        }

        self.commands.push(Command::Group {
            commands: group.commands,
            opacity,
        });
    }

    // what the group drew only shows inside the rounded rectangle
    pub fn clip(&mut self, group: Renderer, area: Area, radius: Corners) {
        // an empty rectangle shows none of the group
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }

        self.commands.push(Command::Clip {
            area,
            radius,
            transform: self.transform,
            commands: group.commands,
        });
    }

    // everything drawn inside goes through the local transform before the renderer's own
    pub fn transformed(&mut self, local: Transform, draw: impl FnOnce(&mut Renderer)) {
        let outer = self.transform;

        self.transform = local.post_concat(outer);

        draw(self);

        self.transform = outer;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale::ScaleFactor;
    use crate::{Color, Parent, Rectangle};

    #[test]
    fn frames_combine_global_and_output_scales_in_drawing() {
        let root = Rectangle::new()
            .width(Parent)
            .height(Parent)
            .fill(Color::BLUE);
        let frame = crate::frame::build(&root, 300, 150, 1.25, ScaleFactor::new(1.5));
        let commands = frame.renderer.finish();
        let Command::Rectangle {
            area, transform, ..
        } = commands[0]
        else {
            panic!("expected a rectangle");
        };

        assert_eq!(area, Area::new(0.0, 0.0, 200.0, 100.0));
        assert_eq!(transform.map(area.width, area.height), (375.0, 187.5));
    }

    #[test]
    fn a_sharp_picture_takes_whole_pixels() {
        let renderer = Renderer::new(1.05);

        let (area, width, height) = renderer.whole(Area::new(10.0, 10.0, 22.0, 22.0)).unwrap();

        assert_eq!((width, height), (23, 23));

        for (is, wanted) in [
            (area.x * 1.05, 11.0),
            (area.y * 1.05, 11.0),
            (area.width * 1.05, 23.0),
            (area.height * 1.05, 23.0),
        ] {
            assert!((is - wanted).abs() < 0.001, "{is} is not {wanted}");
        }

        assert!(renderer.whole(Area::new(0.0, 0.0, 400.0, 400.0)).is_none());
    }

    #[test]
    fn a_small_picture_starts_on_a_whole_pixel() {
        let picture = std::sync::Arc::new(crate::graphics::image::Picture::new(
            crate::graphics::image::Bitmap::empty(),
        ));

        let drawn = |scale: f32, area: Area| {
            let mut renderer = Renderer::new(scale);

            renderer.image(
                area,
                Corners::default(),
                picture.clone(),
                area,
                (false, false),
            );

            let Some(Command::Image { area, .. }) = renderer.finish().pop() else {
                panic!("expected a picture");
            };

            area
        };

        assert_eq!(
            drawn(1.0, Area::new(6.5, 3.0, 22.0, 22.0)),
            Area::new(7.0, 3.0, 22.0, 22.0)
        );
        assert_eq!(
            drawn(2.0, Area::new(6.5, 3.25, 22.0, 22.0)),
            Area::new(6.5, 3.5, 22.0, 22.0)
        );
        assert_eq!(
            drawn(1.0, Area::new(6.5, 3.0, 22.4, 22.0)),
            Area::new(6.5, 3.0, 22.4, 22.0)
        );
        assert_eq!(
            drawn(1.0, Area::new(6.5, 3.5, 200.0, 200.0)),
            Area::new(6.5, 3.5, 200.0, 200.0)
        );
    }
}
