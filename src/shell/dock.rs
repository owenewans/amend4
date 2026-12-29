//! An optional dock: a button for the launcher, pinned programs, then whatever else is open.

use std::cell::Cell;

use amane::{
    Apps, Button, Center, Full, InputArea, Layer, LayerWindow, Monitor, Rectangle, Service, Stack, Vertical, Widget, Zone,
};

use super::bar;
use crate::config::{Settings, keep};
use crate::plugins::scene::{self, Ledge};
use crate::services::held::{held, shared};
use crate::services::windows::{Window, Windows, close, focus};
use crate::services::{app_icon, icon_of, own_symbol, start, window_name};
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, Theme};
use crate::ui::grip::{self, Release};
use crate::ui::motion::{self, QUICK, STEADY, glide, spring};
use crate::windows::{settings, tasks, tools};
use crate::ui::shapes::{Form, shape};
use crate::ui::{self, Items, at, icon, icons, lit, surface, width_of};

/// Between the dock and the edge of the screen, or the border.
fn margin() -> f32 {
    Settings::read().config.dock.distance.clamp(0.0, 48.0).round()
}

/// Around the icon in its cell, and around the cells.
const AROUND: f32 = 7.0;
const PAD: f32 = 8.0;

/// Room for the marks under the icons.
const MARKS: f32 = 10.0;

/// The line between what is pinned and what is not.
const LINE: f32 = 17.0;

/// Room above the dock for the name of what the pointer is on.
const LABELS: f32 = 44.0;

/// What is left to come back to when it is hidden.
const STRIP: f32 = 3.0;

const LAUNCHER: &str = "dock launcher";

fn icon_size() -> f32 {
    Settings::read().config.dock.size.clamp(24.0, 64.0).round()
}

