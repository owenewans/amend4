//! The widgets on the desktop, and the mode for moving them around.

use std::any::TypeId;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::{
    Animation, Battery, Button, Cap, Center, Color, Column, End, Full, Grab, Horizontal, Keyboard, Layer, LayerWindow, Margin,
    Monitor, Padding, Parent, Path, Point, Rectangle, Row, Service, Shape as _, Stack, Start, Vertical, Watch, Weight, Widget,
    Zone, children, window_size,
};

use chrono::Timelike;

use crate::config::{Anchor, ClockFace, ClockLook, Config, LoadStyle, Mode, Placement, Settings, WidgetKind, default_widgets, keep};
use crate::i18n::t;
use crate::panels::{calendar, media, resources, todo, weather as weather_panel};
use crate::plugins::scene::{self, Ledge};
use crate::plugins::{self, Plugins};
use crate::services::clock::Clock;
use crate::services::held::{held, shared};
use crate::services::player::Media;
use crate::services::stats::Stats;
use crate::services::track::Track;
use crate::services::weather::{self, Weather};
use crate::services::workspaces;
use crate::shell::background::Backdrop;
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, Theme, alpha, contrast, luminance, mix, parse_hex};
use crate::ui::motion::{QUICK, STEADY};
use crate::ui::sky::sky;
use crate::ui::surface::{self, Spot, mounted};
use crate::ui::{self, BODY, Items, Look, digits, SMALL, TITLE, icon, icons, load_ring, strong, tap, text};

/// The space between widgets, and between them and the edges.
const GAP: f32 = 20.0;

/// Between the cards of one widget.
const TIGHT: f32 = 12.0;

/// From the edges of the screen to where widgets usually stand, and to the first line of the grid.
const EDGE: f32 = 24.0;

/// How close an edge has to come before it snaps.
const REACH: f32 = 10.0;

const COLUMN: f32 = 364.0;

/// The space inside a card, around the groups in it.
const CARD: f32 = 12.0;

/// The width of the weather while there is none to show.
const PILL: f32 = 210.0;

const WEATHER: f32 = CARD * 2.0 + weather_panel::NOW + ui::ROW_GAP + HOURS;
const HOURS: f32 = 92.0;

/// The least height the four rings need.
const TILES: f32 = 340.0;

pub struct Editing {
    pub active: bool,
    shown: Animation,
    since: Option<Instant>,
    after: Option<fn()>,
}

shared!(Editing, Room, Song);

impl Service for Editing {
    fn new() -> Self {
        Self { active: false, shown: ui::motion::animation(STEADY), since: None, after: None }
    }

    fn listen() {}
}

pub fn set_editing(active: bool) {
    let mut editing = Editing::write();

    if editing.active != active {
        editing.since = Some(Instant::now());
    }

    editing.active = active;
    editing.shown.to(if active { 1.0 } else { 0.0 });

    let after = editing.after.take();

    drop(editing);

    if let Some(after) = after.filter(|_| !active) {
        after();
    }
}

/*
 * widgets that move are drawn by the desktop while they are arranged and by their own windows
 * otherwise. who had them goes on until the other has really drawn them, or they would be gone
 * for a moment in between
 */
impl Editing {
    fn hands_over(&self) -> bool {
        const LONGEST: Duration = Duration::from_secs(1);

        self.since.is_some_and(|since| since.elapsed() < LONGEST)
    }
}

/// How many frames it takes until something is on the screen for sure.
const ENOUGH: u32 = 3;

thread_local! {
    /// How many frames somebody has drawn since it was their turn.
    static DRAWN: RefCell<HashMap<String, u32>> = RefCell::default();
}

fn drawn(who: &str) -> bool {
    DRAWN.with_borrow(|drawn| drawn.get(who).is_some_and(|frames| *frames >= ENOUGH))
}

fn note_drawn(who: &str, its_turn: bool) {
    DRAWN.with_borrow_mut(|drawn| {
        if its_turn {
            let frames = drawn.entry(String::from(who)).or_default();

            *frames = (*frames + 1).min(ENOUGH);
        } else {
            drawn.remove(who);
        }
    });
}

/// Goes back to where the widgets were set to be arranged from.
pub fn when_done(after: fn()) {
    Editing::write().after = Some(after);
}

/// The clock in another look, at the size that suits it.
pub fn set_clock(look: ClockLook) {
    Settings::change(|config| {
        config.clock.look = look;

        for placement in config.widgets.iter_mut().filter(|placement| placement.kind == WidgetKind::Clock) {
            placement.size = None;
        }
    });
}

struct Drag {
    kind: WidgetKind,
    grab: (f32, f32),
    at: (f32, f32),
    free: (f32, f32),
}

/// A widget whose corner is being pulled.
struct Pull {
    kind: WidgetKind,
    grab: (f32, f32),
    size: (f32, f32),
}

thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
    static PULL: RefCell<Option<Pull>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Area {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Area {
    fn touches(self, other: Area) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }
}

/// The lines of the grid along one side of the screen, evenly from edge to edge. The one in the
/// middle is there too when they are an even number apart.
fn lines(length: f32, step: f32) -> Vec<f32> {
    let room = (length - EDGE * 2.0).max(1.0);

    let count = (room / step.max(8.0)).round().max(1.0);

    (0..=count as usize).map(|index| (EDGE + room * index as f32 / count).round()).collect()
}

