//! The level that shows up when the volume or the brightness changes.

use std::any::TypeId;
use std::time::{Duration, Instant, SystemTime};

use amane::{
    Animation, Audio, Brightness, Canvas, Center, Color, Full, Horizontal, Layer, LayerWindow, Margin, Monitor,
    Rectangle, Service, Stack, Vertical, Watch, Widget, Zone, children,
};

use crate::config::{LevelLook, Settings, Wall};
use crate::services::held::{held, shared};
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, Theme};
use crate::ui::motion::{self, glide};
use crate::ui::shapes::{Wave, wavy_column, wavy_line};
use crate::ui::{self, BODY, Items, icon, icons, text};

use super::toasts::is_here;
use super::{bar, dock};

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Volume,
    Microphone,
    Brightness,
}

/// The volume or brightness that just changed.
pub struct Osd {
    level: Level,
    until: Option<Instant>,
    shown: Animation,
    volume: Option<(u8, bool)>,
    microphone: Option<(u8, bool)>,
    brightness: Option<u8>,
    started: SystemTime,
}

shared!(Osd);

impl Service for Osd {
    fn new() -> Self {
        Self {
            level: Level::Volume,
            until: None,
            shown: motion::animation(200),
            volume: None,
            microphone: None,
            brightness: None,
            started: SystemTime::now(),
        }
    }

    fn listen() {
        // itself as well, since the settings show it for a moment
        let news = Watch::new([TypeId::of::<Audio>(), TypeId::of::<Brightness>(), TypeId::of::<Self>()]);

        loop {
            // a window that shows it may hold one of the others, so they are not asked while it waits
            let levels = Levels::now();

            // the control center has its own sliders
            let busy = Panels::read().is_open(Panel::Control);

            let mut osd = Self::write();

            if !osd.update(levels, busy) {
                osd.quiet();
            }

            let left = osd.until.map(|until| until.saturating_duration_since(Instant::now()));

            drop(osd);

            news.wait(left);
        }
    }
}

struct Levels {
    volume: Option<(u8, bool)>,
    microphone: Option<(u8, bool)>,
    light: Option<u8>,
}

impl Levels {
    fn now() -> Self {
        let audio = held::<Audio>();

        let (volume, microphone) = ((audio.volume(), audio.muted()), (audio.microphone_volume(), audio.microphone_muted()));

        drop(audio);

        let brightness = held::<Brightness>();

        Self { volume: Some(volume), microphone: Some(microphone), light: brightness.present().then(|| brightness.percent()) }
    }
}

impl Osd {
    /// Says whether there is something else to show.
    fn update(&mut self, Levels { volume, microphone, light }: Levels, busy: bool) -> bool {
        // values settling while the shell starts are not changes the user made
        let settled = self.started.elapsed().unwrap_or_default() > Duration::from_secs(3);

        let changed = match () {
            () if self.volume.is_some() && self.volume != volume => Some(Level::Volume),
            () if self.microphone.is_some() && self.microphone != microphone => Some(Level::Microphone),
            () if self.brightness.is_some() && self.brightness != light => Some(Level::Brightness),
            () => None,
        };

        (self.volume, self.microphone, self.brightness) = (volume, microphone, light);

        if let Some(level) = changed.filter(|_| settled && !busy) {
            self.level = level;
            self.until = Some(Instant::now() + Duration::from_millis(1600));
            self.shown.to(1.0);

            return true;
        }

        if self.until.is_some_and(|until| until <= Instant::now()) {
            self.until = None;
            self.shown.to(0.0);

            return true;
        }

        false
    }
}

/// Shows it for a moment, to see how it looks where it is now.
pub fn show() {
    let mut osd = Osd::write();

    osd.until = Some(Instant::now() + Duration::from_millis(1800));
    osd.shown = motion::animation(200);
    osd.shown.to(1.0);
}

/// How far the card keeps from the edge of the screen, and its content from the edge of the card.
const AWAY: f32 = 14.0;
const PADDING: f32 = 12.0;

const TRACK: f32 = 200.0;
const GAP: f32 = 8.0;

/// A part of the card, given along the track and across it. The track starts at the empty end.
struct Axis {
    upright: bool,
}

impl Axis {
    fn size(&self, along: f32, across: f32) -> Rectangle {
        let (width, height) = if self.upright { (across, along) } else { (along, across) };

        Rectangle::new().width(width.max(0.0)).height(height.max(0.0))
    }

    fn put(&self, part: Rectangle, along: f32, across: f32) -> Rectangle {
        let (x, y) = if self.upright { (across, along) } else { (along, across) };

        part.translate(x, y)
    }
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let osd = Osd::read();
    let c = Theme::colors();

    let amount = motion::effects(osd.shown.value());

    if amount <= 0.0 || !is_here(monitor) {
        return super::away("amend4-osd", Layer::Overlay);
    }

