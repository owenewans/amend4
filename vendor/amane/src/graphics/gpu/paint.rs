use std::mem;

use vello::kurbo::Affine;
use vello::peniko::{Fill, Mix};

use crate::graphics::renderer::Command;
use crate::graphics::{Area, Corners, Transform};

use super::Painter;
use super::atlas::Found;
use super::bounds::Bounds;
use super::canvas::Canvas;
use super::convert::bezier;
use super::flush::Look;
use super::quads::{Clip, Clips};
use super::shade::Program;

/*
 * shapes that are apart are still drawn together when that costs at most so many empty
 * pixels, about as much work for the gpu as starting vello another time
 */
const EMPTY: f32 = 400_000.0;

/*
 * shapes that wait for vello. every run of vello costs about the same however
 * little it draws, so shapes are gathered for as long as they can lie below all
 * the quads that wait: until one comes that belongs on top of a waiting quad
 */
#[derive(Default)]
struct Shapes<'a> {
    waiting: Vec<(&'a Command, Clips)>,

    // around all of them
    bounds: Option<Bounds>,

    // the pixels each of them covers, summed up
    covered: f32,
}

impl<'a> Shapes<'a> {
    fn near(&self, bounds: Bounds) -> bool {
        let Some(all) = self.bounds else {
            return true;
        };

        all.union(bounds).pixels() <= self.covered + bounds.pixels() + EMPTY
    }

    fn push(&mut self, command: &'a Command, clips: Clips, bounds: Bounds) {
        self.waiting.push((command, clips));

        self.covered += bounds.pixels();

        self.bounds = Some(match self.bounds {
            Some(all) => all.union(bounds),
            None => bounds,
        });
    }
}

/*
 * rectangles, borders and letters go to the quads, anything else to vello;
 * the shapes that wait for vello are always below the quads that wait, and
 * both are drawn before anything that has to come after them
 */
impl Painter {
    // draws each command over what the commands before it left on the canvas
    pub(super) fn run(&mut self, commands: &[Command], canvas: &Canvas) {
        self.run_clipped(commands, canvas, Clips::default());
    }

    fn run_clipped(&mut self, commands: &[Command], canvas: &Canvas, clips: Clips) {
        let mut shapes = Shapes::default();

        self.gather(commands, canvas, clips, &mut shapes);

        self.flush(&mut shapes, canvas);
    }