/// The grid on the desktop, and in the accent the lines that the widget in hand stands on.
fn grid(c: &Scheme, step: f32, screen: (f32, f32), held: Option<Area>, amount: f32) -> Stack {
    let (width, height) = screen;

    let mut parts: Items = vec![Box::new(Rectangle::new().width(width).height(height).fill(alpha(Color::rgb(0, 0, 0), 0.32 * amount)))];

    let on = |line: f32, start: f32, size: f32| (line - start).abs() < 0.6 || (line - start - size).abs() < 0.6;

    let mut line = |x: f32, y: f32, wide: f32, tall: f32, lit: bool| {
        let (color, thick) = if lit { (alpha(c.primary, 0.9 * amount), 2.0) } else { (alpha(Color::rgb(255, 255, 255), 0.2 * amount), 1.0) };

        let (wide, tall) = (if wide < 1.5 { thick } else { wide }, if tall < 1.5 { thick } else { tall });

        parts.push(Box::new(Rectangle::new().width(wide).height(tall).fill(color).translate(x, y)));
    };

    let (columns, rows) = (lines(width, step), lines(height, step));

    // the lit ones last, so nothing crosses them
    for lit in [false, true] {
        for &x in columns.iter().filter(|&&x| held.is_some_and(|area| on(x, area.x, area.width)) == lit) {
            line(x, 0.0, 1.0, height, lit);
        }

        for &y in rows.iter().filter(|&&y| held.is_some_and(|area| on(y, area.y, area.height)) == lit) {
            line(0.0, y, width, 1.0, lit);
        }
    }

    Stack::new(parts)
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let c = Theme::colors();
    let editing = Editing::read();
    let settings = Settings::read();

    let (mut width, mut height) = window_size();

    // the very first frame comes before the compositor has said how much room there is
    if width < 1.0 {
        (width, height) = (monitor.width as f32, monitor.height as f32);
    } else {
        remember_room(&monitor.name, (width, height));
    }

    let mut layers: Items = Vec::new();

    layers.push(Box::new(ground(&monitor.name)));

    let areas = areas(&settings.config, (width, height), editing.active);

    note_ledges(&monitor.name, if editing.active { &[] } else { &areas });

    let amount = editing.shown.value();

    note_drawn(&monitor.name, editing.active);

    if editing.hands_over() {
        ui::motion::once_more();
    }

    let step = settings.config.widget_grid.on.then_some(settings.config.widget_grid.step);

    if let Some(step) = step.filter(|_| amount > 0.0) {
        let held = DRAG.with_borrow(|drag| {
            let drag = drag.as_ref()?;

            areas.iter().find(|placed| placed.kind == drag.kind).map(|placed| Area { x: drag.at.0, y: drag.at.1, ..placed.area })
        });

        layers.push(Box::new(Stack::new(children![grid(&c, step, (width, height), held, amount), landing(&c, held)])));
    }

    let busy = DRAG.with_borrow(Option::is_some) || PULL.with_borrow(Option::is_some);

    let mut arranged: Vec<(Placed, Anchor)> = Vec::new();

    for &Placed { kind, mut area, scale } in &areas {
        // while they are not being moved, these have windows of their own
        if moves(kind) && !editing.active && (!editing.hands_over() || drawn(&format!("{} {kind:?}", monitor.name))) {
            continue;
        }

        let dragged = DRAG.with_borrow(|drag| drag.as_ref().filter(|drag| drag.kind == kind).map(|drag| (drag.at, drag.free)));

        let mut time = if dragged.is_some() { 0 } else { STEADY };

        if let Some((at, free)) = dragged {
            (area.x, area.y) = if step.is_some() { free } else { at };
        }

        let anchor = settings.config.widgets.iter().find(|placement| placement.kind == kind).map_or(Anchor::TopLeft, |placement| placement.anchor);

        let pulled_to = PULL.with_borrow(|pull| pull.as_ref().filter(|pull| pull.kind == kind).map(|pull| pull.size));

        if let Some(size) = pulled_to {
            area = pulled(area, size, anchor);
            time = if step.is_some() { QUICK } else { 0 };
        }

        let area = travelling(&monitor.name, kind, area, time);

        let body = build(&Theme::of_widget(kind), kind, scale, area, monitor, (width, height), false);

        let mut layered: Items = vec![Box::new(body)];

        if editing.active {
            let color = if !busy || dragged.is_some() || pulled_to.is_some() { c.primary } else { alpha(c.primary, 0.4) };

            layered.push(Box::new(Rectangle::new().width(area.width).height(area.height).radius(28.0).border(2.0, color)));

            arranged.push((Placed { kind, area, scale }, anchor));
        }

        layers.push(Box::new(
            Rectangle::new()
                .width(area.width)
                .height(area.height)
                .translate(area.x, area.y)
                .child(Stack::new(layered)),
        ));
    }

    /*
     * amane counts letting go only over the thing that was pressed, by its place among the others.
     * so what is held covers the whole screen, and nothing is left that would lie on top of it
     */
    for &(Placed { kind, area, scale }, anchor) in &arranged {
        let is_held = DRAG.with_borrow(|drag| drag.as_ref().is_some_and(|drag| drag.kind == kind));
        let is_pulled = PULL.with_borrow(|pull| pull.as_ref().is_some_and(|pull| pull.kind == kind));

        let others: Vec<Area> = areas.iter().filter(|other| other.kind != kind).map(|other| other.area).collect();

        let mut layered: Items = vec![Box::new(handle(kind, area, others, (width, height), step, is_held))];

        if !is_held {
            let opacity = if busy { 0.0 } else { 1.0 };

            layered.push(Box::new(controls(&c, kind, (area.width, area.height), anchor, &settings.config).opacity(opacity)));

            if stretches(kind, &settings.config) {
                let corner = corner(&c, kind, area, anchor, scale, (width, height), &settings.config, is_pulled);

                layered.push(Box::new(corner.opacity(if is_pulled { 1.0 } else { opacity })));
            }
        }

        layers.push(Box::new(
            Rectangle::new().width(area.width).height(area.height).translate(area.x, area.y).child(Stack::new(layered)),
        ));

        if is_held || is_pulled {
            break;
        }
    }

    if busy {
        ui::motion::put("widgets toolbar", 0.0);
    }

    if amount > 0.0 && !busy {
        let back = ui::motion::glide("widgets toolbar", 1.0, QUICK);

        layers.push(Box::new(toolbar(&c, &settings.config.widgets, step.is_some(), width, amount * back)));
    }

    let typing = areas.iter().any(|placed| placed.kind == WidgetKind::Todo);

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Bottom)
        .space(Zone::Respect)
        .keyboard(if typing { Keyboard::OnDemand } else { Keyboard::None })
        .namespace("amend4-desktop")
        .child(Stack::new(layers))
}

/// Tells the plugins that draw over the screen where the cards are.
fn note_ledges(output: &str, areas: &[Placed]) {
    let (left, top) = origin();

    let mut ledges = Vec::new();

    for &Placed { kind, area, scale } in areas {
        let ledge = |x: f32, width: f32| Ledge { x: left + area.x + x, y: top + area.y, width, radius: 28.0 * scale, hangs: false };

        match kind {
            // nothing can lie on digits
            WidgetKind::Clock => {}
            WidgetKind::Resources if Settings::read().config.load_style != LoadStyle::Card => {
                let each = (area.width - TIGHT * scale) / 2.0;

                ledges.extend([ledge(0.0, each), ledge(each + TIGHT * scale, each)]);
            }
            _ => ledges.push(ledge(0.0, area.width)),
        }
    }

    scene::note(output, "desktop", ledges);
}

/// Widgets with something in them that keeps moving. The desktop is one window as large as the
/// screen, and all of it is drawn again for every step, so these get small windows instead.
fn moves(kind: WidgetKind) -> bool {
    matches!(kind, WidgetKind::Resources | WidgetKind::Media | WidgetKind::Weather)
}

/// How much room the desktop has on each monitor, for the windows that lie on top of it.
#[derive(Default)]
pub struct Room(HashMap<String, (f32, f32)>);

impl Service for Room {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// What the player card has to show. The player itself changes many times a minute, and the whole
/// desktop would be drawn again each time if it asked that directly how large the card is.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Song {
    #[default]
    None,
    Plain,
    Lyrics,
}

impl Service for Song {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let news = Watch::new([TypeId::of::<Media>(), TypeId::of::<Track>()]);

        loop {
            let now = match () {
                () if Media::read().title().is_empty() => Song::None,
                () if Track::read().lyrics.is_empty() => Song::Plain,
                () => Song::Lyrics,
            };

            if *Self::read() != now {
                *Self::write() = now;
            }

            news.wait(None);
        }
    }
}

/// The room shrinks once for each bar, dock and frame that opens, so only a size that stays counts;
/// the widgets would jump around for every step otherwise.
fn remember_room(output: &str, size: (f32, f32)) {
    const REST: Duration = Duration::from_millis(150);

    static LATEST: LazyLock<Mutex<HashMap<String, (f32, f32)>>> = LazyLock::new(Mutex::default);

    // read either way, a later change to the room has to reach this window
    let known = Room::read().0.get(output) == Some(&size);

    let output = String::from(output);

    let before = LATEST.lock().unwrap_or_else(PoisonError::into_inner).insert(output.clone(), size);

    if known || before == Some(size) {
        return;
    }

    // a view may not write to a service while it is being drawn
    std::thread::spawn(move || {
        std::thread::sleep(REST);

        let latest = LATEST.lock().unwrap_or_else(PoisonError::into_inner).get(&output) == Some(&size);

        if latest {
            Room::write().0.insert(output, size);
        }
    });
}

/// A widget where it ends up, and at what scale.
#[derive(Clone, Copy)]
struct Placed {
    kind: WidgetKind,
    area: Area,
    scale: f32,
}

fn areas(config: &Config, screen: (f32, f32), editing: bool) -> Vec<Placed> {
    let shown = config.widgets.iter().filter(|placement| placement.shown);

    let mut wanted: Vec<_> = shown.filter_map(|placement| Some((*placement, size_of(placement, config, editing)?))).collect();

    // the ones closest to a corner keep their place, and what is stacked on them makes room
    wanted.sort_by(|(one, _), (other, _)| (one.x + one.y).total_cmp(&(other.x + other.y)));

    pack(&wanted, screen)
}

/// Gives every widget its place. A layout made for a large screen may not fit a small one, and then
/// all of them get smaller until it does.
fn pack(wanted: &[(Placement, (f32, f32))], screen: (f32, f32)) -> Vec<Placed> {
    let mut placed: Vec<Placed> = Vec::new();

    for shrink in [1.0, 0.9, 0.8, 0.7, 0.6, 0.5] {
        let mut all_fit = true;

        placed.clear();

        for (placement, (width, height)) in wanted {
            let scale = placement.scale * shrink;

            let wish = wish(placement, (width * scale, height * scale), screen);

            let area = arrange(wish, screen, &placed);

            all_fit &= area.is_some();

            placed.push(Placed { kind: placement.kind, area: area.unwrap_or(wish), scale });
        }

        if all_fit {
            break;
        }
    }

    placed
}

pub fn load(monitor: &Monitor) -> LayerWindow {
    alone(monitor, WidgetKind::Resources, "amend4-system")
}

pub fn player(monitor: &Monitor) -> LayerWindow {
    alone(monitor, WidgetKind::Media, "amend4-player")
}

pub fn forecast(monitor: &Monitor) -> LayerWindow {
    alone(monitor, WidgetKind::Weather, "amend4-weather")
}

