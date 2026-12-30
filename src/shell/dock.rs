//! An optional dock: a button for the launcher, pinned programs, then whatever else is open. Each of the
//! three is a plate of its own, joined to the next like the buttons of the bar.

use std::cell::{Cell, RefCell};

use amane::{
    Apps, Button, Center, Full, InputArea, Layer, LayerWindow, Monitor, Rectangle, Service, Stack, Vertical, Widget, Zone,
};

use super::bar;
use crate::config::{Settings, keep};
use crate::plugins::scene::{self, Ledge};
use crate::services::held::{held, shared};
use crate::services::windows::{Window, Windows, close, focus};
use crate::services::{find_app, own_symbol, same_app, start, window_name};
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, Theme};
use crate::ui::grip::{self, Release};
use crate::ui::motion::{self, QUICK, STEADY, glide, spring};
use crate::windows::{settings, tasks, tools};
use crate::ui::{self, Corners, Items, at, icon, icons, lit, squeezed, surface, width_of};

/// Between the dock and the edge of the screen, or the border.
fn margin() -> f32 {
    Settings::read().config.dock.distance.clamp(0.0, 48.0).round()
}

/// Around the tiles on every side. The marks lie in it, below them.
const PAD: f32 = 9.0;

/// Between two tiles, and between two plates.
const APART: f32 = 6.0;
const JOINT: f32 = 3.0;

/// The corners of a plate where the next one is.
const INNER: f32 = 8.0;

const MARK: f32 = 3.0;

/// Room above the dock for the name of what the pointer is on.
const LABELS: f32 = 44.0;

/// What is left to come back to when it is hidden.
const STRIP: f32 = 3.0;

const LAUNCHER: &str = "dock launcher";

/// How large a tile is. What is drawn on it is as large as the settings say.
fn tile() -> f32 {
    Settings::read().config.dock.size.clamp(24.0, 64.0).round() + 8.0
}

fn height() -> f32 {
    tile() + PAD * 2.0
}

/// How long a plate with this many tiles is.
fn plate(tiles: usize) -> f32 {
    tiles as f32 * (tile() + APART) - APART + PAD * 2.0
}

/// How much of the screen the dock keeps free of windows.
pub fn reserved() -> f32 {
    let dock = Settings::read().config.dock.clone();

    if dock.shown && !dock.hide { height() + margin() } else { 0.0 }
}

/// How far the top of the dock is from the bottom of the screen.
pub fn top() -> f32 {
    bar::around().bottom + margin() + height()
}

#[derive(Clone, PartialEq)]
struct Slot {
    app: String,
    name: String,
    windows: Vec<Window>,
    pinned: bool,
}

fn slot(app: &str, pinned: bool) -> Slot {
    let windows = Windows::read();
    let apps = held::<Apps>();

    let mine: Vec<Window> = windows.list.iter().filter(|window| same_app(&window.app, app)).cloned().collect();

    Slot {
        name: mine.first().map_or_else(|| window_name(&apps, app, app), |window| window_name(&apps, &window.app, &window.title)),
        windows: mine,
        pinned,
        app: String::from(app),
    }
}

fn slots() -> Vec<Slot> {
    let pinned = Settings::read().config.dock.pinned.clone();

    // in the order they were opened would need history, by name at least never jumps around
    let mut open: Vec<String> = Windows::read().list.iter().map(|window| window.app.clone()).filter(|app| !app.is_empty()).collect();

    open.sort();

    let mut others: Vec<String> = Vec::new();

    for app in open {
        if !pinned.iter().chain(&others).any(|name| same_app(name, &app)) {
            others.push(app);
        }
    }

    pinned
        .iter()
        .map(|app| slot(app, true))
        // one that is not installed stays in the settings, and out of sight
        .filter(|slot| !slot.windows.is_empty() || own_symbol(&slot.app).is_some() || find_app(&held::<Apps>(), &slot.app).is_some())
        .chain(others.iter().map(|app| slot(app, false)))
        .collect()
}

pub fn launch(app: &str) {
    match app {
        "amend4-settings" => return settings::open(),
        "amend4-tasks" => return tasks::open(),
        "amend4-tools" => return tools::open(),
        _ => {}
    }

    if let Some(found) = find_app(&held::<Apps>(), app) {
        start(found.exec());
    }
}

