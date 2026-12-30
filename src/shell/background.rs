//! The wallpaper: a picture, a video or a scene, the way one turns into the next, and the copies
//! behind the workspaces.

use std::any::TypeId;
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use amane::{
    Animation, Color, Easing, Full, Image, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Stack, Watch, Widget,
    Zone,
};

use crate::config::{Behind, Scene, Settings, Transition, Wallpaper, Way};
use crate::paths;
use crate::services::held::shared;
use crate::services::niri::{self, Rules};
use crate::services::overview::Overview;
use crate::services::scenery::{self, Along, Fitted};
use crate::services::screens::{self, Screens};
use crate::services::windows::{Compositor, compositor};
use crate::services::workspaces;
use crate::shell::Monitors;
use crate::theme::{Scheme, Theme, alpha, luminance, mix};
use crate::ui::motion;

/// A wallpaper that is ready to be drawn.
#[derive(Clone, PartialEq, Default)]
struct Shown {
    /// What was chosen: a picture or a video.
    file: PathBuf,
    /// The picture, or the still of the video.
    still: PathBuf,
    along: Option<Along>,
    /// The monitors there are copies for, and those copies. There are none of what cannot be read,
    /// and none before they are made. Until then it is the picture itself that is shown.
    screens: Screens,
    copies: Vec<Fitted>,
}

impl Shown {
    fn new(file: PathBuf, still: PathBuf, along: Option<Along>, screens: Screens, copy: impl Fn((u32, u32)) -> Option<Fitted>) -> Self {
        let copies = screens.iter().map(|(_, size)| copy(*size)).collect::<Option<_>>().unwrap_or_default();

        Self { file, still, along, screens, copies }
    }

    /// The copy for a monitor, and how many pixels that one is wide.
    fn on(&self, monitor: &str) -> Option<(&Fitted, f32)> {
        let (copy, (_, (width, _))) = self.copies.iter().zip(&self.screens).find(|(_, (name, _))| name == monitor)?;

        Some((copy, *width as f32))
    }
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

    /// The picture as it is made for a monitor.
    pub fn picture_on(&self, monitor: &str) -> &PathBuf {
        self.current.on(monitor).map_or(&self.current.still, |(copy, _)| &copy.path)
    }

    /// Whether the picture is what is seen, and not a scene.
    pub fn is_picture(&self) -> bool {
        seen(&self.options)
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
        self.options.endless && (compositor() != Compositor::Niri || self.behind())
    }

    /// Whether the wallpaper is behind the workspaces of niri, instead of on each of them.
    fn behind(&self) -> bool {
        let there = self.options.backdrop && self.options.behind != Behind::Blurred;

        compositor() == Compositor::Niri && self.rules.backdrop && self.rules.clear && (self.options.endless || there)
    }
}

/// How far a wallpaper has come.
#[derive(Clone, Copy, PartialEq)]
enum Turn {
    /// Its pictures are still being decoded.
    Loading,
    /// There is no file, or none that can be read. It may still come.
    Missing,
    Done,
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

fn along(options: &Wallpaper) -> Option<Along> {
    options.endless.then(|| if upright(options) { Along::Down } else { Along::Across })
}

/// Whether the picture is what is seen, and not a scene.
fn seen(options: &Wallpaper) -> bool {
    options.draw && options.scene == Scene::Picture
}

/// The monitors that need copies of the picture.
fn wanted(options: &Wallpaper, screens: &Screens) -> Screens {
    if seen(options) { screens.clone() } else { Screens::new() }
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

        let (still, along) = (scenery::still(&file), along(&options));

        // most of the time they are there from the last time
        let copy = |size| scenery::fitted(&still, size, along);

        let mut current = Shown::new(file, still.clone(), along, wanted(&options, &screens::all()), copy);

        // otherwise no monitor has one yet, and that is what gets them made
        if current.copies.is_empty() {
            current.screens.clear();
        }

        Self { previous: current.clone(), current, progress: Animation::new(1.0), options, moving, rules: Rules::default() }
    }

