//! What shows up by itself: new notifications, and the level when volume or brightness changes.

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use amane::{
    Animation, Audio, Brightness, Center, Column, Full, Horizontal, InputArea, Layer, LayerWindow, Margin, Monitor,
    Notifications, Rectangle, Service, Stack, Urgency, Vertical, Zone, children,
};

use crate::config::{Edge, Settings, Side};
use crate::panels::notifications::contents;
use crate::state::{Panel, Panels, focused_output};
use crate::theme::Theme;
use crate::ui::grip::{self, Release};
use crate::ui::motion::{STEADY, glide, glide_from};
use crate::ui::{self, Items, icon, icons, strong};

use super::bar;

/// Which notifications are still on screen, and since when the pointer has held them there.
#[derive(Default)]
pub struct Popups {
    shown: Vec<u32>,
    /// The ones on their way out, and since when.
    leaving: HashMap<u32, Instant>,
    held: Option<u32>,
    until: HashMap<u32, Instant>,
}

/// How long a popup takes to fade away.
const FADES: Duration = Duration::from_millis(220);

impl Service for Popups {
    fn new() -> Self {
        Self::default()
    }

    fn interval() -> Duration {
        Duration::from_millis(100)
    }

    fn update(&mut self) -> bool {
        let notifications = Notifications::read();
        let settings = Settings::read();

        let quiet = settings.config.notifications.quiet;
        let wait = Duration::from_secs(u64::from(settings.config.notifications.seconds.max(1)));

        let now = Instant::now();

        let mut shown = Vec::new();

        for note in notifications.list() {
            let urgent = note.urgency() == Urgency::Critical;

            if quiet && !urgent {
                continue;
            }

            let age = note.received().elapsed().unwrap_or_default();

            // the end is set once, when the notification is first seen or replaced
            let end = self.until.entry(note.id()).or_insert_with(|| now + wait.saturating_sub(age));

            if age < Duration::from_millis(250) || self.held == Some(note.id()) {
                *end = now + wait;
            }

            if urgent || *end > now {
                shown.push(note.id());
            }
        }

        self.until.retain(|id, _| notifications.list().iter().any(|note| note.id() == *id));

        let gone: Vec<u32> = self.shown.iter().copied().filter(|id| !shown.contains(id)).collect();

        let before = self.leaving.len();

        self.leaving.retain(|id, since| since.elapsed() < FADES && !shown.contains(id));

        let changed = shown != self.shown || self.leaving.len() != before;

        self.leaving.extend(gone.into_iter().map(|id| (id, now)));

        self.shown = shown;

        changed
    }
}

const WIDTH: f32 = 380.0;
const PAD: f32 = 14.0;
const GAP: f32 = 8.0;
const RADIUS: f32 = 16.0;

/// Room beside the popups to throw them into.
const ROOM: f32 = 180.0;

/// Whether this monitor is the one to show things on.
fn is_here(monitor: &Monitor) -> bool {
    let focused = focused_output();

    focused.is_empty() || focused == monitor.name
}