fn height() -> f32 {
    icon_size() + AROUND + MARKS + PAD + 2.0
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

#[derive(Clone)]
struct Slot {
    app: String,
    name: String,
    windows: Vec<Window>,
    pinned: bool,
}

fn same(first: &str, second: &str) -> bool {
    let short = |name: &str| name.to_lowercase().rsplit('.').next().map(String::from).unwrap_or_default();

    short(first) == short(second)
}

fn slot(app: &str, pinned: bool) -> Slot {
    let windows = Windows::read();
    let apps = held::<Apps>();

    let mine: Vec<Window> = windows.list.iter().filter(|window| same(&window.app, app)).cloned().collect();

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
        if !pinned.iter().chain(&others).any(|name| same(name, &app)) {
            others.push(app);
        }
    }

    pinned
        .iter()
        .map(|app| slot(app, true))
        // one that is not installed stays in the settings, and out of sight
        .filter(|slot| !slot.windows.is_empty() || own_symbol(&slot.app).is_some() || app_icon(&held::<Apps>(), &slot.app).is_some())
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

    let apps = held::<Apps>();

    let icon = app_icon(&apps, app);

    if let Some(found) = apps.list().iter().find(|known| icon.is_some() && icon_of(known) == icon) {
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
    let seen: Vec<String> = slots().into_iter().filter(|slot| slot.pinned && !same(&slot.app, app)).map(|slot| slot.app).collect();

    Settings::change(|config| {
        let pinned = &mut config.dock.pinned;

        pinned.retain(|name| !same(name, app));

        if let Some(place) = place {
            let at = seen.get(place).and_then(|next| pinned.iter().position(|name| name == next)).unwrap_or(pinned.len());

            pinned.insert(at, String::from(app));
        }
    });
}

pub fn is_pinned(app: &str) -> bool {
    Settings::read().config.dock.pinned.iter().any(|name| same(name, app))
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

    let icon_size = icon_size();
    let cell = icon_size + AROUND * 2.0;
    let tall = height();

    let held = grip::held().filter(|(id, ..)| id.starts_with("dock "));
    let taken = held.as_ref().and_then(|(id, ..)| slots.iter().find(|slot| id_of(&slot.app) == *id)).cloned();

    let first = if dock.launcher { cell } else { 0.0 };

    let (pinned, others): (Vec<&Slot>, Vec<&Slot>) = slots.iter().partition(|slot| slot.pinned);

    // where everything lies, with the one in hand among the pinned when it is over them
    let left = |list: &[&Slot]| -> Vec<Slot> {
        list.iter().filter(|slot| taken.as_ref().is_none_or(|taken| taken.app != slot.app)).map(|slot| (*slot).clone()).collect()
    };

    let (mut row, rest) = (left(&pinned), left(&others));

    let whole = |pinned: usize, others: usize| {
        first + (pinned + others) as f32 * cell + if pinned + usize::from(dock.launcher) > 0 && others > 0 { LINE } else { 0.0 } + PAD * 2.0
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

    let ledge = Ledge { x: spot.x, y: spot.y + (tall + below) * away, width, radius: 24.0, hangs: false };

    scene::note(output, "dock", vec![ledge]);

    let ground =
        Rectangle::new().width(width).height(tall).radius(24.0).fill(surface::paint(&c, c.surface_container)).border(1.0, ui::rim(&c));

    layers.push(Box::new(at(from, down, surface::mounted(&c, ground, spot, 24.0, false))));

    let mut x = from + PAD;
    let mut named: Option<(String, f32)> = None;

    let mut mark = |id: &str, name: &str, middle: f32| {
        bar::note_place(output, id, aside + (screen - window_width) / 2.0 + middle);

        if motion::is_hovered(id) && held.is_none() {
            named = Some((String::from(name), middle));
        }
    };

    if dock.launcher {
        mark(LAUNCHER, crate::i18n::t("Search", "Поиск"), x + cell / 2.0);

        let open = Panels::read().is_open(Panel::Launcher);

        layers.push(Box::new(at(x, down + 1.0, launcher(&c, icon_size, cell, open))));

        x += cell;
    }

    let count = row.len();

    for (index, slot) in row.iter().chain(&apart).enumerate() {
        if index == count && (count > 0 || dock.launcher) {
            let line = Rectangle::new().width(2.0).height(icon_size * 0.7).radius(1.0).fill(c.outline_variant);

            layers.push(Box::new(at(x + (LINE - 2.0) / 2.0, down + 1.0 + AROUND + icon_size * 0.15, line)));

            x += LINE;
        }

        let id = id_of(&slot.app);

        if taken.as_ref().is_none_or(|taken| taken.app != slot.app) {
            // relative to the dock, so that its own growing does not count as moving
            let place = from + spring(format!("{id} x"), x - from);

            mark(&id, &slot.name, place + cell / 2.0);

            layers.push(Box::new(at(place, down + 1.0, program(&c, slot, &id, icon_size, cell))));
        }

        x += cell;
    }

    if let (Some((id, start, now)), Some(taken)) = (&held, &taken) {
        let place = now.x - cell / 2.0;

        motion::put(&format!("{id} x"), place - from);

        let lifted = at(place, down + 1.0 + (now.y - start.y).min(0.0), program(&c, taken, id, icon_size, cell));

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

    let field = grip::ground(Rectangle::new().width(window_width).height(window_height), released);

    // the ground hears when the pointer comes and goes as well, and a dock that hides has to know
    let layers = Stack::new(layers).width(window_width).height(window_height);

    window.child(field.on_hover(move |inside| {
        grip::crossed(inside, released);

        if Near::read().0 != inside {
            Near::write().0 = inside;
        }
    }).child(layers))
}

fn launcher(c: &Scheme, size: f32, cell: f32, open: bool) -> Rectangle {
    let near = motion::hover(LAUNCHER);

    let turn = spring("dock launcher turn", if open { 1.0 } else { 0.0 });

    let mark = ui::stack_center(
        size,
        size,
        shape(Form::Cookie(9), size, turn * 0.35 + near * 0.1, c.primary),
        icon(icons::SEARCH, (size * 0.55).round(), c.on_primary),
    );

    piece(LAUNCHER, cell).child(at(AROUND, AROUND, ui::boxed(size, size, mark)))
}

fn piece(id: &str, cell: f32) -> Rectangle {
    let hovered = String::from(id);

    let piece = Rectangle::new().width(cell).height(cell + 4.0).cursor(amane::Pointer).name(id).on_hover(move |inside| motion::set_hovered(&hovered, inside));

    grip::piece(piece, id)
}

/// A program: its icon, and under it a mark for each of its windows.
fn program(c: &Scheme, slot: &Slot, id: &str, size: f32, cell: f32) -> Rectangle {
    let calm = grip::held().is_some();
    let near = if calm { 0.0 } else { motion::hover(id) };

    let picture = ui::app(c, &slot.app, size);

    let back = Rectangle::new().width(cell - 4.0).height(cell - 4.0).radius(16.0).fill(if calm {
        amane::Color::TRANSPARENT
    } else {
        lit(id, amane::Color::TRANSPARENT, c.on_surface)
    });

    let focused = slot.windows.iter().position(|window| window.focused);

    // the one in front is a line, the others are dots
    let marks = (0..slot.windows.len().min(4)).map(|index| {
        let front = focused.is_some_and(|at| at.min(3) == index);

        let wide = glide(format!("{id} mark {index}"), if front { 16.0 } else { 5.0 }, QUICK);

        Box::new(Rectangle::new().width(wide).height(4.0).radius(Full).fill(if front { c.primary } else { c.on_surface_variant }))
            as Box<dyn Widget>
    });

    let marks = Rectangle::new()
        .width(cell)
        .height(4.0)
        .align_child(Center, Center)
        .child(amane::Row::new(marks.collect()).gap(3.0).align(Center));

    let layers: Items = vec![
        Box::new(at(2.0, 2.0, back)),
        Box::new(at(AROUND, AROUND - near * 2.0, picture.scale(1.0 + 0.06 * near))),
        Box::new(at(0.0, AROUND + size + 5.0, marks)),
    ];

    piece(id, cell).child(Stack::new(layers).width(cell).height(cell + 4.0))
}