    fn listen() {
        const LOOKS: Duration = Duration::from_secs(3);

        /// How often the monitors are counted again. A new one is known at once, but one that
        /// changes its resolution and its scale together stays as large as it was for widgets.
        const COUNTS: Duration = Duration::from_secs(30);

        let news = Watch::new([TypeId::of::<Settings>(), TypeId::of::<Monitors>()]);

        let mut looked: Option<Instant> = None;
        let mut counted: Option<Instant> = None;
        let mut tried = Instant::now();
        let mut turned = Turn::Loading;
        let mut monitors = Vec::new();
        let mut screens = Self::read().current.screens.clone();

        scenery::write_scenes();

        loop {
            let (options, moving) = options();

            let known = crate::shell::monitors();

            // somebody may be writing them right now, so this goes on for as long as the shell runs
            if counted.is_none_or(|at| at.elapsed() >= COUNTS) || monitors != known {
                monitors = known;

                let found = screens::all();

                // with none of them on there is nobody to see it
                if !found.is_empty() {
                    screens = found;
                }

                counted = Some(Instant::now());
            }

            let changed = (&Self::read().options, Self::read().moving) != (&options, moving);

            if changed || looked.is_none_or(|at| at.elapsed() >= LOOKS) {
                if niri::outdated(&options) {
                    Self::renew(&options);
                }

                let rules = niri::rules();

                if Self::read().rules != rules {
                    Self::write().rules = rules;
                }

                looked = Some(Instant::now());
            }

            if changed {
                let mut backdrop = Self::write();

                (backdrop.options, backdrop.moving) = (options.clone(), moving);
            }

            let file = paths::expand(&options.path);

            let known = Self::read().current.clone();

            let wanted = wanted(&options, &screens);

            let same = (&file, along(&options), &wanted) == (&known.file, known.along, &known.screens);

            let gone = turned == Turn::Missing || !known.still.is_file();

            if !same || turned == Turn::Loading || (gone && tried.elapsed() >= LOOKS) {
                turned = Self::turn(file, &options, moving, wanted);
                tried = Instant::now();
            }

            // nobody says when a picture is decoded
            news.wait(Some(if turned == Turn::Loading { Duration::from_millis(60) } else { LOOKS }));
        }
    }
}

impl Backdrop {
    /// niri looks at its files twice a second.
    const TAKES: Duration = Duration::from_millis(600);

    /// Tells niri what the wallpaper needs since its settings have changed. There is always one on
    /// the workspaces for as long as nobody can see through them.
    fn renew(options: &Wallpaper) {
        let known = Self::read().rules;

        if known.clear {
            Self::write().rules.clear = false;

            std::thread::sleep(Duration::from_millis(100));
        }

        niri::renew(options);

        if niri::rules().clear {
            std::thread::sleep(Self::TAKES);
        }
    }

    /// Adds what the wallpaper needs to the configuration of niri.
    pub fn set_up() -> Result<(), String> {
        niri::set_up(&options().0)?;

        std::thread::sleep(Self::TAKES);

        Self::write().rules = niri::rules();

        Ok(())
    }

    /// Gets a wallpaper ready and shows it. The slow part is done before anybody has to wait.
    fn turn(file: PathBuf, options: &Wallpaper, moving: bool, screens: Screens) -> Turn {
        thread_local! {
            /// The last one that could not be read, which is not tried again and again.
            static HOPELESS: RefCell<PathBuf> = RefCell::default();
        }

        let still = scenery::take_still(&file);
        let along = along(options);

        // asked before it is read, so that one that comes in between is not missed
        let done = if still.is_file() { Turn::Done } else { Turn::Missing };

        let next = Shown::new(file, still.clone(), along, screens, |size| {
            if let Some(copy) = scenery::fitted(&still, size, along) {
                return Some(copy);
            }

            if HOPELESS.with_borrow(|hopeless| *hopeless == still) {
                return None;
            }

            let copy = scenery::fit(&still, size, along);

            HOPELESS.set(if copy.is_none() && still.is_file() { still.clone() } else { PathBuf::new() });

            copy
        });

        // the change starts once the pictures are ready, not while they are still being decoded
        let loaded = |path: &PathBuf| !path.is_file() || Image::loaded(path);

        let shown: Vec<&PathBuf> = match next.copies.as_slice() {
            [] => Vec::from([&next.still]),
            copies => copies.iter().map(|copy| &copy.path).collect(),
        };

        // all of them are asked, so that all of them are on their way
        if seen(options) && shown.into_iter().filter(|path| !loaded(path)).count() > 0 {
            return Turn::Loading;
        }

        // writing alone draws every wallpaper again
        if next == Self::read().current {
            return done;
        }

        let mut backdrop = Self::write();

        if next.still == backdrop.current.still {
            backdrop.current = next;
        } else {
            backdrop.previous = std::mem::replace(&mut backdrop.current, next);

            let still = !moving || options.transition == Transition::None;

            backdrop.progress = progress(if still { 0 } else { 700 });
            backdrop.progress.to(1.0);
        }

        let used = [&backdrop.previous, &backdrop.current].map(|shown| shown.copies.clone()).concat();

        drop(backdrop);

        scenery::keep(&used);

        done
    }
}