/// A widget in a window of its own, in the place the desktop has for it.
fn alone(monitor: &Monitor, kind: WidgetKind, namespace: &'static str) -> LayerWindow {
    let settings = Settings::read();

    let screen = Room::read().0.get(&monitor.name).copied();

    let placed = screen.and_then(|screen| {
        let areas = areas(&settings.config, screen, false);

        areas.into_iter().find(|placed| placed.kind == kind).map(|placed| (placed, screen))
    });

    let name = format!("{} {kind:?}", monitor.name);

    let id = format!("alone {name}");

    let editing = Editing::read();

    if editing.active {
        ui::motion::put(&id, if placed.is_some() { 1.0 } else { 0.0 });

        if !editing.hands_over() || drawn(&monitor.name) {
            note_drawn(&name, false);

            LAST.with_borrow_mut(|last| last.remove(&name));

            return super::away(namespace, Layer::Bottom);
        }
    }

    if editing.hands_over() {
        ui::motion::once_more();
    }

    // the last place is kept for as long as it takes to fade away there
    let here = ui::motion::glide_from(id, 0.0, if placed.is_some() { 1.0 } else { 0.0 }, QUICK);

    let placed = LAST.with_borrow_mut(|last| match placed {
        Some(now) => {
            last.insert(name.clone(), now);

            Some(now)
        }
        None if here <= 0.0 => last.remove(&name).and(None),
        None => last.get(&name).copied(),
    });

    let Some((Placed { area, scale, .. }, screen)) = placed else {
        return super::away(namespace, Layer::Bottom);
    };

    let area = travelling(&monitor.name, kind, area, STEADY);

    // it was one pixel small until now, and that is what still is on the screen
    if window_size().0 >= area.width - 1.0 {
        note_drawn(&name, true);
    }

    let c = Theme::of_widget(kind);

    let config = &settings.config;

    let moving = config.waves && (config.waves_covered || in_sight(&monitor.name));

    LayerWindow::new()
        .width(area.width)
        .height(area.height)
        .anchor_vertical(Vertical::Top)
        .anchor_horizontal(Horizontal::Left)
        .margin(Margin { top: area.y as i32, right: 0, bottom: 0, left: area.x as i32 })
        .layer(Layer::Bottom)
        .space(Zone::Respect)
        .namespace(namespace)
        .child(build(&c, kind, scale, area, monitor, screen, moving).opacity(here))
}

thread_local! {
    static LAST: RefCell<HashMap<String, (Placed, (f32, f32))>> = RefCell::default();
}

/// A widget on its way to another place, in this many milliseconds.
fn travelling(output: &str, kind: WidgetKind, area: Area, time: u64) -> Area {
    let part = |name: &str, value: f32, moves: bool| {
        let id = format!("desk {output} {kind:?} {name}");

        if time == 0 || !moves {
            ui::motion::put(&id, value);

            return value;
        }

        ui::motion::glide(id, value, time)
    };

    // these can be drawn at any size, the others would run over their edges on the way
    let (wide, tall) = (kind == WidgetKind::Clock, matches!(kind, WidgetKind::Clock | WidgetKind::Media));

    Area {
        x: part("x", area.x, true).round(),
        y: part("y", area.y, true).round(),
        width: part("width", area.width, wide),
        height: part("height", area.height, tall),
    }
}

/// Whether the desktop can be seen, or windows lie on it. Nothing on it moves behind their backs.
pub fn in_sight(output: &str) -> bool {
    let mut here = workspaces::list().into_iter().filter(|workspace| workspace.active && workspace.is_on(output)).peekable();

    here.peek().is_none() || here.any(|workspace| workspace.windows == 0)
}

/// The empty desktop.
pub fn ground(output: &str) -> Rectangle {
    let output = String::from(output);

    Rectangle::new().width(Parent).height(Parent).on_click(move |button| {
        if button == Button::Right {
            Panels::show_here(Panel::DesktopMenu, &output);
        }
    })
}

/// Where a widget was put, as far as that is still on the screen.
fn wish(placement: &Placement, (width, height): (f32, f32), screen: (f32, f32)) -> Area {
    let left = matches!(placement.anchor, Anchor::TopLeft | Anchor::BottomLeft);
    let top = matches!(placement.anchor, Anchor::TopLeft | Anchor::TopRight);

    let x = if left { placement.x } else { screen.0 - placement.x - width };
    let y = if top { placement.y } else { screen.1 - placement.y - height };

    Area {
        x: x.clamp(0.0, (screen.0 - width).max(0.0)),
        y: y.clamp(0.0, (screen.1 - height - GAP).max(0.0)),
        width,
        height,
    }
}

/// The free place closest to the one that was wished for, next to the widgets before it or to the
/// edges of the screen. None when there is no room left.
fn arrange(wish: Area, screen: (f32, f32), before: &[Placed]) -> Option<Area> {
    if before.iter().all(|other| !wish.touches(other.area)) {
        return Some(wish);
    }

    let mut columns = vec![wish.x, GAP, screen.0 - wish.width - GAP];
    let mut rows = vec![wish.y, GAP, screen.1 - wish.height - GAP];

    for Placed { area: other, .. } in before {
        columns.extend([other.x, other.x + other.width + GAP, other.x - wish.width - GAP]);
        rows.extend([other.y, other.y + other.height + GAP, other.y - wish.height - GAP]);
    }

    let far = |area: &Area| (area.x - wish.x).abs() + (area.y - wish.y).abs();

    let is_free = |area: &Area| {
        let inside = area.x >= 0.0
            && area.y >= 0.0
            && area.x + area.width <= screen.0
            && area.y + area.height <= screen.1;

        // a little air around it, but less than the full gap, which would not survive rounding
        let around = Area {
            x: area.x - GAP / 2.0,
            y: area.y - GAP / 2.0,
            width: area.width + GAP,
            height: area.height + GAP,
        };

        inside && before.iter().all(|other| !around.touches(other.area))
    };

    columns
        .iter()
        .flat_map(|&x| rows.iter().map(move |&y| Area { x, y, ..wish }))
        .filter(is_free)
        .min_by(|one, other| far(one).total_cmp(&far(other)))
}

fn landing(c: &Scheme, held: Option<Area>) -> Rectangle {
    let Some(area) = held else {
        return Rectangle::new().width(1.0).height(1.0).radius(28.0).fill(Color::TRANSPARENT).border(2.0, Color::TRANSPARENT).translate(0.0, 0.0);
    };

    let x = ui::motion::glide("landing x", area.x, QUICK);
    let y = ui::motion::glide("landing y", area.y, QUICK);

    Rectangle::new().width(area.width).height(area.height).radius(28.0).fill(alpha(c.primary, 0.16)).border(2.0, alpha(c.primary, 0.6)).translate(x, y)
}

/// How far what is held reaches to every side.
const FAR: f32 = 10_000.0;

/// Something to take hold of, and how much further than its place it begins.
fn hold(content: Rectangle, (x, y, width, height): (f32, f32, f32, f32), held: bool) -> (Rectangle, f32) {
    let far = if held { FAR } else { 0.0 };

    let place = Rectangle::new().width(width + far * 2.0).height(height + far * 2.0).translate(x - far, y - far).cursor(Grab);

    (place.child(Stack::new(children![ui::at(far, far, content)])), far)
}

fn handle(kind: WidgetKind, area: Area, others: Vec<Area>, screen: (f32, f32), step: Option<f32>, held: bool) -> Rectangle {
    let content = Rectangle::new().width(area.width).height(area.height);

    let (place, far) = hold(content, (0.0, 0.0, area.width, area.height), held);

    place
        .on_drag(move |point| {
            let point = Point { x: point.x - far, y: point.y - far };

            DRAG.with_borrow_mut(|drag| {
                let grab = match drag {
                    Some(drag) if drag.kind == kind => drag.grab,
                    _ => {
                        ui::motion::put("landing x", area.x);
                        ui::motion::put("landing y", area.y);

                        (point.x, point.y)
                    }
                };

                let free = (area.x + point.x - grab.0, area.y + point.y - grab.1);

                let moved = Area { x: free.0, y: free.1, ..area };

                *drag = Some(Drag { kind, grab, at: snap(moved, &others, screen, step), free });
            });
        })
        .on_click(move |_| {
            let Some(drag) = DRAG.take() else {
                return;
            };

            let area = Area { x: drag.at.0, y: drag.at.1, ..area };

            Settings::change(|config| {
                for placement in config.widgets.iter_mut().filter(|placement| placement.kind == kind) {
                    *placement = anchored(*placement, area, screen);
                }
            });
        })
}