    fn gather<'a>(
        &mut self,
        commands: &'a [Command],
        canvas: &Canvas,
        clips: Clips,
        shapes: &mut Shapes<'a>,
    ) {
        for command in commands {
            match route(command) {
                Route::Canvas => {
                    self.flush(shapes, canvas);

                    self.change_canvas(command, canvas);
                }

                Route::OwnCanvas => {
                    self.flush(shapes, canvas);

                    self.draw_on_own_canvas(command, canvas, clips);
                }

                Route::QuadClip(clip) => {
                    let Command::Clip { commands, .. } = command else {
                        unreachable!("only clips are routed as quad clips");
                    };

                    self.gather(commands, canvas, clips.within(clip), shapes);
                }

                Route::Quads => {
                    // a letter the atlas has no room for needs everything before it drawn
                    if !self.add_to_quads(command, clips) {
                        self.flush(shapes, canvas);

                        self.empty_atlas();

                        self.add_to_quads(command, clips);
                    }
                }

                Route::Vello => self.add_to_shapes(command, canvas, clips, shapes),
            }
        }
    }

    // runs a blur, cut or shader on what the canvas holds so far
    fn change_canvas(&mut self, command: &Command, canvas: &Canvas) {
        match command {
            Command::Blur {
                path,
                transform,
                amount,
            } => self.blur(canvas, path, *transform, *amount),

            Command::Cut {
                area,
                radius,
                transform,
                strength,
            } => {
                if let Some(shape) = device_mask(*area, *radius, *transform) {
                    let mut encoder = self.take_encoder();

                    self.quads
                        .erase(&self.device, &mut encoder, canvas, shape, *strength);

                    self.keep_encoder(encoder);
                } else if let Some(path) = area.trace(*radius) {
                    self.cut(canvas, &path, *transform, *strength);
                }
            }

            Command::Shader {
                shader,
                values,
                area,
                radius,
                transform,
                erases,
            } => {
                let program = Program {
                    shader,
                    values,
                    erases: *erases,
                };

                self.shade(canvas, program, *area, *radius, *transform);
            }

            _ => unreachable!("only blurs, cuts and shaders change the canvas"),
        }
    }

    /*
     * a faded group is drawn on its own canvas and laid down faded as one, so
     * where its parts overlap they don't show through each other; a clip holding
     * a blur, cut or shader is drawn apart too, so those only see the clip's drawing
     */
    fn draw_on_own_canvas(&mut self, command: &Command, canvas: &Canvas, clips: Clips) {
        let (commands, opacity, clipped_to) = match command {
            Command::Group { commands, opacity } => (commands, *opacity, None),

            Command::Clip {
                area,
                radius,
                transform,
                commands,
            } => (commands, 1.0, Some((*area, *radius, *transform))),

            _ => unreachable!("only groups and clips are drawn on their own canvas"),
        };

        let region = self
            .bounds(command)
            .and_then(|bounds| clips.limit(bounds))
            .and_then(|bounds| bounds.region(canvas.region));

        // nothing of it is in sight
        let Some(region) = region else {
            return;
        };

        let own = self.take_canvas(region);

        self.run_clipped(commands, &own, clips);

        let mut look = Look {
            opacity,
            ..Look::default()
        };

        if let Some((area, radius, transform)) = clipped_to {
            look.clip = device_mask(area, radius, transform);

            // a turned clip is cut out by vello
            if look.clip.is_none()
                && let Some(path) = area.trace(radius)
            {
                self.trim(&own, &path, transform);
            }
        }

        self.lay_canvas(own, canvas, look);
    }

    /*
     * route only sends commands here that move and scale without turning;
     * false when the atlas is too full for a letter, which is then left out
     */
    fn add_to_quads(&mut self, command: &Command, clips: Clips) -> bool {
        match command {
            Command::Rectangle {
                area,
                radius,
                transform,
                color,
            } => {
                let scale = transform.even_scale().unwrap_or(1.0);

                let area = device_area(*area, *transform);

                self.quads
                    .rectangle(area, radius.map(|corner| corner * scale), *color, clips);
            }

            Command::Border {
                area,
                radius,
                thickness,
                transform,
                color,
            } => {
                let scale = transform.even_scale().unwrap_or(1.0);

                let area = device_area(*area, *transform);

                self.quads.border(
                    area,
                    radius.map(|corner| corner * scale),
                    thickness * scale,
                    *color,
                    clips,
                );
            }

            Command::Glyph {
                font,
                id,
                size,
                color,
                x,
                y,
            } => match self.quads.find(&self.queue, font.0, *id, *size) {
                Found::Ready(letter) => self.quads.letter(letter, *color, *x, *y, clips),
                Found::Blank => {}
                Found::Full(_) => return false,
            },

            Command::Image {
                image,
                transform,
                area,
                radius,
                clip_transform,
            } => {
                self.note_shown(image);

                if !self.quads.holds(image) {
                    let texture = self.texture(image);

                    self.quads.hold(&self.device, image, &texture);
                }

                // the image's own pixels, stretched by its transform onto the canvas
                let size = Area::new(0.0, 0.0, image.width() as f32, image.height() as f32);

                let placement = device_area(size, *transform);

                let shape = device_clip(*area, *radius, *clip_transform);

                let clips = match shape {
                    Some(shape) => clips.within(shape),
                    None => clips,
                };

                self.quads.picture(image, placement, clips);
            }

            _ => unreachable!("only rectangles, borders, letters and images go to the quads"),
        }

        true
    }

    // the letters drawn so far are sent off, so new ones can take their place
    fn empty_atlas(&mut self) {
        self.submit();

        self.quads.empty_atlas();
    }

    fn add_to_shapes<'a>(
        &mut self,
        command: &'a Command,
        canvas: &Canvas,
        clips: Clips,
        shapes: &mut Shapes<'a>,
    ) {
        let bounds = self
            .bounds(command)
            .and_then(|bounds| clips.limit(bounds))
            .and_then(|bounds| bounds.grow(1.0).common(canvas.region.bounds()));

        // nothing of it is in sight
        let Some(bounds) = bounds else {
            return;
        };

        if self.quads.meet(bounds) || !shapes.near(bounds) {
            self.flush(shapes, canvas);
        }

        shapes.push(command, clips, bounds);
    }

    // everything that waits, the shapes first, since the quads lie on top of them
    fn flush(&mut self, shapes: &mut Shapes, canvas: &Canvas) {
        self.paint(shapes, canvas);

        if self.quads.is_empty() {
            return;
        }

        let mut encoder = self.take_encoder();

        self.quads.draw(&self.device, &mut encoder, canvas);

        self.keep_encoder(encoder);
    }

    // vello always clears what it draws into, so it draws apart and the result is laid on top
    fn paint(&mut self, shapes: &mut Shapes, canvas: &Canvas) {
        let Shapes {
            waiting, bounds, ..
        } = mem::take(shapes);

        let Some(region) = bounds.and_then(|bounds| bounds.region(canvas.region)) else {
            return;
        };

        let look = Look {
            plain: true,
            ..Look::default()
        };

        if let Some(kept) = self.unchanged(&waiting, region) {
            self.lay(&kept, region, canvas, look);

            return;
        }

        let mut scene = mem::take(&mut self.scene);

        scene.reset();

        for (command, clips) in &waiting {
            self.add_clipped(&mut scene, command, *clips, region.shift());
        }

        if !scene.encoding().is_empty() {
            let (texture, view) = self.render(&scene, region);

            self.lay(&view, region, canvas, look);

            self.keep(&waiting, region, texture, view);
        }

        self.scene = scene;
    }

    // vello gets the clips of the quads around the command as layers
    fn add_clipped(
        &mut self,
        scene: &mut vello::Scene,
        command: &Command,
        clips: Clips,
        shift: Transform,
    ) {
        let mut paths = Vec::new();

        for clip in [clips.outer, clips.inner].into_iter().flatten() {
            let area = device_area(clip.area, shift);

            // an empty clip shows nothing of what is inside it
            let Some(path) = area.trace(clip.radius) else {
                return;
            };

            paths.push(path);
        }

        for path in &paths {
            scene.push_layer(
                Fill::NonZero,
                Mix::Normal,
                1.0,
                Affine::IDENTITY,
                &bezier(path),
            );
        }

        self.add(scene, command, shift);

        for _ in &paths {
            scene.pop_layer();
        }
    }

    // where on the window the command can leave a mark, none when it leaves none
    fn bounds(&mut self, command: &Command) -> Option<Bounds> {
        match command {
            Command::Rectangle {
                area, transform, ..
            }
            | Command::Border {
                area, transform, ..
            }
            | Command::Shader {
                area, transform, ..
            } => Some(Bounds::mapped(*area, *transform)),

            Command::Glyph {
                font,
                id,
                size,
                x,
                y,
                ..
            } => match self.quads.find(&self.queue, font.0, *id, *size) {
                Found::Ready(letter) | Found::Full(letter) => {
                    Some(Bounds::area(letter.area(*x, *y)))
                }
                Found::Blank => None,
            },

            Command::Fill {
                path, transform, ..
            }
            | Command::Gradient {
                path, transform, ..
            }
            | Command::Blur {
                path, transform, ..
            }
            | Command::InnerShadow {
                clip: path,
                transform,
                ..
            } => Bounds::path(path, *transform, 0.0),

            // a sharp corner of the line reaches at most twice its thickness past the path
            Command::Stroke {
                path,
                transform,
                thickness,
                ..
            } => Bounds::path(path, *transform, thickness * 2.0),

            Command::Image {
                area,
                clip_transform,
                ..
            } => Some(Bounds::mapped(*area, *clip_transform)),

            // vello lets a shadow end two and a half deviations out, which is a quarter past the blur
            Command::Shadow {
                area,
                transform,
                blur,
                ..
            } => {
                let reach = blur * 1.25;

                let area = Area::new(
                    area.x - reach,
                    area.y - reach,
                    area.width + reach * 2.0,
                    area.height + reach * 2.0,
                );

                Some(Bounds::mapped(area, *transform))
            }

            // it only takes away from what the commands around it drew
            Command::Cut { .. } => None,

            Command::Group { commands, .. } => self.bounds_of(commands),

            Command::Clip {
                area,
                transform,
                commands,
                ..
            } => {
                let inside = self.bounds_of(commands)?;

                Bounds::mapped(*area, *transform).common(inside)
            }
        }
    }

    fn bounds_of(&mut self, commands: &[Command]) -> Option<Bounds> {
        let mut all: Option<Bounds> = None;

        for command in commands {
            let Some(bounds) = self.bounds(command) else {
                continue;
            };

            all = Some(match all {
                Some(all) => all.union(bounds),
                None => bounds,
            });
        }

        all
    }
}