    let settings = Settings::read();
    let wall = settings.config.level.wall;
    let look = settings.config.level.look;
    let numbered = settings.config.level.number;

    let (value, symbol) = match osd.level {
        Level::Volume => {
            let (volume, muted) = osd.volume.unwrap_or_default();

            (if muted { 0 } else { volume }, ui::volume_icon(volume, muted))
        }
        Level::Microphone => {
            let (volume, muted) = osd.microphone.unwrap_or_default();

            (if muted { 0 } else { volume }, ui::microphone_icon(muted))
        }
        Level::Brightness => (osd.brightness.unwrap_or(0), icons::BRIGHTNESS_6),
    };

    let level = glide("osd level", (f32::from(value) / 100.0).min(1.0), 120).clamp(0.0, 1.0);

    let axis = Axis { upright: matches!(wall, Wall::Left | Wall::Right) };

    let number = numbered.then(|| text(value.to_string(), BODY + 1.0, c.on_surface).weight(amane::Weight::Medium));

    let (content, across, radius) = match look {
        LevelLook::Slider => slider(&c, &axis, level, symbol, number),
        LevelLook::Wave => wave(&c, &axis, level, symbol, number, value > 0),
    };

    let along = PADDING * 2.0 + TRACK + if numbered { GAP + NUMBER } else { 0.0 };

    let (width, height) = if axis.upright { (across, along) } else { (along, across) };

    let around = bar::around();

    let behind_bar = match wall {
        Wall::Left => around.left,
        Wall::Right => around.right,
        Wall::Top => around.top,
        // above the dock, which is where the pointer often is
        Wall::Bottom => around.bottom + dock::reserved(),
    };

    let away = behind_bar + AWAY;

    let screen = (monitor.width as f32, monitor.height as f32);

    let (x, y) = match wall {
        Wall::Left => (away, (screen.1 - height) / 2.0),
        Wall::Right => (screen.0 - width - away, (screen.1 - height) / 2.0),
        Wall::Top => ((screen.0 - width) / 2.0, away),
        Wall::Bottom => ((screen.0 - width) / 2.0, screen.1 - height - away),
    };

    let card = Rectangle::new()
        .width(width)
        .height(height)
        .radius(radius)
        .fill(ui::surface::paint(&c, c.surface_container))
        .border(1.0, ui::rim(&c))
        .child(content);

    let place = ui::surface::Spot { x, y, screen };

    let rest = 20.0 * (1.0 - amount);

    let (from_x, from_y) = match wall {
        Wall::Left => (-rest, 0.0),
        Wall::Right => (rest, 0.0),
        Wall::Top => (0.0, -rest),
        Wall::Bottom => (0.0, rest),
    };

    let card = ui::surface::mounted(&c, card, place, radius, false).opacity(amount).translate(from_x, from_y);

    let window = LayerWindow::new()
        .width(width)
        .height(height)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-osd")
        .click_through();

    let away = away as i32;
    let none = Margin { top: 0, right: 0, bottom: 0, left: 0 };

    let window = match wall {
        Wall::Left => window.anchor_horizontal(Horizontal::Left).margin(Margin { left: away, ..none }),
        Wall::Right => window.anchor_horizontal(Horizontal::Right).margin(Margin { right: away, ..none }),
        Wall::Top => window.anchor_vertical(Vertical::Top).margin(Margin { top: away, ..none }),
        Wall::Bottom => window.anchor_vertical(Vertical::Bottom).margin(Margin { bottom: away, ..none }),
    };

    window.child(card)
}

/// The room for the number, along the track.
const NUMBER: f32 = 30.0;

/// The number in its place, and where the track starts: under it, or to its left.
fn beside(axis: &Axis, number: Option<amane::Text>, thick: f32) -> (Option<Rectangle>, f32) {
    let (at, start) = match (&number, axis.upright) {
        (None, _) => (0.0, PADDING),
        (Some(_), true) => (PADDING, PADDING + NUMBER + GAP),
        (Some(_), false) => (PADDING + TRACK + GAP, PADDING),
    };

    (number.map(|number| axis.put(axis.size(NUMBER, thick).align_child(Center, Center).child(number), at, PADDING)), start)
}