/// Whether a widget can be pulled to another shape.
fn stretches(kind: WidgetKind, config: &Config) -> bool {
    kind == WidgetKind::Clock && config.clock.look != ClockLook::Font
}

/// The same corner stays where it is.
fn pulled(area: Area, (width, height): (f32, f32), anchor: Anchor) -> Area {
    let left = matches!(anchor, Anchor::TopLeft | Anchor::BottomLeft);
    let top = matches!(anchor, Anchor::TopLeft | Anchor::TopRight);

    Area {
        x: if left { area.x } else { area.x + area.width - width },
        y: if top { area.y } else { area.y + area.height - height },
        width,
        height,
    }
}

/// The corner a widget is pulled by, across from the one it is held at.
fn corner(c: &Scheme, kind: WidgetKind, area: Area, anchor: Anchor, scale: f32, screen: (f32, f32), config: &Config, held: bool) -> Rectangle {
    const SIZE: f32 = 32.0;

    let left = matches!(anchor, Anchor::TopLeft | Anchor::BottomLeft);
    let top = matches!(anchor, Anchor::TopLeft | Anchor::TopRight);

    let step = config.widget_grid.on.then_some(config.widget_grid.step);

    let square = config.clock.look == ClockLook::Hands;
    let below = if config.clock.date { DATE * scale } else { 0.0 };

    let x = if left { area.width - SIZE / 2.0 } else { -SIZE / 2.0 };
    let y = if top { area.height - SIZE / 2.0 } else { -SIZE / 2.0 };

    // arrows along the way it goes
    let turn = if left == top { 90.0 } else { 0.0 };

    let sign = Rectangle::new()
        .width(SIZE)
        .height(SIZE)
        .radius(Full)
        .fill(c.primary)
        .align_child(Center, Center)
        .child(ui::boxed(18.0, 18.0, icon(icons::OPEN_IN_FULL, 18.0, c.on_primary)).rotate(turn));

    let (place, far) = hold(sign, (x, y, SIZE, SIZE), held);

    place
        .on_drag(move |point| {
            let point = Point { x: point.x - far, y: point.y - far };

            PULL.with_borrow_mut(|pull| {
                let grab = match pull {
                    Some(pull) if pull.kind == kind => pull.grab,
                    _ => (point.x, point.y),
                };

                // the side that is pulled goes from line to line
                let side = |start: f32, size: f32, by: f32, forward: bool, length: f32| {
                    let at = if forward { start + size + by } else { start + by };

                    let at = step.map_or(at, |step| closest(at, &lines(length, step)).unwrap_or(at));

                    if forward { at - start } else { start + size - at }
                };

                let mut width = side(area.x, area.width, point.x - grab.0, left, screen.0).clamp(120.0 * scale, 1600.0);
                let mut height = (side(area.y, area.height, point.y - grab.1, top, screen.1) - below).clamp(70.0 * scale, 1200.0);

                if square {
                    (width, height) = (width.max(height), width.max(height));
                }

                *pull = Some(Pull { kind, grab, size: (width, height + below) });
            });
        })
        .on_click(move |_| {
            let Some(pull) = PULL.take() else {
                return;
            };

            let size = ((pull.size.0 / scale).round(), ((pull.size.1 - below) / scale).round());

            Settings::change(|config| {
                for placement in config.widgets.iter_mut().filter(|placement| placement.kind == kind) {
                    placement.size = Some(size);
                }
            });
        })
}

fn closest(value: f32, lines: &[f32]) -> Option<f32> {
    lines.iter().copied().min_by(|first, second| (first - value).abs().total_cmp(&(second - value).abs()))
}

/// Lines a dragged widget up with the edges of the screen and of the other widgets, or else with
/// the grid, by whichever of its sides is closer to a line.
fn snap(area: Area, others: &[Area], screen: (f32, f32), step: Option<f32>) -> (f32, f32) {
    let mut columns = vec![EDGE, screen.0 - area.width - EDGE, (screen.0 - area.width) / 2.0];
    let mut rows = vec![EDGE, screen.1 - area.height - EDGE, (screen.1 - area.height) / 2.0];

    for other in others {
        columns.extend([
            other.x,
            other.x + other.width - area.width,
            other.x + other.width + GAP,
            other.x - area.width - GAP,
        ]);

        rows.extend([
            other.y,
            other.y + other.height - area.height,
            other.y + other.height + GAP,
            other.y - area.height - GAP,
        ]);
    }

    let nearest = |value: f32, near: &[f32], size: f32, length: f32| {
        let most = (length - size).max(0.0);

        let found = closest(value, near).filter(|line| (line - value).abs() < REACH).or_else(|| {
            let lines = lines(length, step?);

            let starts: Vec<f32> = lines.iter().flat_map(|line| [*line, line - size]).filter(|start| (0.0..=most).contains(start)).collect();

            closest(value, &starts)
        });

        found.unwrap_or(value).clamp(0.0, most)
    };

    (nearest(area.x, &columns, area.width, screen.0), nearest(area.y, &rows, area.height, screen.1))
}

/// Remembers a place as a distance from the corner it is closest to.
fn anchored(placement: Placement, area: Area, screen: (f32, f32)) -> Placement {
    let left = area.x + area.width / 2.0 < screen.0 / 2.0;
    let top = area.y + area.height / 2.0 < screen.1 / 2.0;

    Placement {
        anchor: match (top, left) {
            (true, true) => Anchor::TopLeft,
            (true, false) => Anchor::TopRight,
            (false, true) => Anchor::BottomLeft,
            (false, false) => Anchor::BottomRight,
        },
        x: (if left { area.x } else { screen.0 - area.x - area.width }).round(),
        y: (if top { area.y } else { screen.1 - area.y - area.height }).round(),
        ..placement
    }
}

pub fn name_of(kind: WidgetKind) -> &'static str {
    match kind {
        WidgetKind::Clock => t("Clock", "Часы"),
        WidgetKind::Media => t("Player", "Плеер"),
        WidgetKind::Weather => t("Weather", "Погода"),
        WidgetKind::Calendar => t("Calendar", "Календарь"),
        WidgetKind::Resources => t("System", "Система"),
        WidgetKind::Todo => t("To-do", "Дела"),
        WidgetKind::Plugin(name) => keep(&plugins::item_name(name)),
    }
}

/// Whether there is such a widget. The plugin it is from may be off.
pub fn exists(kind: WidgetKind) -> bool {
    match kind {
        WidgetKind::Plugin(name) => Plugins::read().item(name).is_some_and(|item| item.desktop),
        _ => true,
    }
}

/// Makes a widget light or dark, or all of them. No mode means they go along with the theme.
pub fn set_mode(kind: Option<WidgetKind>, mode: Option<Mode>) {
    Settings::change(|config| {
        for placement in config.widgets.iter_mut().filter(|placement| kind.is_none_or(|kind| placement.kind == kind)) {
            placement.mode = mode;
        }
    });
}

/// The mode a widget has of its own.
pub fn mode_of(config: &Config, kind: WidgetKind) -> Option<Mode> {
    config.widgets.iter().find(|placement| placement.kind == kind)?.mode
}

pub fn toggle_widget(kind: WidgetKind) {
    Settings::change(|config| {
        for placement in config.widgets.iter_mut().filter(|placement| placement.kind == kind) {
            placement.shown = !placement.shown;
        }
    });
}