/// Whether the pointer is at the dock, which matters when it hides.
struct Near(bool);

shared!(Near);

impl Service for Near {
    fn new() -> Self {
        Self(false)
    }

    fn listen() {}
}

thread_local! {
    /// Where the program in hand would go among the pinned ones, or nowhere.
    static TARGET: Cell<Option<usize>> = const { Cell::new(None) };

    /// What is on the dock and where, for what has left it since. Nothing until it was drawn once.
    static SEEN: RefCell<Option<Vec<(Slot, f32)>>> = const { RefCell::new(None) };
}

fn id_of(app: &str) -> String {
    format!("dock {app}")
}

fn released(release: Release) {
    match release {
        // only the left button takes hold of something, for the others it is what the pointer is on
        Release::Click { id, button, .. } => {
            let on = |name: &str| id == name || id.is_empty() && motion::is_hovered(name);

            match slots().into_iter().find(|slot| on(&id_of(&slot.app))) {
                Some(slot) => pressed(&slot, button),
                None if button == Button::Right => Panels::show(Panel::DockMenu(""), &crate::state::focused_output()),
                None if on(LAUNCHER) => Panels::toggle(Panel::Launcher, &crate::state::focused_output()),
                None => {}
            }
        }
        Release::Drop { id, .. } => {
            let target = TARGET.take();

            let Some(slot) = slots().into_iter().find(|slot| id_of(&slot.app) == id) else {
                return;
            };

            move_to(&slot.app, target);
        }
    }
}

/// Puts a program among the pinned ones, or takes it out of them.
fn move_to(app: &str, place: Option<usize>) {
    // what is pinned but not installed is not seen, and must not be counted
    let seen: Vec<String> = slots().into_iter().filter(|slot| slot.pinned && !same_app(&slot.app, app)).map(|slot| slot.app).collect();

    Settings::change(|config| {
        let pinned = &mut config.dock.pinned;

        pinned.retain(|name| !same_app(name, app));

        if let Some(place) = place {
            let at = seen.get(place).and_then(|next| pinned.iter().position(|name| name == next)).unwrap_or(pinned.len());

            pinned.insert(at, String::from(app));
        }
    });
}

pub fn is_pinned(app: &str) -> bool {
    Settings::read().config.dock.pinned.iter().any(|name| same_app(name, app))
}

pub fn pin(app: &str, pinned: bool) {
    move_to(app, pinned.then_some(usize::MAX));
}

pub fn windows_of(app: &str) -> Vec<Window> {
    slot(app, true).windows
}

pub fn close_all(app: &str) {
    for window in windows_of(app) {
        close(&window.id);
    }
}

/// A click goes to the program, and on to its next window when it is there already.
fn pressed(slot: &Slot, button: Button) {
    let focused = slot.windows.iter().any(|window| window.focused);

    match (button, slot.windows.as_slice()) {
        (Button::Right, _) => Panels::show(Panel::DockMenu(keep(&slot.app)), &crate::state::focused_output()),
        (Button::Middle, _) | (_, []) => launch(&slot.app),
        (_, [only]) => focus(&only.id),
        (_, [first, .., last]) => focus(if focused { &last.id } else { &first.id }),
    }
}

