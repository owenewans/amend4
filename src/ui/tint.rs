//! Program icons fitted to the shell: in the colours of the theme, as tiles that are all alike, or only
//! what is drawn on them.

use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use amane::{Center, Color, Image, Rectangle, Service};

use self::drawing::{Look, PART, SIZE, Tone, draw, load};
use crate::paths;
use crate::services::held::shared;
use crate::theme::{Scheme, luminance, mix};

mod drawing;
mod flat;
mod plate;
mod trace;

static ON: AtomicBool = AtomicBool::new(false);

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Goes up when icons are redrawn in another way, so that the old ones are left behind.
const KIND: u32 = 8;

#[derive(Clone)]
enum State {
    /// It is being made.
    Soon,
    /// It cannot be read.
    Never,
    /// Where it is, and whether it brings the plate of its tile.
    Ready(PathBuf, bool),
}

#[derive(Default)]
pub struct Tints(HashMap<(PathBuf, Look), State>);

shared!(Tints);

impl Service for Tints {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

fn tone(color: Color) -> Tone {
    [color.red(), color.green(), color.blue()]
}

/// A picture in its own colours, sharp at any scale.
pub fn boxed(size: f32, picture: &Path) -> Rectangle {
    sharp(size, picture, None)
}

fn sharp(size: f32, picture: &Path, before: Option<PathBuf>) -> Rectangle {
    let detail = (size * 2.0).round() as u32;

    Rectangle::new().width(size).height(size).fill(Image::contain(picture.to_path_buf()).thumbnail(detail, detail).sharp().after(before))
}

/// The plate of a tile in the colours of the theme and the ink on it. The one in front stands out.
pub fn accent(c: &Scheme, front: f32) -> (Color, Color) {
    let ink = if front > 0.5 { c.on_primary } else { c.on_primary_container };

    (mix(c.primary_container, c.primary, front), ink)
}

/// The name of our drawing for a program whose icon is not installed.
pub fn drawn(app: &str) -> Option<PathBuf> {
    flat::is_drawn(app).then(|| PathBuf::from(format!("{app}.svg")))
}

/// The icon as a tile. Whatever it stands on, they are all of one size and one shape.
pub fn tile(c: &Scheme, path: &Path, size: f32, corner: f32, front: f32) -> Rectangle {
    let place = Rectangle::new().width(size).height(size).radius(corner);

    let (plate, ink) = accent(c, front);

    let (plate, look) = if ON.load(Ordering::Relaxed) {
        (plate, Look::Tile(tone(ink)))
    } else {
        (mix(c.surface_container_highest, c.secondary_container, front), Look::Own(luminance(c.surface_container) < 0.5))
    };

    match fitted(path, look) {
        State::Soon => place.fill(plate),
        State::Never => place.fill(plate).align_child(Center, Center).child(boxed((size * PART).round(), path)),
        State::Ready(path, false) => place.fill(plate).child(boxed(size, &path)),
        State::Ready(path, true) => {
            let detail = (size * 2.0) as u32;

            place.fill(Image::cover(path).thumbnail(detail, detail).sharp())
        }
    }
}

/// Only what is drawn on an icon, for a button, which is a plate already.
pub fn sign(path: &Path, size: f32, ink: Color) -> Rectangle {
    sign_after(path, None, size, ink)
}

/// The same always in this colour, also for an icon that has colours of its own.
pub fn mark(path: &Path, size: f32, ink: Color) -> Rectangle {
    match fitted(path, Look::Sign(tone(ink), true)) {
        State::Soon => Rectangle::new().width(size).height(size),
        State::Never => sharp(size, path, None),
        State::Ready(path, _) => sharp(size, &path, None),
    }
}

/// The same for one that changes: the one before stays until the new one is ready.
pub fn sign_after(path: &Path, before: Option<&Path>, size: f32, ink: Color) -> Rectangle {
    let drawn = |path: &Path| match fitted(path, Look::Sign(tone(ink), ON.load(Ordering::Relaxed))) {
        State::Soon => None,
        State::Never => Some(path.to_path_buf()),
        State::Ready(path, _) => Some(path),
    };

    let before = before.and_then(drawn);

    match drawn(path).or_else(|| before.clone()) {
        Some(path) => sharp(size, &path, before),
        None => Rectangle::new().width(size).height(size),
    }
}

/// The icon with this look, which is made in a thread and kept.
fn fitted(path: &Path, look: Look) -> State {
    let wanted = (path.to_path_buf(), look);

    if let Some(known) = Tints::read().0.get(&wanted) {
        return known.clone();
    }

    // in another colour it may be there already, and that is better than nothing for a moment
    let like = |other: &Look| std::mem::discriminant(other) == std::mem::discriminant(&look);

    let old = Tints::read().0.iter().find(|((known, other), state)| known == path && like(other) && matches!(state, State::Ready(..))).map(|(_, state)| state.clone());

    // a view may not write to a service while it is being drawn, and drawing takes a while anyway
    std::thread::spawn(move || {
        {
            let mut tints = Tints::write();

            if tints.0.contains_key(&wanted) {
                return;
            }

            tints.0.insert(wanted.clone(), State::Soon);

            // nothing looks different yet
            tints.quiet();
        }

        let made = make(&wanted.0, look).map_or(State::Never, |(path, full)| State::Ready(path, full));

        Tints::write().0.insert(wanted, made);
    });

    old.unwrap_or(State::Soon)
}

fn make(path: &Path, look: Look) -> Option<(PathBuf, bool)> {
    let changed = fs::metadata(path).and_then(|data| data.modified()).ok();

    let mut hasher = DefaultHasher::new();

    (path, look, changed, SIZE, KIND).hash(&mut hasher);

    const LINES: &str = ".svg";
    const PICTURE: &str = ".png";
    const FULL: &str = "-full.png";

    let file = |ending: &str| paths::cache("icons").join(format!("{:016x}{ending}", hasher.finish()));

    if let Some(ending) = [LINES, PICTURE, FULL].into_iter().find(|ending| file(ending).is_file()) {
        return Some((file(ending), ending == FULL));
    }

    let flat = match look {
        Look::Tile(ink) => flat::draw(path, ink, flat::TILE),
        Look::Sign(ink, true) => flat::draw(path, ink, 1.0),
        Look::Own(dark) if !path.is_file() => flat::draw(path, if dark { [255; 3] } else { [0; 3] }, flat::TILE),
        Look::Sign(ink, false) if !path.is_file() => flat::draw(path, ink, 1.0),
        _ => None,
    };

    let (made, ending) = match flat {
        Some(flat::Made::Lines(lines)) => (lines.into_bytes(), LINES),
        Some(flat::Made::Picture(picture)) => (picture.encode_png().ok()?, PICTURE),
        None => {
            let (picture, full) = draw(&load(path)?, look)?;

            (picture.encode_png().ok()?, if full { FULL } else { PICTURE })
        }
    };

    let target = file(ending);

    fs::create_dir_all(target.parent()?).ok()?;

    // written aside first, so a half-made file is never shown
    let part = target.with_extension("part");

    fs::write(&part, made).ok()?;
    fs::rename(&part, &target).ok()?;

    Some((target, ending == FULL))
}
