//! The wallpaper: a picture, a video or a scene, the way one turns into the next, and the copies
//! behind the workspaces.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use amane::{
    Animation, Color, Easing, Full, Image, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Stack, Widget,
    Workspaces, Zone,
};

use crate::config::{Scene, Settings, Transition, Wallpaper, Way};
use crate::paths;
use crate::services::held::{held, shared};
use crate::services::scenery::{self, Mirror, Rules};
use crate::services::windows::{Compositor, compositor};
use crate::theme::{Scheme, Theme, alpha, luminance, mix};
use crate::ui::motion;

/// A wallpaper that is ready to be drawn.
#[derive(Clone, PartialEq, Default)]
struct Shown {
    /// What was chosen: a picture or a video.
    file: PathBuf,
    /// The picture, or the still of the video.
    still: PathBuf,
    mirror: Option<Mirror>,
}

/// The picture on screen, the one it replaces, and how far along that is. The options are kept
/// here as well, so that the wallpaper is only drawn again when one of its own changes.
pub struct Backdrop {
    current: Shown,
    previous: Shown,
    progress: Animation,
    options: Wallpaper,
    moving: bool,
    rules: Rules,
}

impl Backdrop {
    /// The wallpaper on screen, or the one on its way there.
    pub fn path(&self) -> &PathBuf {
        &self.current.still
    }

    /// Whether the picture is what is seen, and not a scene.
    pub fn is_picture(&self) -> bool {
        self.options.draw && self.options.scene == Scene::Picture
    }

    pub fn rules(&self) -> Rules {
        self.rules
    }

    /// The video that plays now.
    pub fn movie(&self) -> Option<PathBuf> {
        let plays = self.is_picture() && self.options.play && self.moving;

        (plays && scenery::is_movie(&self.current.file)).then(|| self.current.file.clone())
    }

    /// Whether the wallpaper goes along with the workspaces.
    fn endless(&self) -> bool {
        // niri carries the usual wallpaper away with the workspace, and only what is behind them all stays
        let stays = compositor() != Compositor::Niri || (self.rules.backdrop && self.rules.clear);

        self.options.endless && stays
    }

    /// Whether the wallpaper is behind the workspaces of niri, instead of on each of them.
    fn behind(&self) -> bool {
        compositor() == Compositor::Niri && self.endless()
    }
}

fn progress(milliseconds: u64) -> Animation {
    Animation::new(0.0).duration(Duration::from_millis(milliseconds)).easing(Easing::InOut)
}

/// The workspaces of niri are below each other, and side by side anywhere else.
fn upright(options: &Wallpaper) -> bool {
    match options.way {
        Way::Auto => compositor() == Compositor::Niri,
        Way::Across => false,
        Way::Down => true,
    }
}

fn options() -> (Wallpaper, bool) {
    let settings = Settings::read();

    // the list of favourites has nothing to do with what is on screen
    (Wallpaper { favourites: Vec::new(), rotate: 0, ..settings.config.wallpaper.clone() }, settings.config.motion)
}

shared!(Backdrop);

impl Service for Backdrop {
    fn new() -> Self {
        let (options, moving) = options();

        let file = paths::expand(&options.path);

        let current = Shown { still: scenery::still(&file), file, mirror: None };

        Self { previous: current.clone(), current, progress: Animation::new(1.0), options, moving, rules: Rules::default() }
    }

    fn listen() {
        const RULES: Duration = Duration::from_secs(3);

        let mut looked: Option<Instant> = None;

        scenery::write_scenes();

        loop {
            let (options, moving) = options();

            // somebody may be writing them right now, so this goes on for as long as the shell runs
            if looked.is_none_or(|at| at.elapsed() > RULES) {
                let rules = scenery::rules();

                if Self::read().rules != rules {
                    Self::write().rules = rules;
                }

                looked = Some(Instant::now());
            }

            if (&Self::read().options, Self::read().moving) != (&options, moving) {
                let mut backdrop = Self::write();

                (backdrop.options, backdrop.moving) = (options.clone(), moving);
            }

            let file = paths::expand(&options.path);

            let known = Self::read().current.clone();

            // the reflection is another one
            let turned = known.mirror.as_ref().is_some_and(|mirror| mirror.upright != upright(&options));

            if file != known.file || options.endless != known.mirror.is_some() || turned || !known.still.is_file() {
                Self::turn(file, &options, moving);
            }

            std::thread::sleep(Duration::from_millis(60));
        }
    }
}