/// Which widgets there are, the grid, and the way out, as two bars on one.
fn toolbar(c: &Scheme, widgets: &[Placement], lined: bool, width: f32, amount: f32) -> Rectangle {
    const PAD: f32 = 8.0;

    let quiet = (surface::inner(c.surface_container_highest), c.on_surface);
    let tonal = (c.secondary_container, c.on_secondary_container);

    let kinds: Vec<&Placement> = widgets.iter().filter(|placement| exists(placement.kind)).collect();

    let count = kinds.len();

    let shown = kinds.into_iter().enumerate().map(|(index, placement)| {
        let (kind, on) = (placement.kind, placement.shown);

        let name = format!("widget {}", name_of(kind));
        let symbol = if on { icons::CHECK } else { icons::ADD };

        let button = tool(&name, Some(symbol), name_of(kind), if on { tonal } else { quiet });

        Box::new(tap(ui::chosen_round(&name, button, (index == 0, index + 1 == count), on, ui::BUTTON), &name, move || toggle_widget(kind))) as Box<dyn Widget>
    });

    let grid = tool("widgets grid", Some(if lined { icons::GRID_ON } else { icons::GRID_OFF }), "", if lined { tonal } else { quiet });

    let grid = tap(ui::chosen_round("widgets grid", grid, (true, false), lined, ui::BUTTON), "widgets grid", || {
        Settings::change(|config| config.widget_grid.on = !config.widget_grid.on);
    });

    let reset = tool("widgets reset", None, t("Reset", "Сбросить"), quiet);

    let reset = tap(ui::chosen_round("widgets reset", reset, (false, false), false, ui::BUTTON), "widgets reset", || {
        Settings::change(|config| {
            // those of the plugins go back to where they came up
            let brought = config.widgets.iter().filter(|placement| matches!(placement.kind, WidgetKind::Plugin(_)));

            let brought: Vec<Placement> =
                brought.map(|placement| Placement { shown: true, anchor: Anchor::TopLeft, x: 24.0, y: 24.0, scale: 1.0, ..*placement }).collect();

            config.widgets = default_widgets();
            config.widgets.extend(brought);
        });
    });

    let done = tool("widgets done", None, t("Done", "Готово"), (c.primary, c.on_primary));
    let done = tap(ui::chosen_round("widgets done", done, (false, true), false, ui::BUTTON), "widgets done", || set_editing(false));

    let row = Row::new(children![Row::new(shown.collect()).gap(ui::ROW_GAP), Row::new(children![grid, reset, done]).gap(ui::ROW_GAP)]).gap(ui::APART);

    let size = ui::width_of(&row) + PAD * 2.0;

    Rectangle::new()
        .width(size)
        .height(ui::BUTTON + PAD * 2.0)
        .radius(ui::corner() + PAD)
        .fill(c.surface_container)
        .opacity(amount)
        .translate((width - size) / 2.0, 24.0 - 16.0 * (1.0 - amount))
        .align_child(Center, Center)
        .on_click(|_| {})
        .child(row)
}

/// A button of that bar, before it gets its corners.
fn tool(id: &str, symbol: Option<&str>, label: &str, (fill, ink): (Color, Color)) -> Rectangle {
    let mut row: Items = Vec::new();

    row.extend(symbol.map(|symbol| Box::new(icon(symbol, 20.0, ink)) as Box<dyn Widget>));

    if !label.is_empty() {
        row.push(Box::new(strong(label, BODY, ink)));
    }

    let row = Row::new(row).gap(8.0).align(Center);

    let wide = ui::width_of(&row) + if label.is_empty() { 24.0 } else { 32.0 };

    Rectangle::new().width(wide).height(ui::BUTTON).fill(ui::lit(id, fill, ink)).align_child(Center, Center).child(row)
}

/// Makes a widget smaller or larger, hides it, or changes how it draws. Lies over the widget while
/// the desktop is being arranged.
fn controls(c: &Scheme, kind: WidgetKind, (width, height): (f32, f32), anchor: Anchor, config: &Config) -> Rectangle {
    const SIZE: f32 = 36.0;

    let resize = move |step: f32| {
        Settings::change(|config| {
            for placement in config.widgets.iter_mut().filter(|placement| placement.kind == kind) {
                placement.scale = ((placement.scale + step) * 10.0).round().clamp(6.0, 16.0) / 10.0;
            }
        });
    };

    let id = |name: &str| format!("arrange {kind:?} {name}");

    let button = |name: &str, symbol: &str| (id(name), String::from(symbol));

    let mut row: Items = Vec::new();

    let mut add = |(id, symbol): (String, String), action: Box<dyn Fn()>| {
        row.push(Box::new(ui::icon_button(c, &id, &symbol, SIZE, Look::Plain, action)));
    };

    add(button("smaller", icons::REMOVE), Box::new(move || resize(-0.1)));
    add(button("larger", icons::ADD), Box::new(move || resize(0.1)));

    if kind == WidgetKind::Resources {
        let (symbol, next) = match config.load_style {
            LoadStyle::Card => (icons::DATA_USAGE, LoadStyle::Rings),
            LoadStyle::Rings => (icons::WATER_DROP, LoadStyle::Liquid),
            LoadStyle::Liquid => (icons::DASHBOARD_CUSTOMIZE, LoadStyle::Card),
        };

        add(button("style", symbol), Box::new(move || Settings::change(|config| config.load_style = next)));
    }

    if kind == WidgetKind::Clock {
        let next = match config.clock.look {
            ClockLook::Font => ClockLook::Stretch,
            ClockLook::Stretch => ClockLook::Stacked,
            ClockLook::Stacked => ClockLook::Hands,
            ClockLook::Hands => ClockLook::Font,
        };

        add(button("look", icons::STYLE), Box::new(move || set_clock(next)));
    }

    let (symbol, other) = match mode_of(config, kind).unwrap_or(config.theme.mode) {
        Mode::Light => (icons::DARK_MODE, Mode::Dark),
        Mode::Dark => (icons::LIGHT_MODE, Mode::Light),
    };

    // back to the mode of the theme is back to following it
    let wanted = (other != config.theme.mode).then_some(other);

    add(button("mode", symbol), Box::new(move || set_mode(Some(kind), wanted)));

    add(button("hide", icons::CLOSE), Box::new(move || toggle_widget(kind)));

    let whole = row.len() as f32 * SIZE + 8.0;

    // in the corner the widget is held by, which stays put when the size changes, so a second
    // click lands on the same button
    let left = matches!(anchor, Anchor::TopLeft | Anchor::BottomLeft);
    let top = matches!(anchor, Anchor::TopLeft | Anchor::TopRight);

    let x = if left { 10.0 } else { width - whole - 10.0 };
    let y = if top { 10.0 } else { height - SIZE - 8.0 - 10.0 };

    Rectangle::new()
        .width(whole)
        .height(SIZE + 8.0)
        .radius(ui::tile_corner(SIZE) + 4.0)
        .fill(c.surface_container_highest)
        .align_child(Center, Center)
        .translate(x, y)
        .on_click(|_| {})
        .child(Row::new(row))
}

/// The size a widget has at its usual scale, or None when it has nothing to show.
fn size_of(placement: &Placement, config: &Config, editing: bool) -> Option<(f32, f32)> {
    match placement.kind {
        WidgetKind::Clock => {
            let (width, height) = clock_size(placement, config);

            Some((width, height + if config.clock.date { DATE } else { 0.0 }))
        }
        WidgetKind::Weather if Weather::read().forecast.is_none() => Some((PILL, 64.0)),
        WidgetKind::Weather => Some((COLUMN, WEATHER)),
        WidgetKind::Calendar => Some((COLUMN, calendar::HEIGHT + CARD * 2.0)),
        WidgetKind::Resources => Some((COLUMN, TILES)),
        WidgetKind::Todo => Some((COLUMN, 300.0)),
        WidgetKind::Plugin(name) => plugins::widget_height(&Theme::colors(), name),
        WidgetKind::Media => match *Song::read() {
            Song::None => editing.then_some((media::WIDTH, media::SHORT)),
            Song::Plain => Some((media::WIDTH, media::SHORT)),
            Song::Lyrics => Some((media::WIDTH, media::SHORT + media::SOME)),
        },
    }
}

/// Where the desktop begins on its monitor, after the bar and the frame.
fn origin() -> (f32, f32) {
    let around = super::bar::around();

    (around.left, around.top)
}

fn build(
    c: &Scheme,
    kind: WidgetKind,
    scale: f32,
    area: Area,
    monitor: &Monitor,
    screen: (f32, f32),
    moving: bool,
) -> Rectangle {
    if kind == WidgetKind::Clock {
        return fitted(clock(c, area, scale, screen), scale);
    }

    let (left, top) = origin();

    let size = (area.width / scale, area.height / scale);

    // everything inside is laid out at the usual size and scaled as a whole, the wallpaper with it
    let spot = Spot {
        x: (left + area.x) / scale,
        y: (top + area.y) / scale,
        screen: (monitor.width as f32 / scale, monitor.height as f32 / scale),
    };

    let body = match kind {
        WidgetKind::Resources => return fitted(system(c, size, spot, moving), scale),
        WidgetKind::Weather => weather(c, size, moving),
        WidgetKind::Calendar => card(c, size.0, size.1).padding(CARD).child(calendar::month(c, "desk", size.0 - CARD * 2.0, show_day)),
        WidgetKind::Media => media::card(c, "desk", size, media::Lines::Some, moving, CARD),
        WidgetKind::Plugin(name) => {
            let inside = Rectangle::new().width(size.0).height(size.1).align_child(Center, Center);

            card(c, size.0, size.1).child(inside.child(Row::new(plugins::widget(c, name, size.0).into_iter().collect())))
        }
        WidgetKind::Todo | WidgetKind::Clock => todo(c, size.0, size.1),
    };

    fitted(mounted(c, body, spot, 28.0, false), scale)
}