/// How far the wallpaper has gone along with the workspaces of a monitor, in screens.
fn travelled(output: &str, step: u8) -> f32 {
    let index = workspaces::list()
        .into_iter()
        .find(|workspace| workspace.active && workspace.is_on(output))
        .map_or(1, |workspace| workspace.index);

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

fn scene(c: &Scheme, options: &Wallpaper, (width, height): (f32, f32), seconds: f32, travelled: f32, zoom: f32) -> Rectangle {
    let kind = match options.scene {
        Scene::Picture | Scene::Waves => 0.0,
        Scene::Shapes => 1.0,
        Scene::Contours => 2.0,
    };

    let (across, down) = if upright(options) { (0.0, travelled) } else { (travelled * width / height, 0.0) };

    let mut values = vec![[kind, seconds, across, down]];

    // how large it is, and where the corner of a screen is that has become smaller
    let place = [zoom, (1.0 - zoom) / 2.0 * width / height, (1.0 - zoom) / 2.0];

    values.extend(tones(c).into_iter().zip(place.into_iter().chain(std::iter::repeat(0.0))).map(|(tone, more)| {
        let part = |value: u8| f32::from(value) / 255.0;

        [part(tone.red()), part(tone.green()), part(tone.blue()), more]
    }));

    Rectangle::new().width(width).height(height).fill(tones(c)[0]).shader(scenery::scenes()).shader_values(values)
}

/// A scene that stands still, so many seconds after it began.
pub fn sample(c: &Scheme, kind: Scene, size: (f32, f32), seconds: f32) -> Rectangle {
    scene(c, &Wallpaper { scene: kind, ..Default::default() }, size, 40.0 + seconds, 0.0, 1.0)
}

/// How the picture is looked at.
struct Camera {
    /// How far an endless one has gone, in screens.
    travelled: f32,
    /// How large it is. The rest of the screen shows what goes on around it.
    zoom: f32,
    /// Nothing else moves it.
    rests: bool,
}

/// The picture over the whole screen. Where it ends it goes on with its own reflection, and that
/// with the picture again. The size of a monitor is rounded, and a picture that is a part of a
/// pixel off is a blur, so it only counts while the picture has to be moved.
fn picture(shown: &Shown, monitor: &str, (width, height): (f32, f32), camera: Camera) -> Rectangle {
    let whole = if camera.rests {
        Rectangle::new().width(Parent).height(Parent)
    } else {
        Rectangle::new().width(width).height(height)
    };

    let copy = shown.on(monitor);

    let path = copy.map_or(&shown.still, |(copy, _)| &copy.path);

    if camera.zoom >= 1.0 && (shown.along.is_none() || copy.is_none()) {
        return whole.fill(Image::cover(path));
    }

    let dense = copy.map_or(1.0, |(_, pixels)| pixels / width);

    // whole pixels, between them it would be a blur
    let round = |length: f32| (length * dense).round() / dense;

    let (wide, tall) = match (copy, shown.along) {
        (Some((copy, _)), Some(Along::Down)) => (width, width * copy.ratio),
        (Some((copy, _)), Some(Along::Across)) => (height / copy.ratio, height),
        _ => (width, height),
    };

    let (across, down) = match shown.along {
        Some(Along::Down) => (0.0, round(camera.travelled * height)),
        Some(Along::Across) => (round(camera.travelled * width), 0.0),
        None => (0.0, 0.0),
    };

    let across = pieces(width, wide, across, camera.zoom, dense);
    let down = pieces(height, tall, down, camera.zoom, dense);

    let mut tiles: Vec<Box<dyn Widget>> = Vec::new();

    for &(x, wide, beside) in &across {
        for &(y, tall, below) in &down {
            let tile = Rectangle::new().width(wide).height(tall).translate(x, y);

            // a copy has the right shape already
            let image = if copy.is_some() { Image::stretch(path) } else { Image::cover(path) };

            tiles.push(Box::new(tile.fill(image.flipped(beside, below))));
        }
    }

    // the screen itself cuts off what stands out
    whole.child(Stack::new(tiles).width(width).height(height))
}

/// The pieces of an endless strip that a screen shows: where each begins, how long it is, and
/// whether it is a reflection. niri puts a workspace of the overview in the middle, on whole pixels,
/// and all edges are on those as well: two of them that share a pixel would let through what is behind.
fn pieces(screen: f32, long: f32, from: f32, zoom: f32, dense: f32) -> Vec<(f32, f32, bool)> {
    let round = |length: f32| (length * dense).round() / dense;

    let start = if zoom < 1.0 { round((screen - (screen * zoom * dense).ceil() / dense) / 2.0) } else { 0.0 };

    let at = |index: i32| round(start + (index as f32 * long - from) * zoom);

    let first = ((from - start / zoom) / long).floor() as i32;

    (first..).take_while(|index| at(*index) < screen).map(|index| (at(index), at(index + 1) - at(index), index.rem_euclid(2) == 1)).collect()
}

/// Everything there is to see, on whichever window it belongs.
fn drawn(c: &Scheme, backdrop: &Backdrop, monitor: &Monitor, zoom: f32) -> Vec<Box<dyn Widget>> {
    let size = (monitor.width as f32, monitor.height as f32);
    let (width, height) = size;

    let travelled = if backdrop.endless() { travelled(&monitor.name, backdrop.options.step) } else { 0.0 };

    if backdrop.options.scene != Scene::Picture {
        let moving = backdrop.moving && backdrop.options.play && super::desktop::in_sight(&monitor.name);

        let seconds = passed(&monitor.name, moving);

        return vec![Box::new(scene(c, &backdrop.options, size, seconds, travelled, zoom))];
    }

    let mut layers: Vec<Box<dyn Widget>> = vec![Box::new(Rectangle::new().width(Parent).height(Parent).fill(c.surface_dim))];

    let progress = backdrop.progress.value();

    if progress < 1.0 {
        layers.push(Box::new(picture(&backdrop.previous, &monitor.name, size, Camera { travelled, zoom, rests: true })));
    }

    let current = picture(&backdrop.current, &monitor.name, size, Camera { travelled, zoom, rests: progress >= 1.0 });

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

    let mut layers = if backdrop.behind() { Vec::new() } else { drawn(&Theme::colors(), &backdrop, monitor, 1.0) };

    // the desktop itself ends where the dock begins, and beside the dock there is only this
    layers.push(Box::new(super::desktop::ground(&monitor.name)));

    window("amend4-wallpaper", layers)
}

/// A picture as blurred as this, in percent. It is stretched back from a small one, which is all
/// that can be seen of it by then.
pub fn softened(picture: Image, blur: u8) -> Image {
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

/// What is behind the workspaces of niri: the wallpaper itself, when they are see-through, or what
/// goes on around them in the overview.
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

    // a wallpaper that stays as it is can only be seen through the workspaces. without that, one
    // that gets smaller with them is as close as it gets
    let zooms = match options.behind {
        Behind::Zooms => options.backdrop,
        Behind::Still => !backdrop.behind(),
        Behind::Blurred => false,
    };

    if zooms || backdrop.behind() {
        let zoom = if zooms { Overview::read().zoom(&backdrop.rules) } else { 1.0 };

        return window(NAME, drawn(&c, &backdrop, monitor, zoom));
    }

    let size = (monitor.width as f32, monitor.height as f32);

    let copy = if options.scene == Scene::Picture {
        let picture = Image::cover(backdrop.picture_on(&monitor.name));

        Rectangle::new().width(size.0).height(size.1).fill(softened(picture, options.blur))
    } else {
        scene(&c, options, size, 0.0, 0.0, 1.0)
    };

    let veil = Rectangle::new().width(size.0).height(size.1).fill(alpha(Color::BLACK, f32::from(options.dim.min(90)) / 100.0));

    window(NAME, vec![Box::new(copy), Box::new(veil)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_goes_on_where_a_small_workspace_ends() {
        // the workspace of the overview is in the middle, with a reflection on either side
        assert_eq!(pieces(1920.0, 1920.0, 0.0, 0.5, 1.0), [(-480.0, 960.0, true), (480.0, 960.0, false), (1440.0, 960.0, true)]);

        // as it is, there is only the picture
        assert_eq!(pieces(1080.0, 1080.0, 0.0, 1.0, 1.0), [(0.0, 1080.0, false)]);

        // niri rounds the size up and the place to the nearest pixel
        assert_eq!(pieces(1366.0, 1366.0, 0.0, 0.35, 1.0)[1].0, 444.0);

        // one that has gone on by three quarters of a screen
        assert_eq!(pieces(1000.0, 1500.0, 750.0, 1.0, 1.0), [(-750.0, 1500.0, false), (750.0, 1500.0, true)]);

        // and it leaves nothing free, however small it gets
        for zoom in [0.05, 0.2, 0.33, 0.74, 0.99, 1.0] {
            for from in [0.0, 300.0, 5000.0] {
                let row = pieces(1080.0, 1300.0, from, zoom, 1.25);

                let (last, long, _) = *row.last().unwrap();

                assert!(row[0].0 <= 0.0 && last + long >= 1080.0, "{zoom} {from}");
                assert!(row.windows(2).all(|two| (two[0].0 + two[0].1 - two[1].0).abs() < 0.001 && (two[1].0 * 1.25).fract().abs() < 0.001));
            }
        }
    }
}