// where a command is drawn, decided before anything is drawn
enum Route {
    // blurs, cuts and shaders work on what the canvas already holds
    Canvas,

    // a faded group, or a clip holding a blur, cut or shader
    OwnCanvas,

    // a clip the quads apply themselves, its commands routed like any others
    QuadClip(Clip),

    // rectangles, borders, letters and images that move and scale without turning
    Quads,

    // paths, gradients, shadows, and anything turned or stretched
    Vello,
}

fn route(command: &Command) -> Route {
    match command {
        Command::Blur { .. } | Command::Cut { .. } | Command::Shader { .. } => Route::Canvas,

        Command::Group { .. } => Route::OwnCanvas,

        Command::Clip { commands, .. } if needs_own_canvas(commands) => Route::OwnCanvas,

        Command::Clip {
            area,
            radius,
            transform,
            ..
        } => match device_clip(*area, *radius, *transform) {
            Some(clip) => Route::QuadClip(clip),

            // a rotated clip is left to vello, with everything inside it
            None => Route::Vello,
        },

        Command::Rectangle { transform, .. } | Command::Border { transform, .. } => {
            if transform.even_scale().is_some() {
                Route::Quads
            } else {
                Route::Vello
            }
        }

        Command::Glyph { .. } => Route::Quads,

        Command::Image {
            transform,
            clip_transform,
            ..
        } => {
            if straight(*transform) && clip_transform.even_scale().is_some() {
                Route::Quads
            } else {
                Route::Vello
            }
        }

        Command::Fill { .. }
        | Command::Gradient { .. }
        | Command::Stroke { .. }
        | Command::Shadow { .. }
        | Command::InnerShadow { .. } => Route::Vello,
    }
}