/// Scaled around its top left corner, where amane does it around the middle.
fn fitted(body: Rectangle, scale: f32) -> Rectangle {
    if (scale - 1.0).abs() < 0.001 {
        return body;
    }

    let (width, height) = (ui::width_of(&body), ui::height_of(&body));

    let body = body.scale(scale).translate(width * (scale - 1.0) / 2.0, height * (scale - 1.0) / 2.0);

    Rectangle::new().width(width * scale).height(height * scale).child(body)
}

fn card(c: &Scheme, width: f32, height: f32) -> Rectangle {
    Rectangle::new().width(width).height(height).radius(28.0).fill(surface::paint(c, c.surface_container))
}

/// Opens the calendar at a day clicked on the desktop.
fn show_day(day: chrono::NaiveDate) {
    Panels::show(Panel::Calendar, &crate::state::focused_output());

    calendar::pick(day);
}

fn clock(c: &Scheme, area: Area, scale: f32, screen: (f32, f32)) -> Rectangle {
    let clock = Clock::read();

    let (width, height) = (area.width / scale, area.height / scale);

    let under = Theme::read().brightness_in(
        (area.x / screen.0, (area.x + area.width) / screen.0),
        (area.y / screen.1, (area.y + area.height) / screen.1),
    );

    let light_theme = luminance(c.surface) > 0.5;

    let ink = (mix(c.on_surface, c.primary, 0.35), c.primary);
    let pale = (mix(c.surface, c.primary, 0.12), c.primary_container);

    // the clock lies on the wallpaper itself, so that decides between light and dark digits
    // a scene has the tones of the theme
    let on_light = match under.filter(|_| Backdrop::read().is_picture()) {
        Some(under) => under > 0.3,
        None => luminance(Theme::colors().surface) > 0.5,
    };

    let (ink, accent) = match mode_of(&Settings::read().config, WidgetKind::Clock) {
        // one that was chosen is what the digits themselves are, whatever they lie on
        Some(_) => pale,
        None if on_light == light_theme => ink,
        None => pale,
    };

    let face = Settings::read().config.clock.clone();

    let tall = height - if face.date { DATE } else { 0.0 };

    let digits = dial(c, "clock", &face, (width, tall), (ink, accent), 1.0);

    if !face.date {
        return Rectangle::new().width(width).height(height).child(Stack::new(children![digits]));
    }

    let date = text(clock.long_date(), 20.0, c.on_surface).weight(Weight::Bold);

    let date_width = ui::width_of(&date);

    // thin letters get lost on a busy picture, whatever their colour
    let date = Rectangle::new()
        .width(date_width + 32.0)
        .height(40.0)
        .radius(Full)
        .fill(surface::paint(c, c.surface_container))
        .align_child(Center, Center)
        .child(date);

    Rectangle::new().width(width).height(height).child(Stack::new(children![
        digits,
        // under the middle of what stands in the middle
        date.translate(if face.look == ClockLook::Font { 0.0 } else { (width - date_width - 32.0) / 2.0 }, height - 40.0),
    ]))
}

/// The height the digits of the font are drawn for.
pub const FONT: f32 = 106.0;

/// The time in one of its looks, without the date. `id` tells the clocks of different windows apart.
///
/// `shrunk` is how small all of it is made afterwards, 1 for not at all.
pub fn dial(
    c: &Scheme,
    id: &str,
    face: &ClockFace,
    (width, tall): (f32, f32),
    (ink, accent): (Color, Color),
    shrunk: f32,
) -> Rectangle {
    let clock = Clock::read();

    let time = clock.time();

    let two = two_colors(&face.gradient, if accent == c.primary { (c.primary, c.tertiary) } else { (c.primary_container, c.tertiary_container) });

    let zoom = tall / FONT;

    let digits = |ink: Color| -> Rectangle { match face.look {
        ClockLook::Font => {
            let digits = text(time.as_str(), 134.0 * zoom, if two.is_some() { ink } else { alpha(ink, 0.9) }).font("Amend4 Clock");

            // the digits have a little air of their own, but for a one, whose flag stands out
            let left = if time.starts_with('1') { 3.0 } else { -5.0 };

            Rectangle::new().width(ui::width_of(&digits)).height(134.0 * zoom).translate(left * zoom, -22.0 * zoom).child(digits)
        }
        ClockLook::Stretch => digits::row(id, &time, (width, tall), face.weight, ink),
        ClockLook::Stacked => {
            let (hours, minutes) = time.split_once(':').unwrap_or((&time, ""));

            const APART: f32 = 16.0;

            let row = (tall - APART) / 2.0;

            let second = if two.is_some() { ink } else { mix(ink, accent, 0.75) };

            Rectangle::new().width(width).height(tall).child(Stack::new(children![
                digits::row(&format!("{id} hours"), &format!("{hours:0>2}"), (width, row), face.weight, ink),
                digits::row(&format!("{id} minutes"), minutes, (width, row), face.weight, second).translate(0.0, row + APART),
            ]))
        }
        ClockLook::Hands => {
            let c = Scheme { primary_container: if two.is_some() { ink } else { c.primary_container }, ..c.clone() };

            hands(&c, &clock, width.min(tall))
        }
    } };

    match two {
        Some(colors) => {
            // the digits of the font end a little below their place
            let below = if face.look == ClockLook::Font { 8.0 * zoom } else { 0.0 };

            blended((width, tall + below), colors, face.across, (1.0 / shrunk).ceil(), digits)
        }
        None => digits(ink),
    }
}

/// How wide the digits of the font are at this height.
pub fn dial_width(time: &str, tall: f32) -> f32 {
    ui::width_of(&text(time, 134.0 * tall / FONT, Color::BLACK).font("Amend4 Clock"))
}

/// The two colours of a gradient as the settings have them.
pub fn two_colors(gradient: &str, theme: (Color, Color)) -> Option<(Color, Color)> {
    if gradient == "theme" {
        return Some(theme);
    }

    let mut colors = gradient.split([' ', ',']).filter(|word| !word.is_empty()).map(parse_hex);

    Some((colors.next()??, colors.next()??))
}

/// Draws something in two colours that run into each other. Letters and lines take one colour
/// only, so it is drawn in strips that are too narrow to be seen as such.
///
/// The strips lie `over` each other a little, at least a pixel of the screen. A line of what is behind
/// them would shine through otherwise.
fn blended(
    (width, height): (f32, f32),
    (first, second): (Color, Color),
    across: bool,
    over: f32,
    draw: impl Fn(Color) -> Rectangle,
) -> Rectangle {
    const MOST: f32 = 64.0;

    let long = if across { width } else { height };

    let count = (long / 3.0).clamp(4.0, MOST).floor();

    let edge = |index: f32| (long * index / count).round();

    let strips = (0..count as u32).map(|index| {
        let index = index as f32;

        let (from, to) = (edge(index), (edge(index + 1.0) + over).min(long));

        let ink = mix(first, second, index / (count - 1.0));

        let (size, at) = if across { ((to - from, height), (from, 0.0)) } else { ((width, to - from), (0.0, from)) };

        Box::new(
            Rectangle::new()
                .width(size.0)
                .height(size.1)
                .clip()
                .translate(at.0, at.1)
                .child(Rectangle::new().width(width).height(height).translate(-at.0, -at.1).child(draw(ink))),
        ) as Box<dyn Widget>
    });

    Rectangle::new().width(width).height(height).child(Stack::new(strips.collect()))
}

/// The room for the date under the digits.
const DATE: f32 = 52.0;

/// The size of the clock without the date.
fn clock_size(placement: &Placement, config: &Config) -> (f32, f32) {
    match (config.clock.look, placement.size) {
        (ClockLook::Font, _) => (420.0, 106.0),
        (_, Some((width, height))) => (width.clamp(120.0, 1600.0), height.clamp(70.0, 1200.0)),
        (ClockLook::Stretch, None) => (400.0, 180.0),
        (ClockLook::Stacked, None) => (230.0, 300.0),
        (ClockLook::Hands, None) => (240.0, 240.0),
    }
}

/// Two hands on a cookie.
fn hands(c: &Scheme, clock: &Clock, size: f32) -> Rectangle {
    face(c, (clock.now.hour() as f32, clock.now.minute() as f32), size)
}