pub fn popups(monitor: &Monitor) -> LayerWindow {
    let popups = Popups::read();
    let notifications = Notifications::read();
    let settings = Settings::read();
    let c = Theme::colors();

    // these open where the popups are
    let covered = [Panel::Notifications, Panel::Control, Panel::Calendar].iter().any(|panel| Panels::read().is_open(*panel));

    if (popups.shown.is_empty() && popups.leaving.is_empty()) || covered || !is_here(monitor) {
        return super::away("amend4-popups", Layer::Overlay);
    }

    let side = settings.config.notifications.side;

    // where they come in from
    let from = match side {
        Side::Left => (-WIDTH, 0.0),
        Side::Center => (0.0, -40.0),
        Side::Right => (WIDTH, 0.0),
    };

    let top = settings.config.bar.edge == Edge::Top;
    let frame = super::frame::width();

    let edge = if top { bar::thickness() } else { frame } + 12.0;

    let screen = (monitor.width as f32, monitor.height as f32);

    // the window reaches to the edge of the screen, so nothing is cut off on the way out
    let beside = frame + 12.0;

    let (window, inset) = match side {
        Side::Left => (WIDTH + ROOM + beside, beside),
        Side::Center => (WIDTH + ROOM * 2.0, ROOM),
        Side::Right => (WIDTH + ROOM + beside, ROOM),
    };

    let x = match side {
        Side::Left => beside,
        Side::Center => (screen.0 - WIDTH) / 2.0,
        Side::Right => screen.0 - WIDTH - beside,
    };

    let place = ui::surface::Spot { x, y: edge, screen };

    let mut cards: Items = Vec::new();
    let mut areas = Vec::new();
    let mut y = 0.0;

    let on_screen = |id: u32| popups.shown.contains(&id) || popups.leaving.contains_key(&id);

    for note in notifications.list().iter().rev().filter(|note| on_screen(note.id())).take(5) {
        let id = note.id();
        let name = popup_name(id);

        let (body, height) = contents(&c, note, WIDTH - PAD * 2.0, "popup", 3);

        let height = height + PAD * 2.0;

        let stays = popups.shown.contains(&id);

        let come = glide_from(format!("come {name}"), 0.0, if stays { 1.0 } else { 0.0 }, STEADY);
        let down = glide(format!("down {name}"), y, STEADY);
        let aside = grip::swiped(&name, WIDTH);

        let hovered = name.clone();

        let card = Rectangle::new()
            .width(WIDTH)
            .height(height)
            .radius(RADIUS)
            .fill(ui::surface::paint(&c, ui::lit(&name, c.surface_container, c.on_surface)))
            .border(1.0, ui::rim(&c))
            .padding(PAD)
            .cursor(amane::Pointer)
            .on_hover(move |inside| {
                ui::motion::set_hovered(&hovered, inside);

                Popups::write().held = inside.then_some(id);
            })
            .child(body);

        let spot = place.moved(aside, down);

        let card = ui::surface::mounted(&c, card, spot, RADIUS, false)
            .opacity(come * (1.0 - aside.abs() / WIDTH).clamp(0.0, 1.0).sqrt())
            .translate(aside + if stays { from.0 * (1.0 - come) } else { 0.0 }, from.1 * (1.0 - come));

        // stays where it is while the card on it is pulled aside
        let holder = grip::piece(Rectangle::new().width(WIDTH).height(height), &name).child(card);

        cards.push(Box::new(ui::at(inset, down, holder)));

        if stays {
            areas.push(InputArea { x: inset as i32, y: down as i32, width: WIDTH as i32, height: height as i32 });
        }

        y += height + GAP;
    }

    let tall = (y - GAP).max(1.0);

    // keeps its height until the last card has moved up
    let tall = tall.max(glide("popups height", tall, STEADY));

    LayerWindow::new()
        .width(window)
        .height(tall)
        .anchor_vertical(Vertical::Top)
        .anchor_horizontal(match side {
            Side::Left => Horizontal::Left,
            Side::Center => Horizontal::Middle,
            Side::Right => Horizontal::Right,
        })
        .margin(Margin { top: edge as i32, right: 0, bottom: 0, left: 0 })
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-popups")
        .input_region(areas)
        .child(grip::ground(Rectangle::new().width(window).height(tall), let_go).child(Stack::new(cards)))
}

fn popup_name(id: u32) -> String {
    format!("popup {id}")
}

