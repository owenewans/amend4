//! New notifications, which show up by themselves.

use std::any::TypeId;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use amane::{
    Horizontal, InputArea, Layer, LayerWindow, Margin, Monitor, Notifications, Rectangle, Service, Stack, Urgency,
    Vertical, Watch, Zone, children,
};

use crate::config::{self, Settings, Side};
use crate::panels;
use crate::panels::note::{self, PAD, Place, Tone};
use crate::services::held::{held, shared};
use crate::state::{Panel, Panels, focused_output};
use crate::theme::Theme;
use crate::ui::grip::{self, Release};
use crate::ui::motion::{self, STEADY, glide, glide_from};
use crate::ui::{self, Corners, INNER, Items, ROW_GAP, SHEET};

use super::bar;

/// Which notifications are still on screen, and since when the pointer has held them there.
#[derive(Default)]
pub struct Popups {
    shown: Vec<u32>,
    /// The ones on their way out, and since when.
    leaving: HashMap<u32, Instant>,
    held: Option<u32>,
    /// The one held when it was last looked.
    was_held: Option<u32>,
    until: HashMap<u32, Instant>,
}

/// How long a popup takes to fade away.
const FADES: Duration = Duration::from_millis(220);

shared!(Popups);

impl Service for Popups {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        // itself as well, since the pointer holds one
        let news = Watch::new([TypeId::of::<Notifications>(), TypeId::of::<Settings>(), TypeId::of::<Self>()]);

        loop {
            // a window that shows them may hold one of the others, so they are not asked while it waits
            let known = Known::now();

            let settings = Settings::read().config.notifications.clone();

            let mut popups = Self::write();

            if !popups.update(&known, &settings) {
                popups.quiet();
            }

            let next = popups.next();

            drop(popups);

            news.wait(next);
        }
    }
}

/// A notification, as far as it matters for how long it shows.
struct Known {
    id: u32,
    urgent: bool,
    age: Duration,
}

impl Known {
    fn now() -> Vec<Self> {
        let notifications = held::<Notifications>();

        let known = notifications.list().iter().map(|note| Self {
            id: note.id(),
            urgent: note.urgency() == Urgency::Critical,
            age: note.received().elapsed().unwrap_or_default(),
        });

        known.collect()
    }
}

impl Popups {
    /// When the next one starts to leave, or is gone.
    fn next(&self) -> Option<Duration> {
        let now = Instant::now();

        let ends = self.shown.iter().filter(|id| self.held != Some(**id)).filter_map(|id| self.until.get(id)).copied();

        let gone = self.leaving.values().map(|since| *since + FADES);

        // urgent ones stay past their end
        ends.filter(|end| *end > now).chain(gone).min().map(|then| then.saturating_duration_since(now) + Duration::from_millis(1))
    }

    /// Says whether other ones are to be shown.
    fn update(&mut self, known: &[Known], settings: &config::Notify) -> bool {
        let wait = Duration::from_secs(u64::from(settings.seconds.max(1)));

        let now = Instant::now();

        let mut shown = Vec::new();

        for Known { id, urgent, age } in known {
            if settings.quiet && !urgent {
                continue;
            }

            // the end is set once, when the notification is first seen or replaced
            let end = self.until.entry(*id).or_insert_with(|| now + wait.saturating_sub(*age));

            // the one that was let go of just now starts over too
            if *age < Duration::from_millis(250) || [self.held, self.was_held].contains(&Some(*id)) {
                *end = now + wait;
            }

            if *urgent || *end > now {
                shown.push(*id);
            }
        }

        self.was_held = self.held;

        self.until.retain(|id, _| known.iter().any(|note| note.id == *id));

        let gone: Vec<u32> = self.shown.iter().copied().filter(|id| !shown.contains(id)).collect();

        let before = self.leaving.len();

        self.leaving.retain(|id, since| since.elapsed() < FADES && !shown.contains(id));

        let changed = shown != self.shown || self.leaving.len() != before;

        self.leaving.extend(gone.into_iter().map(|id| (id, now)));

        self.shown = shown;

        changed
    }
}

const WIDTH: f32 = 400.0;

/// Room beside the popups to throw them into.
const ROOM: f32 = 180.0;

/// Whether this monitor is the one to show things on.
pub(super) fn is_here(monitor: &Monitor) -> bool {
    let focused = focused_output();

    focused.is_empty() || focused == monitor.name
}