impl Backdrop {
    /// Gets a wallpaper ready and shows it. The slow part is done before anybody has to wait.
    fn turn(file: PathBuf, options: &Wallpaper, moving: bool) {
        let still = scenery::take_still(&file);

        // the change starts once the picture is ready, not while it is still being decoded
        if still.is_file() && !Image::loaded(&still) {
            return;
        }

        let mirror = if options.endless { scenery::mirrored(&still, upright(options)) } else { None };

        if let Some(mirror) = &mirror
            && !Image::loaded(&mirror.path)
        {
            return;
        }

        let next = Shown { file, still, mirror };

        let mut backdrop = Self::write();

        if next.still == backdrop.current.still {
            // a picture that cannot be read stays what it is, instead of being tried forever
            if next != backdrop.current {
                backdrop.current = next;
            }

            return;
        }

        backdrop.previous = std::mem::replace(&mut backdrop.current, next);

        let still = !moving || options.transition == Transition::None;

        backdrop.progress = progress(if still { 0 } else { 700 });
        backdrop.progress.to(1.0);
    }
}

/// How far the wallpaper has gone along with the workspaces of a monitor, in screens.
fn travelled(output: &str, step: u8) -> f32 {
    let workspaces = held::<Workspaces>();

    let index = workspaces
        .list()
        .iter()
        .filter(|workspace| workspace.output().is_none_or(|name| name == output))
        .find(|workspace| workspace.active())
        .map_or(1, |workspace| workspace.index());

    let target = index.saturating_sub(1) as f32 * f32::from(step.clamp(5, 100)) / 100.0;

    motion::glide(format!("endless {output}"), target, 460)
}

/// Seconds that only go on while somebody looks, so a scene goes on from where it stopped.
fn passed(output: &str, moving: bool) -> f32 {
    thread_local! {
        static PASSED: RefCell<Vec<(String, f32, Instant)>> = const { RefCell::new(Vec::new()) };
    }

    // asks for the next frame
    motion::seconds(moving);

    PASSED.with_borrow_mut(|known| {
        let now = Instant::now();

        let Some((_, seconds, last)) = known.iter_mut().find(|(name, ..)| name == output) else {
            known.push((String::from(output), 0.0, now));

            return 0.0;
        };

        if moving {
            *seconds += (now - *last).as_secs_f32().min(0.1);
        }

        *last = now;

        *seconds
    })
}

/// The tones of a scene, from the ground up.
fn tones(c: &Scheme) -> [Color; 7] {
    if luminance(c.surface) > 0.5 {
        let darker = |amount: f32| mix(c.primary_container, c.primary, amount);

        return [
            mix(c.surface, c.primary_container, 0.55),
            c.primary_container,
            darker(0.14),
            darker(0.26),
            darker(0.38),
            darker(0.55),
            c.tertiary_container,
        ];
    }

    let ground = mix(c.surface_dim, c.primary_container, 0.18);

    [
        ground,
        mix(ground, c.primary_container, 0.35),
        mix(ground, c.primary_container, 0.7),
        mix(c.primary_container, c.secondary_container, 0.45),
        c.primary_container,
        mix(c.primary_container, c.primary, 0.4),
        c.tertiary_container,
    ]
}

fn scene(c: &Scheme, options: &Wallpaper, (width, height): (f32, f32), seconds: f32, travelled: f32) -> Rectangle {
    let kind = match options.scene {
        Scene::Picture | Scene::Waves => 0.0,
        Scene::Shapes => 1.0,
        Scene::Contours => 2.0,
    };

    let (across, down) = if upright(options) { (0.0, travelled) } else { (travelled * width / height, 0.0) };

    let mut values = vec![[kind, seconds, across, down]];

    values.extend(tones(c).map(|tone| {
        let part = |value: u8| f32::from(value) / 255.0;

        [part(tone.red()), part(tone.green()), part(tone.blue()), 1.0]
    }));

    Rectangle::new().width(width).height(height).fill(tones(c)[0]).shader(scenery::scenes()).shader_values(values)
}

/// A scene as it looks in small, standing still.
pub fn sample(c: &Scheme, kind: Scene, size: (f32, f32)) -> Rectangle {
    scene(c, &Wallpaper { scene: kind, ..Default::default() }, size, 40.0, 0.0)
}

/// The picture over the whole screen. An endless one is a strip of the picture and its reflection
/// in turns, seen through the screen.
fn picture(shown: &Shown, (width, height): (f32, f32), travelled: f32) -> Rectangle {
    let whole = Rectangle::new().width(width).height(height);

    let Some(mirror) = &shown.mirror else {
        return whole.fill(Image::cover(&shown.still));
    };

    let upright = mirror.upright;

    // along the way it is as long as the picture, or as the screen when that is longer
    let (screen, long) =
        if upright { (height, (width * mirror.ratio).max(height)) } else { (width, (height / mirror.ratio).max(width)) };

    let long = long.round();
    let from = (travelled * screen).round();

    // a picture that is on no window for one frame is dropped and has to be decoded again, which
    // leaves a hole on the way, so both of them stay in a corner under the rest
    let mut pieces: Vec<Box<dyn Widget>> = [&shown.still, &mirror.path]
        .into_iter()
        .map(|path| -> Box<dyn Widget> {
            Box::new(Rectangle::new().width(1.0).height(1.0).fill(Image::cover(path)))
        })
        .collect();

    let mut index = (from / long).floor();

    while index * long < from + screen {
        let path = if index.rem_euclid(2.0) < 0.5 { &shown.still } else { &mirror.path };

        let away = index * long - from;

        let (wide, tall, x, y) = if upright { (width, long, 0.0, away) } else { (long, height, away, 0.0) };

        pieces.push(Box::new(Rectangle::new().width(wide).height(tall).translate(x, y).fill(Image::cover(path))));

        index += 1.0;
    }

    // the screen itself cuts off what stands out
    whole.child(Stack::new(pieces).width(width).height(height))
}