/// How far along the screen the icon of a program is.
pub fn place_of(output: &str, app: &str) -> Option<f32> {
    let id = if app.is_empty() { String::from(LAUNCHER) } else { id_of(app) };

    bar::known_place(output, &id)
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let dock = Settings::read().config.dock.clone();

    if !dock.shown {
        scene::note(&monitor.name, "dock", Vec::new());

        return super::away("amend4-dock", Layer::Top);
    }

    let c = Theme::colors();
    let slots = slots();

    if slots.is_empty() && !dock.launcher {
        scene::note(&monitor.name, "dock", Vec::new());

        return super::away("amend4-dock", Layer::Top);
    }

    let tile = tile();
    let cell = tile + APART;
    let tall = height();

    let held = grip::held().filter(|(id, ..)| id.starts_with("dock "));
    let taken = held.as_ref().and_then(|(id, ..)| slots.iter().find(|slot| id_of(&slot.app) == *id)).cloned();

    let first = if dock.launcher { tall + JOINT } else { 0.0 };

    let (pinned, others): (Vec<&Slot>, Vec<&Slot>) = slots.iter().partition(|slot| slot.pinned);

    // where everything lies, with the one in hand among the pinned when it is over them
    let left = |list: &[&Slot]| -> Vec<Slot> {
        list.iter().filter(|slot| taken.as_ref().is_none_or(|taken| taken.app != slot.app)).map(|slot| (*slot).clone()).collect()
    };

    let (mut row, rest) = (left(&pinned), left(&others));

    let whole = |pinned: usize, others: usize| {
        first + [pinned, others].into_iter().filter(|count| *count > 0).map(|count| plate(count) + JOINT).sum::<f32>() - JOINT
    };

    let screen = monitor.width as f32;
    let output = monitor.name.as_str();

    let around = bar::around();

    // it stands in the middle of what a bar at one side leaves
    let aside = if dock.hide { 0.0 } else { (around.left - around.right) / 2.0 };

    // as wide as it ever gets here, so the window does not change while something is carried
    let window_width = (whole(slots.len(), 1).max(whole(slots.len(), 0)) + 280.0).min(screen);

    let target = held.as_ref().zip(taken.as_ref()).and_then(|((_, _, now), _)| {
        let along = now.x - (window_width - whole(row.len() + 1, rest.len())) / 2.0 - PAD - first;

        let near = now.y > LABELS - cell * 0.6;

        let place = (along / cell).floor().max(0.0) as usize;

        (near && place <= row.len()).then_some(place)
    });

    TARGET.set(target);

    let mut apart = rest;

    if let Some(taken) = &taken {
        match target {
            Some(place) => row.insert(place, taken.clone()),
            // let go over there, a running one is still in the dock
            None if !taken.windows.is_empty() => apart.push(taken.clone()),
            None => {}
        }
    }

    let width = spring("dock width", whole(row.len(), apart.len()));

    // out of the way until the pointer is there, or something of the dock is open
    let near = Near::read().0 || held.is_some() || matches!(Panels::read().current, Panel::DockMenu(_)) && Panels::read().open();
    let away = if dock.hide { glide("dock away", if near { 0.0 } else { 1.0 }, STEADY) } else { 0.0 };

    // when it hides it lies over everything, so it has to keep off the border by itself
    let below = if dock.hide { around.bottom + margin() } else { margin() };

    let down = LABELS + (tall + below) * away;
    let from = (window_width - width) / 2.0;

    let mut layers: Items = Vec::new();

    let spot =
        surface::Spot { x: aside + (screen - width) / 2.0, y: monitor.height as f32 - top(), screen: (screen, monitor.height as f32) };

    let corner = ui::tile_corner(tile) + PAD;

    let ledge = Ledge { x: spot.x, y: spot.y + (tall + below) * away, width, radius: corner, hangs: false };

    scene::note(output, "dock", vec![ledge]);

    let mut named: Option<(String, f32)> = None;

    let mut mark = |id: &str, name: &str, middle: f32| {
        bar::note_place(output, id, aside + (screen - window_width) / 2.0 + middle);

        if motion::is_hovered(id) && held.is_none() {
            named = Some((String::from(name), middle));
        }
    };

    if dock.launcher {
        mark(LAUNCHER, crate::i18n::t("Search", "Поиск"), from + tall / 2.0);

        let button = launcher(&c, tall, (corner, if row.is_empty() && apart.is_empty() { corner } else { INNER }));

        layers.push(Box::new(at(from, down, button)));
    }

    // the plates under the programs. One without any shrinks away between the others
    let mut start = first;

    for (name, count) in [("pinned", row.len()), ("open", apart.len())] {
        let here = glide(format!("dock {name} here"), if count > 0 { 1.0 } else { 0.0 }, QUICK);

        let is_first = start == 0.0;
        let is_last = name == "open" || apart.is_empty();

        let end = if count > 0 { start + plate(count) } else { start };

        if here > 0.0 {
            // on the way it moves with its programs
            let (left, right) = (spring(format!("dock {name} from"), start), spring(format!("dock {name} to"), end));

            let round = |which: &str, outer: bool| glide(format!("dock {name} {which}"), if outer { corner } else { INNER }, QUICK);

            let (before, after) = (round("before", is_first), round("after", is_last));

            let long = (right - left).max(1.0);

            let corners = Corners(before, after, before, after);

            let ground = corners.on(Rectangle::new().width(long).height(tall)).fill(surface::paint(&c, c.surface_container));

            let ground = surface::mounted_with(&c, ground, spot.moved(left, 0.0), corners, false);

            layers.push(Box::new(at(from + left, down, if here < 1.0 { ground.opacity(here) } else { ground })));
        } else {
            motion::put(&format!("dock {name} from"), start);
            motion::put(&format!("dock {name} to"), start);
        }

        if count > 0 {
            start = end + JOINT;
        }
    }

    let second = first + if row.is_empty() { 0.0 } else { plate(row.len()) + JOINT };

    let places: Vec<(Slot, f32)> = row
        .iter()
        .enumerate()
        .map(|(index, slot)| (slot.clone(), first + PAD + index as f32 * cell))
        .chain(apart.iter().enumerate().map(|(index, slot)| (slot.clone(), second + PAD + index as f32 * cell)))
        .collect();

    let is_here = |app: &str| slots.iter().any(|slot| slot.app == app);
    let is_seen = |id: &str, here: bool| motion::present(&format!("{id} here"), here);

    let before = SEEN.with_borrow(Clone::clone);

    // the first time everything is there at once
    if before.is_none() {
        for (slot, _) in &places {
            motion::put(&format!("present {} here", id_of(&slot.app)), 1.0);
        }
    }

    // a program that was closed shrinks away where it was
    let gone: Vec<(Slot, f32)> =
        before.unwrap_or_default().into_iter().filter(|(slot, _)| !is_here(&slot.app) && is_seen(&id_of(&slot.app), false) > 0.0).collect();

    for (slot, x) in &gone {
        let id = id_of(&slot.app);

        let here = is_seen(&id, false);

        layers.push(Box::new(at(from + x - APART / 2.0, down, program(&c, slot, &id, tile, false).scale(here).opacity(here))));
    }

    for (slot, x) in &places {
        let id = id_of(&slot.app);

        let here = is_seen(&id, true);

        if taken.as_ref().is_none_or(|taken| taken.app != slot.app) {
            // relative to the dock, so that its own growing does not count as moving
            let place = from + spring(format!("{id} x"), *x);

            mark(&id, &slot.name, place + tile / 2.0);

            let program = program(&c, slot, &id, tile, false);

            let program = if here < 1.0 { program.scale(0.5 + 0.5 * here).opacity(here) } else { program };

            layers.push(Box::new(at(place - APART / 2.0, down, program)));
        }
    }

    SEEN.set(Some(places.into_iter().chain(gone).collect()));

    if let (Some((id, start, now)), Some(taken)) = (&held, &taken) {
        let place = now.x - tile / 2.0;

        motion::put(&format!("{id} x"), place - from);

        let lifted = at(place - APART / 2.0, down + (now.y - start.y).min(0.0), program(&c, taken, id, tile, true));

        layers.push(Box::new(lifted.opacity(if target.is_some() || !taken.windows.is_empty() { 1.0 } else { 0.5 })));
    }

    if let Some((name, middle)) = named {
        let label = ui::label(&c, &name);
        let wide = width_of(&label);

        let place = (middle - wide / 2.0).clamp(0.0, (window_width - wide).max(0.0));

        layers.push(Box::new(at(place, down - 38.0, label.opacity(1.0 - away))));
    }

    let area = |top: f32, height: f32| InputArea {
        x: from as i32,
        y: top as i32,
        width: width as i32,
        height: height as i32,
    };

    let window_height = LABELS + tall + below;

    // what is carried may leave the dock, the pointer stays with it anyway
    let input = if dock.hide && !near {
        area(window_height - below + margin() - STRIP, below - margin() + STRIP)
    } else {
        area(LABELS, tall + below)
    };

    let window = LayerWindow::new()
        .width(window_width)
        .height(window_height)
        .anchor_vertical(Vertical::Bottom)
        .layer(Layer::Top)
        .namespace("amend4-dock")
        .input_region(vec![input]);

    let window = if dock.hide { window.space(Zone::Ignore) } else { window.space(Zone::Reserve).reserve(tall + margin()) };

    let ground = format!("dock ground {output}");

    let field = grip::ground(&ground, Rectangle::new().width(window_width).height(window_height), released);

    // the ground hears when the pointer comes and goes as well, and a dock that hides has to know
    let layers = Stack::new(layers).width(window_width).height(window_height);

    window.child(field.on_hover(move |inside| {
        grip::crossed(&ground, inside, released);

        if Near::read().0 != inside {
            Near::write().0 = inside;
        }
    }).child(layers))
}