pub fn popups(monitor: &Monitor) -> LayerWindow {
    let popups = Popups::read();
    let notifications = held::<Notifications>();
    let settings = Settings::read();
    let c = Theme::colors();

    // these open where the popups are
    let covered = [Panel::Notifications, Panel::Control, Panel::Calendar].iter().any(|panel| Panels::read().is_open(*panel));

    let none = (popups.shown.is_empty() && popups.leaving.is_empty()) || covered;

    if none {
        // the next ones come in anew
        motion::forget_all("popups ");
    }

    if none || !is_here(monitor) {
        return super::away("amend4-popups", Layer::Overlay);
    }

    let side = settings.config.notifications.side;

    // where they come in from
    let from = match side {
        Side::Left => (-WIDTH, 0.0),
        Side::Center => (0.0, -40.0),
        Side::Right => (WIDTH, 0.0),
    };

    let around = bar::around();

    let edge = around.top + 12.0;

    let screen = (monitor.width, monitor.height);

    // the window reaches to the edge of the screen, so nothing is cut off on the way out
    let beside = if side == Side::Left { around.left } else { around.right } + 12.0;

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

    // they lie on a sheet like everything on a panel
    let edges = panels::inset();
    let inside = WIDTH - edges * 2.0;

    let mut cards: Items = Vec::new();
    let mut y = 0.0;

    let on_screen = |id: u32| popups.shown.contains(&id) || popups.leaving.contains_key(&id);

    let notes: Vec<_> = notifications.list().iter().rev().filter(|note| on_screen(note.id())).take(5).collect();

    let stays: Vec<u32> = notes.iter().map(|note| note.id()).filter(|id| popups.shown.contains(id)).collect();

    // the only one there is takes the sheet with it
    let carried = if let [note] = notes[..] { grip::swiped(&popup_name(note.id()), WIDTH) } else { 0.0 };

    for note in notes {
        let id = note.id();
        let name = popup_name(id);

        let tone = Tone::of(&c, &name, stays.first() == Some(&id), note.urgency() == Urgency::Critical);

        let (body, height) = note::contents(note, &name, &Place { width: inside - PAD * 2.0, lines: 3, signed: true, large: true, tone });

        let height = height + PAD * 2.0;

        let come = glide_from(format!("come {name}"), 0.0, if popups.shown.contains(&id) { 1.0 } else { 0.0 }, STEADY);
        let down = glide(format!("down {name}"), y, STEADY);
        let aside = grip::swiped(&name, WIDTH) - carried;

        let (first, last) = (stays.first() == Some(&id), stays.last() == Some(&id));

        // one that is pulled out of the stack is round on its own
        let free = (aside.abs() / 40.0).min(1.0);

        let corner = |side: &str, end: bool| {
            let radius = glide(format!("{name} {side}"), if end || !stays.contains(&id) { ui::corner() } else { INNER }, STEADY);

            radius + (ui::corner() - radius) * free
        };

        let (round, below) = (corner("top", first), corner("bottom", last));

        let (hovered, over) = (name.clone(), name.clone());

        let card = Corners(round, round, below, below)
            .on(Rectangle::new().width(inside).height(height))
            .fill(ui::lit(&name, ui::surface::inner(tone.paper), tone.ink))
            .padding(PAD)
            .cursor(amane::Pointer)
            .name(&name)
            .on_hover(move |inside| {
                motion::set_hovered(&hovered, inside);

                Popups::write().held = inside.then_some(id);
            })
            .child(body)
            .scale(0.9 + 0.1 * come)
            .opacity(come.clamp(0.0, 1.0) * (1.0 - aside.abs() / WIDTH).clamp(0.0, 1.0).sqrt())
            .translate(aside, 0.0);

        // stays where it is while the card on it is pulled aside
        let holder = grip::piece(Rectangle::new().width(inside).height(height), &name)
            .name(&format!("{name} place"))
            .on_hover(move |inside| motion::set_over(&over, inside))
            .child(card);

        cards.push(Box::new(ui::at(edges, edges + down, holder)));

        y += height + ROW_GAP;
    }

    // it comes in with the first of them and goes with the last
    let come = glide_from("popups come", 0.0, if stays.is_empty() { 0.0 } else { 1.0 }, STEADY);

    let wanted = y - ROW_GAP + edges * 2.0;
    let shown = glide("popups height", wanted, STEADY).round();

    // the window is large enough for both, as it cannot follow every step
    let tall = wanted.max(shown);

    let sheet = Rectangle::new().width(WIDTH).height(shown).radius(SHEET).fill(ui::surface::paint(&c, c.surface_container_low)).border(1.0, ui::rim(&c));

    let sheet = ui::surface::mounted(&c, sheet, ui::surface::Spot { x: x + carried, y: edge, screen }, SHEET, false);

    let pile = Rectangle::new()
        .width(WIDTH)
        .height(tall)
        .opacity(come.clamp(0.0, 1.0) * (1.0 - carried.abs() / WIDTH).clamp(0.0, 1.0).sqrt())
        .translate(carried + if stays.is_empty() { 0.0 } else { from.0 * (1.0 - come) }, from.1 * (1.0 - come))
        .child(Stack::new(children![sheet, Stack::new(cards).width(WIDTH).height(tall)]).width(WIDTH).height(tall));

    let areas = if stays.is_empty() {
        Vec::new()
    } else {
        vec![InputArea { x: inset as i32, y: 0, width: WIDTH as i32, height: wanted as i32 }]
    };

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
        .child(grip::ground("toasts ground", Rectangle::new().width(window).height(tall), let_go).child(Stack::new(children![ui::at(inset, 0.0, pile)])))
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