/// Two thick parts with a handle between them. Every side has the same room, and the corners of
/// the card go around the ones of the track.
fn slider(c: &Scheme, axis: &Axis, level: f32, symbol: &str, number: Option<amane::Text>) -> (Stack, f32, f32) {
    const THICK: f32 = 44.0;
    const HANDLE: f32 = 4.0;
    const BESIDE: f32 = 6.0;
    const OUTER: f32 = 16.0;
    const INNER: f32 = 3.0;

    let across = THICK + PADDING * 2.0;

    let (number, start) = beside(axis, number, THICK);

    // counted from the empty end when it stands, and from the full one when it lies
    let room = TRACK - HANDLE;
    let handle = room * if axis.upright { 1.0 - level } else { level };

    let part = |from: f32, to: f32, color: Color, first: bool| {
        let long = (to - from).max(0.0);

        // a sliver has no room for round corners
        let round = |radius: f32| radius.min(long / 2.0);

        let (outer, inner) = (round(OUTER), round(INNER));

        let shape = axis.size(long, THICK).fill(color);

        let shape = match (axis.upright, first) {
            (true, true) => shape.radius_top_left(outer).radius_top_right(outer).radius_bottom_left(inner).radius_bottom_right(inner),
            (true, false) => shape.radius_top_left(inner).radius_top_right(inner).radius_bottom_left(outer).radius_bottom_right(outer),
            (false, true) => shape.radius_top_left(outer).radius_bottom_left(outer).radius_top_right(inner).radius_bottom_right(inner),
            (false, false) => shape.radius_top_left(inner).radius_bottom_left(inner).radius_top_right(outer).radius_bottom_right(outer),
        };

        Box::new(axis.put(shape, start + from, PADDING))
    };

    let back = c.surface_container_highest;

    let (first, second) = if axis.upright { (back, c.primary) } else { (c.primary, back) };

    let grip = axis.size(HANDLE, THICK + 12.0).radius(Full).fill(c.primary);

    // the symbol stands at the full end, on whichever part is there
    let filled = TRACK * level;
    let ink = if filled > 46.0 { c.on_primary } else { c.on_surface_variant };

    let (sign, sign_at) = if axis.upright {
        // moves above the handle when there is no room under it
        (axis.size(24.0, THICK), if filled > 46.0 { TRACK - 34.0 } else { (handle - 40.0).min(TRACK - 34.0) })
    } else {
        (axis.size(24.0, THICK), if filled > 46.0 { 10.0 } else { (handle + 18.0).max(10.0) })
    };

    let mut parts: Items = vec![
        part(0.0, handle - BESIDE, first, true),
        part(handle + HANDLE + BESIDE, TRACK, second, false),
        Box::new(axis.put(grip, start + handle, PADDING - 6.0)),
        Box::new(axis.put(sign.align_child(Center, Center).child(icon(symbol, 24.0, ink)), start + sign_at, PADDING)),
    ];

    parts.extend(number.map(|number| Box::new(number) as Box<dyn Widget>));

    (Stack::new(parts), across, OUTER + PADDING)
}

/// A line that ripples as far as the level goes, with the symbol at its beginning.
fn wave(c: &Scheme, axis: &Axis, level: f32, symbol: &str, number: Option<amane::Text>, on: bool) -> (Stack, f32, f32) {
    const THICK: f32 = 36.0;
    const STROKE: f32 = 8.0;
    const APART: f32 = 6.0;

    let across = THICK + PADDING * 2.0;

    let (number, start) = beside(axis, number, THICK);

    let long = TRACK - THICK - GAP;

    let line = long * level;

    let time = motion::seconds(on);

    let wave = Wave { stroke: STROKE, swing: 5.0, length: 40.0, phase: (time * 0.7) % 1.0 };

    let front: Canvas = if axis.upright { wavy_column(THICK, line.max(STROKE), wave, c.primary) } else { wavy_line(line.max(STROKE), THICK, wave, c.primary) };

    // where the line begins, seen from the start of the track
    let (badge_at, line_at, rest_at) = if axis.upright {
        (TRACK - THICK, long - line.max(STROKE), 0.0)
    } else {
        (0.0, THICK + GAP, THICK + GAP + line + APART)
    };

    let rest = axis.size(long - line - APART, STROKE).radius(Full).fill(c.surface_container_highest);

    let dot_at = if axis.upright { 2.0 } else { TRACK - 6.0 };

    let dot = axis.size(4.0, 4.0).radius(Full).fill(if long - line > 18.0 { c.primary } else { Color::TRANSPARENT });

    let badge = axis.size(THICK, THICK).radius(Full).fill(c.secondary_container).align_child(Center, Center).child(icon(symbol, 22.0, c.on_secondary_container));

    let mut parts: Items = vec![
        Box::new(axis.put(rest, start + rest_at, PADDING + (THICK - STROKE) / 2.0)),
        Box::new(axis.put(dot, start + dot_at, PADDING + (THICK - 4.0) / 2.0)),
        Box::new(axis.put(axis.size(line.max(STROKE), THICK).child(Stack::new(children![front])), start + line_at, PADDING)),
        Box::new(axis.put(badge, start + badge_at, PADDING)),
    ];

    parts.extend(number.map(|number| Box::new(number) as Box<dyn Widget>));

    (Stack::new(parts), across, across / 2.0)
}