// blurs, cuts and shaders work on the canvas itself, so a clip holding one draws on a canvas of its own
fn needs_own_canvas(commands: &[Command]) -> bool {
    commands.iter().any(|command| match command {
        Command::Blur { .. } | Command::Cut { .. } | Command::Shader { .. } => true,
        Command::Group { commands, .. } | Command::Clip { commands, .. } => {
            needs_own_canvas(commands)
        }
        _ => false,
    })
}

// moves and scales without turning or flipping, each side may scale differently
fn straight(transform: Transform) -> bool {
    let turned = transform.kx != 0.0 || transform.ky != 0.0;
    let empty = transform.sx == 0.0 || transform.sy == 0.0;

    !turned && !empty
}

fn device_area(area: Area, transform: Transform) -> Area {
    Area::new(
        area.x * transform.sx + transform.tx,
        area.y * transform.sy + transform.ty,
        area.width * transform.sx,
        area.height * transform.sy,
    )
}

fn device_clip(area: Area, radius: Corners, transform: Transform) -> Option<Clip> {
    let scale = transform.even_scale()?;

    Some(Clip {
        area: device_area(area, transform),
        radius: radius.map(|corner| corner * scale),
    })
}

pub(super) fn device_mask(area: Area, radius: Corners, transform: Transform) -> Option<Clip> {
    let shape = device_clip(area, radius, transform)?;

    // subpixel masks need area coverage; distance-based edges would erase too much
    if shape.area.width <= 1.0 || shape.area.height <= 1.0 {
        return None;
    }

    Some(shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_masks_in_device_pixels_and_keeps_subpixel_masks_in_vello() {
        let area = Area::new(10.0, 20.0, 80.0, 80.0);
        let radius = Corners::from(40.0);
        let mask = device_mask(area, radius, Transform::from_scale(1.25, 1.25)).unwrap();

        assert_eq!(mask.area, Area::new(12.5, 25.0, 100.0, 100.0));
        assert_eq!(mask.radius, Corners::from(50.0));
        assert!(device_mask(area, radius, Transform::from_scale(0.01, 0.01)).is_none());
        assert!(
            device_mask(
                Area::new(4.25, 4.25, 0.5, 0.5),
                Corners::from(0.25),
                Transform::IDENTITY,
            )
            .is_none()
        );
        assert!(device_mask(area, radius, Transform::from_rotate(45.0)).is_none());
        assert!(device_mask(area, radius, Transform::from_scale(1.0, 2.0)).is_none());
    }
}