/// Everything there is to see, on whichever window it belongs.
fn drawn(c: &Scheme, backdrop: &Backdrop, monitor: &Monitor, moving: bool) -> Vec<Box<dyn Widget>> {
    let size = (monitor.width as f32, monitor.height as f32);
    let (width, height) = size;

    let travelled = if backdrop.endless() { travelled(&monitor.name, backdrop.options.step) } else { 0.0 };

    if backdrop.options.scene != Scene::Picture {
        let moving = moving && backdrop.options.play && super::desktop::in_sight(&monitor.name);

        let seconds = passed(&monitor.name, moving);

        return vec![Box::new(scene(c, &backdrop.options, size, seconds, travelled))];
    }

    let mut layers: Vec<Box<dyn Widget>> = vec![Box::new(Rectangle::new().width(Parent).height(Parent).fill(c.surface_dim))];

    let progress = backdrop.progress.value();

    if progress < 1.0 {
        layers.push(Box::new(picture(&backdrop.previous, size, travelled)));
    }

    let current = picture(&backdrop.current, size, travelled);

    if progress >= 1.0 {
        layers.push(Box::new(current));

        return layers;
    }

    layers.push(match backdrop.options.transition {
        Transition::Grow => {
            let size = width.hypot(height) * progress;
            let (left, top) = ((width - size) / 2.0, (height - size) / 2.0);

            Box::new(
                Rectangle::new()
                    .width(size)
                    .height(size)
                    .radius(Full)
                    .clip()
                    .translate(left, top)
                    .child(current.translate(-left, -top)),
            )
        }
        Transition::Slide => Box::new(current.translate(0.0, height * (1.0 - progress))),
        Transition::Fade | Transition::None => Box::new(current.opacity(progress)),
    });

    layers
}

fn window(namespace: &'static str, layers: Vec<Box<dyn Widget>>) -> LayerWindow {
    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Background)
        .space(Zone::Ignore)
        .namespace(namespace)
        .child(Stack::new(layers))
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    super::note(monitor);

    let backdrop = Backdrop::read();

    if !backdrop.options.draw {
        return super::away("amend4-wallpaper", Layer::Background);
    }

    let mut layers = if backdrop.behind() { Vec::new() } else { drawn(&Theme::colors(), &backdrop, monitor, backdrop.moving) };

    // the desktop itself ends where the dock begins, and beside the dock there is only this
    layers.push(Box::new(super::desktop::ground(&monitor.name)));

    window("amend4-wallpaper", layers)
}

/// A picture as blurred as this, in percent. It is stretched back from a small one, which is all
/// that can be seen of it by then.
fn softened(picture: Image, blur: u8) -> Image {
    /// The most, on a screen as wide as the large thumbnail.
    const MOST: f32 = 56.0;

    // every step is kept in memory as a picture of its own
    let blur = (f32::from(blur.min(100)) / 5.0).round() * 5.0;

    let reach = MOST * blur / 100.0;

    let parts: u32 = match reach {
        ..1.0 => return picture,
        ..5.0 => 1,
        ..14.0 => 2,
        _ => 4,
    };

    picture.thumbnail(1920 / parts, 1080 / parts).blurred((reach / parts as f32).round() as u32)
}

/// What is behind the workspaces of niri: a blurred copy of the wallpaper, or the wallpaper itself
/// when it stays in its place while they go by.
pub fn behind(monitor: &Monitor) -> LayerWindow {
    const NAME: &str = "amend4-backdrop";

    if compositor() != Compositor::Niri {
        return super::away(NAME, Layer::Background);
    }

    let backdrop = Backdrop::read();
    let options = &backdrop.options;

    if !options.draw || !backdrop.rules.backdrop || !(options.backdrop || backdrop.behind()) {
        return super::away(NAME, Layer::Background);
    }

    let c = Theme::colors();

    if backdrop.behind() {
        return window(NAME, drawn(&c, &backdrop, monitor, backdrop.moving));
    }

    let size = (monitor.width as f32, monitor.height as f32);

    let copy = if options.scene == Scene::Picture {
        Rectangle::new().width(size.0).height(size.1).fill(softened(Image::cover(&backdrop.current.still), options.blur))
    } else {
        scene(&c, options, size, 0.0, 0.0)
    };

    let veil = Rectangle::new().width(size.0).height(size.1).fill(alpha(Color::BLACK, f32::from(options.dim.min(90)) / 100.0));

    window(NAME, vec![Box::new(copy), Box::new(veil)])
}