/// A dial with two hands.
pub fn face(c: &Scheme, (hour, minute): (f32, f32), size: f32) -> Rectangle {
    let middle = size / 2.0;

    let hand = |turns: f32, from: f32, to: f32, stroke: f32, color: amane::Color| {
        let (sin, cos) = (turns * std::f32::consts::TAU).sin_cos();

        let point = |far: f32| (middle + sin * far * middle, middle - cos * far * middle);

        let (start, end) = (point(from), point(to));

        Path::new().move_to(start.0, start.1).line_to(end.0, end.1).cap(Cap::Round).stroke(stroke * size, color)
    };

    let turned = hour + minute / 60.0;

    let drawing = amane::Canvas::new().width(size).height(size).shapes(amane::shapes![
        ui::shapes::form_at(ui::shapes::Form::Cookie(12), (middle, middle), size, 0.0).fill(c.primary_container),
        hand(turned / 12.0, 0.0, 0.42, 0.085, c.on_primary_container),
        hand(turned, 0.0, 0.66, 0.05, c.primary),
        ui::shapes::form_at(ui::shapes::Form::Circle, (middle, middle), size * 0.05, 0.0).fill(c.primary_container),
    ]);

    Rectangle::new().width(size).height(size).child(Stack::new(children![drawing]))
}

fn weather(c: &Scheme, (width, height): (f32, f32), moving: bool) -> Rectangle {
    let weather = Weather::read();

    let inside = width - CARD * 2.0;

    let card = card(c, width, height).padding(CARD);

    let Some(now) = &weather.forecast else {
        let sign: Rectangle = if weather.state == weather::State::Loading {
            ui::boxed(40.0, 40.0, ui::loader(40.0, c.primary))
        } else {
            ui::badge(weather::state_icon(weather.state), ui::shapes::Form::Clover(4), 40.0, c.secondary_container, c.on_secondary_container)
        };

        let words = strong(weather::state_text(weather.state), BODY, c.on_surface);

        let row = Row::new(children![sign, words]).gap(12.0).align(Center);

        return tap(card.align_child(Start, Center).child(row), "desk weather", || {
            Panels::toggle(Panel::Weather, &crate::state::focused_output());
        });
    };

    let mut hours: Items = Vec::new();

    for hour in now.hours.iter().step_by(2).take(6) {
        hours.push(Box::new(
            Column::new(children![
                strong(weather::degrees(hour.temperature), BODY, c.on_surface),
                sky(c, hour.code, hour.day, 26.0),
                text(crate::services::clock::time_text(hour.hour, 0), SMALL, c.on_surface_variant),
            ])
            .gap(4.0)
            .align(Center),
        ));
    }

    let hours = ui::group(c, inside, HOURS, Padding { top: 0.0, right: 14.0, bottom: 0.0, left: 14.0 })
        .align_child(Start, Center)
        .child(Row::new(hours).width(Parent).justify(amane::SpaceBetween));

    let hours = ui::Ends::ALL.below(1, 2).on(hours);

    let body = Column::new(children![weather_panel::current(c, now, inside, ui::Ends::ALL.below(0, 2), moving), hours]).gap(ui::ROW_GAP);

    tap(card.child(body), "desk weather", || Panels::toggle(Panel::Weather, &crate::state::focused_output()))
}

struct Tile {
    symbol: &'static str,
    title: String,
    detail: String,
    /// From 0 to 1.
    level: f32,
    color: amane::Color,
    /// Running out is the problem, not filling up.
    good: bool,
}

impl Tile {
    /// Running out of space and running out of charge are both worth a warning.
    fn alarming(&self) -> bool {
        if self.good { self.level < 0.15 } else { self.level > 0.9 }
    }
}

fn tiles(c: &Scheme) -> [Tile; 4] {
    let stats = Stats::read();
    let battery = held::<Battery>();

    let charging = |charging: bool| String::from(if charging { t("Charging", "Заряжается") } else { "" });

    let last = if let Some(device) = stats.peripherals.first() {
        Tile {
            symbol: icons::BATTERY_FULL,
            title: device.name.clone(),
            detail: charging(device.charging),
            level: f32::from(device.percent) / 100.0,
            color: c.primary,
            good: true,
        }
    } else if battery.present() {
        Tile {
            symbol: ui::battery_icon(battery.percent(), battery.charging()),
            title: String::from(t("Battery", "Батарея")),
            detail: charging(battery.charging()),
            level: f32::from(battery.percent()) / 100.0,
            color: c.primary,
            good: true,
        }
    } else {
        Tile {
            symbol: icons::SWAP_HORIZ,
            title: String::from(t("Swap", "Подкачка")),
            detail: resources::of(stats.swap_used, stats.swap_total),
            level: if stats.swap_total == 0 { 0.0 } else { stats.swap_used as f32 / stats.swap_total as f32 },
            color: c.primary,
            good: false,
        }
    };

    [
        Tile {
            symbol: icons::MEMORY,
            title: String::from(t("CPU", "Процессор")),
            detail: match (stats.temperature, stats.clock) {
                (Some(degrees), _) => format!("{degrees:.0} °C"),
                (None, Some(clock)) => format!("{clock:.1} GHz"),
                _ => String::new(),
            },
            level: stats.cpu,
            color: c.primary,
            good: false,
        },
        Tile {
            symbol: icons::MEMORY_ALT,
            title: String::from(t("Memory", "Память")),
            detail: resources::of(stats.memory_used, stats.memory_total),
            level: stats.memory(),
            color: c.tertiary,
            good: false,
        },
        Tile {
            symbol: icons::HARD_DRIVE,
            title: String::from(t("Disk", "Диск")),
            detail: resources::of(stats.disk_used, stats.disk_total),
            level: stats.disk(),
            color: c.secondary,
            good: false,
        },
        last,
    ]
}

/// The processor with its last minutes, and under it the others as a line each.
fn load_card(c: &Scheme, (width, height): (f32, f32), moving: bool) -> Rectangle {
    const SIDE: f32 = 18.0;
    const HEAD: f32 = 52.0;
    const GRAPH: f32 = 78.0;

    /// The words of a line, and the line under them.
    const WORDS: f32 = 24.0;
    const LINE: f32 = 10.0;

    let inside = width - SIDE * 2.0;

    let [processor, others @ ..] = tiles(c);

    let front = |tile: &Tile| if tile.alarming() { c.error } else { tile.color };

    let number = Row::new(children![
        text(format!("{:.0}", processor.level * 100.0), 44.0, c.on_surface).weight(Weight::SemiBold),
        Rectangle::new().width(20.0).height(24.0).translate(0.0, 7.0).child(strong("%", TITLE, c.on_surface_variant)),
    ])
    .gap(3.0)
    .align(Center);

    let badge = ui::badge(processor.symbol, ui::shapes::Form::Cookie(9), 48.0, c.primary_container, c.on_primary_container);

    let words = ui::fill_width(HEAD).align_child(Start, Center).child(ui::two_lines(c, &processor.title, &processor.detail));

    let head = ui::fill_width(HEAD).child(Row::new(children![badge, words, number]).gap(12.0).align(Center).width(Parent));

    let history: Vec<f32> = Stats::read().cpu_history.iter().copied().collect();

    let color = front(&processor);

    let graph = Rectangle::new()
        .width(inside)
        .height(GRAPH)
        .radius(12.0)
        .clip()
        .fill(surface::inner(c.surface_container_high))
        .child(ui::shapes::graph(&history, inside, GRAPH, color, alpha(color, 0.22)));

    let mut lines: Items = Vec::new();

    for tile in &others {
        let level = ui::motion::level(format!("load card {}", tile.title), tile.level.clamp(0.0, 1.0), if moving { 900 } else { 0 }, inside);

        let share = strong(format!("{:.0}%", tile.level * 100.0), BODY, if tile.alarming() { c.error } else { c.on_surface });

        let words = Row::new(children![
            icon(tile.symbol, 20.0, c.on_surface_variant),
            ui::fill_width(WORDS).align_child(Start, Center).child(strong(tile.title.as_str(), BODY, c.on_surface).elide()),
            text(tile.detail.as_str(), SMALL, c.on_surface_variant),
            Rectangle::new().width(44.0).height(WORDS).align_child(End, Center).child(share),
        ]);

        lines.push(Box::new(
            Column::new(children![
                ui::fill_width(WORDS).child(words.gap(8.0).align(Center).width(Parent)),
                ui::meter(level, inside, LINE, front(tile), ui::track(c, front(tile))),
            ])
            .gap(8.0)
            .width(Parent),
        ));
    }

    let lines = Column::new(lines).gap(11.0).width(Parent);

    card(c, width, height).padding(SIDE).child(Column::new(children![head, ui::space(1.0, 10.0), graph, ui::space(1.0, 14.0), lines]).width(Parent))
}