fn let_go(release: Release) {
    let number = |name: &str| name.strip_prefix("popup ").and_then(|id| id.parse::<u32>().ok());

    match release {
        Release::Click { button: amane::Button::Left, id: name, .. } => {
            if let Some(id) = number(&name) {
                Notifications::click(id);
            }
        }
        // only the left button takes hold of a card, but the pointer is on one either way
        Release::Click { .. } => {
            let held = Popups::read().held;

            if let Some(id) = held {
                Notifications::dismiss(id);
            }
        }
        Release::Drop { id: name, from, at, speed, .. } => {
            if let Some(id) = number(&name) {
                grip::threw(&name, at.x - from.x, speed, WIDTH, move || Notifications::dismiss(id));
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Volume,
    Brightness,
}

/// The volume or brightness that just changed.
pub struct Osd {
    level: Level,
    until: Option<Instant>,
    shown: Animation,
    volume: Option<(u8, bool)>,
    brightness: Option<u8>,
    started: SystemTime,
}

impl Service for Osd {
    fn new() -> Self {
        Self {
            level: Level::Volume,
            until: None,
            shown: ui::motion::animation(180),
            volume: None,
            brightness: None,
            started: SystemTime::now(),
        }
    }

    fn interval() -> Duration {
        Duration::from_millis(50)
    }

    fn update(&mut self) -> bool {
        let audio = Audio::read();
        let brightness = Brightness::read();

        let volume = Some((audio.volume(), audio.muted()));
        let light = brightness.present().then(|| brightness.percent());

        // values settling while the shell starts are not changes the user made
        let settled = self.started.elapsed().unwrap_or_default() > Duration::from_secs(3);

        let changed = match () {
            () if self.volume.is_some() && self.volume != volume => Some(Level::Volume),
            () if self.brightness.is_some() && self.brightness != light => Some(Level::Brightness),
            () => None,
        };

        (self.volume, self.brightness) = (volume, light);

        // the control center has its own sliders
        let busy = Panels::read().is_open(Panel::Control);

        if let Some(level) = changed.filter(|_| settled && !busy) {
            self.level = level;
            self.until = Some(Instant::now() + Duration::from_millis(1600));
            self.shown.to(1.0);

            return true;
        }

        if self.until.is_some_and(|until| until < Instant::now()) {
            self.until = None;
            self.shown.to(0.0);

            return true;
        }

        false
    }
}

pub fn osd(monitor: &Monitor) -> LayerWindow {
    const WIDTH: f32 = 64.0;
    const HEIGHT: f32 = 252.0;
    const TRACK: f32 = 176.0;
    const THICK: f32 = 40.0;

    let osd = Osd::read();
    let c = Theme::colors();
    let frame = super::frame::width();

    let amount = ui::motion::effects(osd.shown.value());

    if amount <= 0.0 || !is_here(monitor) {
        return super::away("amend4-osd", Layer::Overlay);
    }

    let (value, symbol) = match osd.level {
        Level::Volume => {
            let (volume, muted) = osd.volume.unwrap_or_default();

            (if muted { 0 } else { volume }, ui::volume_icon(volume, muted))
        }
        Level::Brightness => (osd.brightness.unwrap_or(0), icons::BRIGHTNESS_6),
    };

    let level = ui::motion::glide("osd level", f32::from(value) / 100.0, 120);

    // the same slider as in the control center, standing up: two parts with a handle between them
    let handle = 2.0 + (TRACK - 4.0) * (1.0 - level);

    let part = |from: f32, to: f32, color: amane::Color, end: (f32, f32)| {
        let height = (to - from).max(0.0);
        let most = height / 2.0;

        Rectangle::new()
            .width(THICK)
            .height(height)
            .radius_top_left(end.0.min(most))
            .radius_top_right(end.0.min(most))
            .radius_bottom_left(end.1.min(most))
            .radius_bottom_right(end.1.min(most))
            .fill(color)
            .translate(4.0, from)
    };

    let full = TRACK - handle > 40.0;

    let mut parts: Items = vec![
        Box::new(part(0.0, handle - 8.0, c.surface_container_highest, (14.0, 3.0))),
        Box::new(part(handle + 8.0, TRACK, c.primary, (3.0, 14.0))),
        Box::new(Rectangle::new().width(THICK + 8.0).height(4.0).radius(Full).fill(c.primary).translate(0.0, handle - 2.0)),
    ];

    let (ink, y) = if full { (c.on_primary, TRACK - 34.0) } else { (c.on_surface_variant, 10.0) };

    parts.push(Box::new(ui::boxed(THICK + 8.0, 24.0, icon(symbol, 22.0, ink)).translate(0.0, y)));

    let track = Rectangle::new().width(THICK + 8.0).height(TRACK).child(Stack::new(parts));

    let card = Rectangle::new()
        .width(WIDTH)
        .height(HEIGHT)
        .radius(28.0)
        .fill(ui::surface::paint(&c, c.surface_container_low))
        .border(1.0, ui::rim(&c))
        .align_child(Center, Center)
        .child(
            Column::new(children![ui::boxed(48.0, 22.0, strong(format!("{value}%"), ui::BODY, c.on_surface)), track])
                .gap(10.0)
                .align(Center),
        );

    let screen = (monitor.width as f32, monitor.height as f32);

    let place = ui::surface::Spot { x: screen.0 - WIDTH - frame - 14.0, y: (screen.1 - HEIGHT) / 2.0, screen };

    LayerWindow::new()
        .width(WIDTH)
        .height(HEIGHT)
        .anchor_horizontal(Horizontal::Right)
        .margin(Margin { top: 0, right: (frame + 14.0) as i32, bottom: 0, left: 0 })
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-osd")
        .click_through()
        .child(
            ui::surface::mounted(&c, card, place, 28.0, false).opacity(amount).translate(16.0 * (1.0 - amount), 0.0),
        )
}