/// The button for the launcher is a plate by itself. It rounds up while the launcher is open.
fn launcher(c: &Scheme, tall: f32, (before, after): (f32, f32)) -> Rectangle {
    let near = motion::hover(LAUNCHER);

    let open = spring("dock launcher open", if Panels::read().is_open(Panel::Launcher) { 1.0 } else { 0.0 });

    let corner = |rest: f32| squeezed(LAUNCHER, rest + (tall / 2.0 - rest) * open, 14.0);

    let button = Corners(corner(before), corner(after), corner(before), corner(after)).on(Rectangle::new().width(tall).height(tall));

    let size = (tall * 0.42).round();

    let sign = ui::boxed(size, size, icon(icons::SEARCH, size, c.on_primary)).scale(1.0 + 0.1 * near - 0.08 * motion::pressed(LAUNCHER));

    piece(button.fill(lit(LAUNCHER, c.primary, c.on_primary)).align_child(Center, Center).child(sign), LAUNCHER)
}

fn piece(rectangle: Rectangle, id: &str) -> Rectangle {
    let hovered = String::from(id);

    let piece = rectangle.cursor(amane::Pointer).name(id).on_hover(move |inside| motion::set_hovered(&hovered, inside));

    grip::piece(piece, id)
}

/// A program: its tile, and under it a mark for each of its windows. It is as wide as the way to the next
/// one, so the pointer never falls between two of them.
fn program(c: &Scheme, slot: &Slot, id: &str, tile: f32, lifted: bool) -> Rectangle {
    let calm = grip::held().is_some();
    let near = if calm { 0.0 } else { motion::hover(id) };

    let focused = slot.windows.iter().position(|window| window.focused);

    let front = glide(format!("{id} front"), if focused.is_some() { 1.0 } else { 0.0 }, QUICK);

    let corner = ui::tile_corner(tile);

    let picture = ui::app_tile(c, &slot.app, tile, squeezed(id, corner, corner * 0.6), front);

    let larger = spring(format!("{id} lifted"), if lifted { 0.12 } else { 0.0 }) + 0.05 * near - 0.06 * motion::pressed(id);

    // the one in front is a line, the others are dots
    let marks = (0..slot.windows.len().min(4)).map(|index| {
        let front = focused.is_some_and(|at| at.min(3) == index);

        let wide = spring(format!("{id} mark {index}"), if front { 16.0 } else { MARK + 1.0 }).max(MARK);

        Box::new(Rectangle::new().width(wide).height(MARK).radius(Full).fill(if front { c.primary } else { c.on_surface_variant }))
            as Box<dyn Widget>
    });

    let marks = Rectangle::new()
        .width(tile)
        .height(MARK)
        .align_child(Center, Center)
        .child(amane::Row::new(marks.collect()).gap(MARK).align(Center));

    let layers: Items = vec![
        Box::new(at(APART / 2.0, PAD, picture.scale(1.0 + larger))),
        Box::new(at(APART / 2.0, PAD + tile + (PAD - MARK) / 2.0, marks)),
    ];

    let (wide, tall) = (tile + APART, tile + PAD * 2.0);

    piece(Rectangle::new().width(wide).height(tall), id).child(Stack::new(layers).width(wide).height(tall))
}