/// Four shares, on one card or each on its own.
fn system(c: &Scheme, (width, height): (f32, f32), spot: Spot, moving: bool) -> Rectangle {
    let size = ((width - TIGHT) / 2.0, (height - TIGHT) / 2.0);

    let style = Settings::read().config.load_style;

    let open = |whole: Rectangle| {
        whole.cursor(amane::Pointer).on_click(|_| Panels::toggle(Panel::Resources, &crate::state::focused_output()))
    };

    if style == LoadStyle::Card {
        return open(mounted(c, load_card(c, (width, height), moving), spot, 28.0, false));
    }

    let cards = tiles(c).into_iter().enumerate().map(|(index, tile)| {
        let (x, y) = ((index % 2) as f32 * (size.0 + TIGHT), (index / 2) as f32 * (size.1 + TIGHT));

        let card = match style {
            LoadStyle::Liquid => liquid_card(c, &tile, size, moving, index),
            _ => ring_card(c, &tile, size, moving),
        };

        Box::new(ui::at(x, y, mounted(c, card, spot.moved(x, y), 28.0, false))) as Box<dyn Widget>
    });

    open(Rectangle::new().width(width).height(height).child(Stack::new(cards.collect())))
}

fn ring_card(c: &Scheme, tile: &Tile, (width, height): (f32, f32), moving: bool) -> Rectangle {
    let front = if tile.alarming() { c.error } else { tile.color };

    // text that may be cut takes all the width, so only what does not fit is allowed to
    let line = |words: amane::Text| {
        let fits = ui::width_of(&words) <= width - CARD * 2.0;

        Box::new(ui::fill_width(19.0).align_child(Center, Center).child(if fits { words } else { words.elide() })) as Box<dyn Widget>
    };

    let mut lines: Items = vec![
        Box::new(load_ring(c, &tile.title, tile.level, 96.0, (front, ui::track(c, front)), moving)),
        Box::new(ui::space(1.0, 6.0)),
        line(strong(tile.title.as_str(), BODY, c.on_surface)),
    ];

    if !tile.detail.is_empty() {
        lines.push(line(text(tile.detail.as_str(), SMALL, c.on_surface_variant)));
    }

    card(c, width, height).padding(CARD).align_child(Center, Center).child(Column::new(lines).align(Center).width(Parent))
}

/// The water in a colour and the wave behind it, as deep as the text on both can still be read.
fn waters(c: &Scheme, color: Color) -> (Color, Color) {
    let deep = |amount: f32| mix(c.surface_container, color, amount);

    let most = (4..=12).rev().map(|step| step as f32 * 0.05).find(|&amount| contrast(c.on_surface, deep(amount)) >= 4.6).unwrap_or(0.2);

    (deep(most), deep(most * 0.5))
}

/// A card that fills up like a glass, with waves on the surface.
fn liquid_card(c: &Scheme, tile: &Tile, (width, height): (f32, f32), moving: bool, index: usize) -> Rectangle {
    let (front, behind) = waters(c, if tile.alarming() { c.error } else { tile.color });

    let ink = c.on_surface;

    let level = ui::motion::level(format!("liquid {}", tile.title), tile.level, if moving { 900 } else { 0 }, height);

    // each card is somewhere else in its wave
    let phase = (ui::motion::seconds(moving) * 0.22 + index as f32 * 0.3).fract();

    let number = Row::new(children![
        text(format!("{:.0}", tile.level * 100.0), 40.0, ink).weight(Weight::SemiBold),
        Rectangle::new().width(20.0).height(24.0).translate(0.0, 6.0).child(strong("%", TITLE, ink)),
    ])
    .gap(3.0)
    .align(Center);

    let mut lines: Items = vec![Box::new(
        Row::new(children![icon(tile.symbol, 20.0, ink), strong(tile.title.as_str(), BODY, ink).elide()])
            .gap(8.0)
            .align(Center)
            .width(Parent),
    )];

    if !tile.detail.is_empty() {
        lines.push(Box::new(text(tile.detail.as_str(), SMALL, ink).elide()));
    }

    lines.push(Box::new(Rectangle::new().width(Parent).height(Parent)));
    lines.push(Box::new(number));

    card(c, width, height).clip().child(Stack::new(children![
        ui::shapes::liquid(width, height, level, phase, front, behind),
        Rectangle::new()
            .width(width)
            .height(height)
            .padding(Padding { top: 16.0, right: 16.0, bottom: 10.0, left: 18.0 })
            .child(Column::new(lines).gap(2.0).width(Parent).height(Parent)),
    ]))
}

fn todo(c: &Scheme, width: f32, height: f32) -> Rectangle {
    let inside = (width - CARD * 2.0, height - CARD * 2.0);

    card(c, width, height).padding(CARD).child(todo::card(c, "desk", inside))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (1920.0, 1032.0);

    fn place(kind: WidgetKind, anchor: Anchor, x: f32, y: f32) -> Placement {
        Placement { kind, shown: true, anchor, x, y, scale: 1.0, size: None, mode: None }
    }

    #[test]
    fn moving_and_reloading_keeps_the_place() {
        for (x, y) in [(40.0, 30.0), (1500.0, 30.0), (40.0, 700.0), (1500.0, 700.0)] {
            let area = Area { x, y, width: 300.0, height: 200.0 };

            let placement = anchored(place(WidgetKind::Clock, Anchor::TopLeft, 0.0, 0.0), area, SCREEN);

            assert_eq!(arrange(wish(&placement, (300.0, 200.0), SCREEN), SCREEN, &[]), Some(area));
        }
    }

    #[test]
    fn a_covered_widget_takes_the_closest_free_place() {
        let first = Area { x: 994.0, y: 12.0, width: 360.0, height: 500.0 };
        let first = Placed { kind: WidgetKind::Calendar, area: first, scale: 1.0 };

        let screen = (1366.0, 720.0);

        let wish = wish(&place(WidgetKind::Resources, Anchor::TopRight, 12.0, 548.0), (360.0, 348.0), screen);

        // no room above or below, so it goes to the side
        let area = arrange(wish, screen, &[first]).unwrap();

        assert_eq!((area.x, area.y), (994.0 - 360.0 - GAP, wish.y));
    }

    #[test]
    fn widgets_never_cover_each_other() {
        let sizes = [(364.0, 252.0), (364.0, 380.0), (364.0, 340.0), (430.0, 158.0), (400.0, 220.0), (364.0, 300.0)];

        let wanted: Vec<_> = default_widgets().into_iter().zip(sizes).collect();

        for screen in [(1880.0, 960.0), (1366.0, 700.0), (1260.0, 600.0), (1060.0, 1840.0)] {
            let placed = pack(&wanted, screen);

            for (index, one) in placed.iter().enumerate() {
                for other in &placed[index + 1..] {
                    assert!(!one.area.touches(other.area), "{screen:?}: {:?} covers {:?}", one.kind, other.kind);
                }
            }
        }
    }

    #[test]
    fn dragging_snaps_with_a_gap() {
        let other = Area { x: 100.0, y: 100.0, width: 200.0, height: 100.0 };
        let moved = Area { x: 300.0 + GAP - 6.0, y: 95.0, width: 50.0, height: 50.0 };

        assert_eq!(snap(moved, &[other], SCREEN, None), (300.0 + GAP, 100.0));

        // a neighbour that is close counts for more than the grid
        assert_eq!(snap(moved, &[other], SCREEN, Some(48.0)), (300.0 + GAP, 100.0));
    }

    #[test]
    fn the_grid_goes_from_edge_to_edge() {
        for (length, step) in [(1920.0, 48.0), (1037.0, 48.0), (1366.0, 100.0), (300.0, 500.0)] {
            let lines = lines(length, step);

            assert_eq!((lines[0], lines[lines.len() - 1]), (EDGE, length - EDGE));
        }
    }

    #[test]
    fn on_the_grid_one_side_is_always_on_a_line() {
        let lines = lines(1920.0, 48.0);

        for x in [0.0, 131.0, 700.0, 1405.0, 1600.0] {
            let at = snap(Area { x, y: 0.0, width: 317.0, height: 90.0 }, &[], (1920.0, 1080.0), Some(48.0)).0;

            assert!(lines.contains(&at) || lines.contains(&(at + 317.0)) || at == (1920.0 - 317.0) / 2.0, "{x} went to {at}");
        }
    }
}
