//! Rearranging the bar: its items are taken with the pointer and put somewhere else, right where
//! the bar is. What is not on it lies on a shelf below.

use std::cell::RefCell;

use amane::{
    Animation, Center, Color, Full, Key, Keyboard, Layer, LayerWindow, Monitor, Padding, Parent, Rectangle, Row, Service,
    Shadow, Stack, Start, Widget, Zone,
};

use super::{bar, frame};
use crate::config::{Bar, BarItem, Edge, Settings};
use crate::i18n::t;
use crate::plugins::Plugins;
use crate::services::held::shared;
use crate::state::{Panels, focused_output};
use crate::theme::{Scheme, Theme, alpha, mix};
use crate::ui::grip::{self, Release};
use crate::ui::motion::{self, QUICK, STEADY, glide, spring};
use crate::ui::{self, BODY, Ends, Items, at, height_of, icon, lit, strong, width_of};

/// Between the items on the bar.
const GAP: f32 = 6.0;

/// What a lane is taller than the buttons in it, on each side, and the room at its ends.
const AROUND: f32 = 4.0;
const PAD: f32 = 4.0;

/// The shelf.
const SHELF: f32 = 760.0;
const CHIP: f32 = 40.0;
const EDGE: f32 = 12.0;

pub struct Arranging {
    /// The monitor whose bar it is.
    output: Option<String>,
    shown: Animation,
}

shared!(Arranging);

impl Service for Arranging {
    fn new() -> Self {
        Self { output: None, shown: motion::animation(STEADY) }
    }

    fn listen() {}
}

pub fn set(active: bool) {
    let output = focused_output();

    if active {
        Panels::close();
    }

    let mut arranging = Arranging::write();

    arranging.output = active.then_some(output);
    arranging.shown.to(if active { 1.0 } else { 0.0 });
}

pub fn active() -> bool {
    Arranging::read().output.is_some()
}

/// Whether the bar of this monitor is being rearranged. An unnamed one stands for all of them.
pub fn on(output: &str) -> bool {
    Arranging::read().output.as_ref().is_some_and(|name| name.is_empty() || name == output)
}

/// Where the held item would go: a part of the bar and a place in it, or the shelf.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    Bar(usize, usize),
    Shelf,
}

thread_local! {
    static TARGET: RefCell<Option<Target>> = const { RefCell::new(None) };
}

fn key_of(item: BarItem) -> String {
    format!("arrange {}", item.key())
}

/// Every item there is, in the order they are listed, except what the bar holds.
fn spare(bar: &Bar) -> Vec<BarItem> {
    BarItem::ALL.iter().map(|(item, _)| *item).chain(Plugins::read().items()).filter(|item| !bar.holds(*item)).collect()
}

fn item_of(id: &str) -> Option<BarItem> {
    let bar = Settings::read().config.bar.clone();

    [&bar.left[..], &bar.center, &bar.right].concat().into_iter().chain(spare(&bar)).find(|item| key_of(*item) == id)
}

fn let_go(release: Release) {
    match release {
        Release::Drop { id, .. } => {
            let (Some(item), Some(target)) = (item_of(&id), TARGET.take()) else {
                return;
            };

            Settings::change(|config| {
                config.bar.put(item, match target {
                    Target::Bar(part, place) => Some((part, place)),
                    Target::Shelf => None,
                });
            });
        }
        // a click on the shelf puts the item where it usually is
        Release::Click { id, .. } => {
            let Some(item) = item_of(&id).filter(|item| !Settings::read().config.bar.holds(*item)) else {
                return;
            };

            Settings::change(|config| config.bar.put(item, Some(usual(&config.bar, item))));
        }
    }
}

/// Next to the neighbours an item has by default, or at the inner end of the right side.
fn usual(bar: &Bar, item: BarItem) -> (usize, usize) {
    let default = Bar::default();

    let sides = [(&default.left, &bar.left), (&default.center, &bar.center), (&default.right, &bar.right)];

    for (part, (order, now)) in sides.into_iter().enumerate() {
        let Some(at) = order.iter().position(|known| *known == item) else {
            continue;
        };

        let before = order[..at].iter().rev().find_map(|before| now.iter().position(|known| known == before));

        return (part, before.map_or(0, |at| at + 1));
    }

    (2, 0)
}

/// An item as it is drawn while it can be moved.
struct Piece {
    item: BarItem,
    /// Along the bar.
    width: f32,
    /// How it looks on the bar, unless it has nothing to show or there is no room.
    sample: Option<Row>,
}

fn pieces(c: &Scheme, output: &str, items: &[BarItem], small: bool) -> Vec<Piece> {
    items
        .iter()
        .map(|item| {
            let sample = if small { None } else { bar::sample(c, output, *item) };

            let long = |row: &Row| if bar::edge().upright() { height_of(row) } else { width_of(row) };

            Piece { item: *item, width: sample.as_ref().map_or(38.0, long), sample }
        })
        .collect()
}

fn length(pieces: &[Piece]) -> f32 {
    pieces.iter().map(|piece| piece.width).sum::<f32>() + GAP * pieces.len().saturating_sub(1) as f32
}

/// The three lanes as from and to, for a bar this wide holding this much.
fn lanes(from: f32, to: f32, lengths: [f32; 3]) -> [(f32, f32); 3] {
    const LEAST: f32 = 180.0;

    let middle = (lengths[1] + PAD * 2.0).max(LEAST);

    let center = ((from + to - middle) / 2.0, (from + to + middle) / 2.0);

    [(from, center.0 - GAP), center, (center.1 + GAP, to)]
}

/// Where the first item of a lane begins.
fn begin(part: usize, lane: (f32, f32), length: f32) -> f32 {
    match part {
        0 => lane.0 + PAD,
        1 => (lane.0 + lane.1 - length) / 2.0,
        _ => lane.1 - PAD - length,
    }
}

/// The place in a lane an item goes to when it is let go at `x`.
fn place_at(x: f32, begin: f32, widths: &[f32]) -> usize {
    let mut from = begin;

    widths
        .iter()
        .take_while(|width| {
            let middle = from + **width / 2.0;

            from += **width + GAP;

            middle < x
        })
        .count()
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let arranging = Arranging::read();

    let shown = arranging.shown.value();
    let here = on(&monitor.name);

    drop(arranging);

    if !here {
        return super::away("amend4-arrange", Layer::Overlay);
    }

    let c = Theme::colors();
    let settings = Settings::read();
    let config = &settings.config;

    let (width, height) = (monitor.width as f32, monitor.height as f32);

    let thick = frame::thickness(config);

    let edge = config.bar.edge;
    let upright = edge.upright();

    // the bar goes along the first of these, and the other one is counted from its edge
    let (long, wide) = if upright { (height, width) } else { (width, height) };
    let over = matches!(edge, Edge::Bottom | Edge::Right);

    let (line, tall) = bar::depth(config);

    let size = bar::Measures::of(&config.bar).size;

    let row = if over { wide - line - size } else { line };

    // where something on the bar is on the screen, and how large
    let flat = |along: f32, across: f32| if upright { (across, along) } else { (along, across) };

    let (from, to) = (thick + 8.0, long - thick - 8.0);

    let held = grip::held();
    let taken = held.as_ref().and_then(|(id, ..)| item_of(id));

    let lists = [&config.bar.left[..], &config.bar.center, &config.bar.right];

    let mut parts = lists.map(|items| pieces(&c, &monitor.name, items, false));

    // the middle goes first, since the room of the others depends on it
    for part in [1, 0, 2] {
        let lengths = [0, 1, 2].map(|part| length(&parts[part]));
        let lane = lanes(from, to, lengths)[part];

        let most = if part == 1 { (to - from) * 0.4 } else { lane.1 - lane.0 };

        // full of long names it would not fit, and then every item is its icon
        if lengths[part] + PAD * 2.0 > most {
            parts[part] = pieces(&c, &monitor.name, lists[part], true);
        }
    }

    // where things lie with nothing in hand
    let rest = lanes(from, to, [length(&parts[0]), length(&parts[1]), length(&parts[2])]);

    let mut layers: Items = vec![Box::new(Rectangle::new().width(Parent).height(Parent).fill(alpha(Color::BLACK, 0.5 * shown)))];

    let (ground, corner) = (flat(long, tall), flat(0.0, if over { wide - tall } else { 0.0 }));

    layers.push(Box::new(at(corner.0, corner.1, Rectangle::new().width(ground.0).height(ground.1).fill(c.surface))));

    // where everything lies on the screen, and its size
    let mut home: Vec<(BarItem, (f32, f32), (f32, f32))> = Vec::new();

    for (part, pieces) in parts.iter().enumerate() {
        let mut x = begin(part, rest[part], length(pieces));

        for piece in pieces {
            home.push((piece.item, flat(x, row), flat(piece.width, size)));

            x += piece.width + GAP;
        }
    }

    // the shelf, and where on it the chips lie
    let spare = spare(&config.bar);
    let inside = SHELF.min(width - 48.0 - if upright { tall + 24.0 } else { 0.0 }) - EDGE * 2.0;

    let mut chips: Vec<(BarItem, (f32, f32), (f32, f32))> = Vec::new();
    let (mut x, mut y) = (0.0, 0.0);

    for item in &spare {
        let wide = chip_width(&c, *item);

        if x > 0.0 && x + wide > inside {
            (x, y) = (0.0, y + CHIP + 8.0);
        }

        chips.push((*item, (x, y), (wide, CHIP)));

        x += wide + 8.0;
    }

    let button = |id: &str, place: usize, label: &str, (fill, ink): (Color, Color), action: fn()| {
        let label = strong(label, BODY, ink);
        let wide = width_of(&label) + 36.0;

        Box::new(ui::piece(id, (wide, CHIP), Ends::ALL.beside(place, 2), (fill, ink), label, action)) as Box<dyn Widget>
    };

    let reset = || {
        Settings::change(|config| {
            let usual = Bar::default();

            (config.bar.left, config.bar.center, config.bar.right) = (usual.left, usual.center, usual.right);
        });
    };

    let buttons = Row::new(vec![
        button("arrange reset", 0, t("Reset", "Сбросить"), (c.secondary_container, c.on_secondary_container), reset),
        button("arrange done", 1, t("Done", "Готово"), (c.primary, c.on_primary), || set(false)),
    ])
    .gap(ui::ROW_GAP);

    let buttons_width = width_of(&buttons);

    // the buttons stand beside the last chips, or below them when there is no room
    if x + 16.0 + buttons_width > inside {
        y += CHIP + 8.0;
    }

    let shelf_height = glide("arrange shelf", EDGE * 2.0 + y + CHIP, STEADY);

    // it comes from the bar and stays next to it
    let away = tall + 24.0 * shown;

    let shelf_x = match edge {
        Edge::Left => away,
        Edge::Right => width - away - inside - EDGE * 2.0,
        _ => (width - inside - EDGE * 2.0) / 2.0,
    };

    let shelf_y = match edge {
        Edge::Top => away,
        Edge::Bottom => height - away - shelf_height,
        _ => ((height - shelf_height) / 2.0).round(),
    };

    for (_, place, _) in &mut chips {
        *place = (place.0 + shelf_x + EDGE, place.1 + shelf_y + EDGE);
    }

    // what is in hand goes to the lane under the pointer, or to the shelf anywhere else
    let target = held.as_ref().zip(taken).map(|((_, _, now), item)| {
        let (along, across) = flat(now.x, now.y);

        let near = if over { wide - across } else { across } < tall + 28.0;

        if !near {
            return Target::Shelf;
        }

        let part = rest.iter().position(|lane| along < lane.1 + GAP / 2.0).unwrap_or(2);

        let others: Vec<f32> = parts[part].iter().filter(|piece| piece.item != item).map(|piece| piece.width).collect();

        let length = others.iter().sum::<f32>() + GAP * others.len().saturating_sub(1) as f32;

        Target::Bar(part, place_at(along, begin(part, rest[part], length), &others))
    });

    TARGET.set(target);

    // the same bar with the item in hand moved to where it would go
    let mut lengths = [0.0; 3];
    let mut order: Vec<Vec<(BarItem, f32)>> = parts
        .iter()
        .map(|pieces| pieces.iter().filter(|piece| Some(piece.item) != taken).map(|piece| (piece.item, piece.width)).collect())
        .collect();

    if let (Some(Target::Bar(part, place)), Some(item)) = (target, taken) {
        // from the shelf it comes as a chip, which on the bar is only its sign
        let long = home.iter().find(|(known, ..)| *known == item).map(|(.., size)| flat(size.0, size.1).0);
        let long = long.or_else(|| chips.iter().find(|(known, ..)| *known == item && !upright).map(|(.., size)| size.0));

        order[part].insert(place, (item, long.map_or(38.0, |long| long.min(160.0))));
    }

    for (part, items) in order.iter().enumerate() {
        lengths[part] = items.iter().map(|(_, width)| width).sum::<f32>() + GAP * items.len().saturating_sub(1) as f32;
    }

    let now = lanes(from, to, lengths);

    for (part, lane) in now.iter().enumerate() {
        let here = matches!(target, Some(Target::Bar(known, _)) if known == part);

        let light = glide(format!("arrange lane {part}"), if here { 1.0 } else { 0.0 }, QUICK);

        let left = spring(format!("arrange from {part}"), lane.0);
        let right = spring(format!("arrange to {part}"), lane.1);

        let ((x, y), (wide, tall)) = (flat(left, row - AROUND), flat((right - left).max(1.0), size + AROUND * 2.0));

        let lane = Rectangle::new()
            .width(wide)
            .height(tall)
            .radius(size / 2.0 + AROUND)
            .fill(mix(c.surface_container, c.primary_container, light * 0.6));

        layers.push(Box::new(at(x, y, lane)));
    }

    let shelf_light = glide("arrange over shelf", if target == Some(Target::Shelf) && taken.is_some_and(|item| config.bar.holds(item)) { 1.0 } else { 0.0 }, QUICK);

    let shelf = Rectangle::new()
        .width(inside + EDGE * 2.0)
        .height(shelf_height)
        .radius(ui::SHEET)
        .fill(mix(c.surface_container, c.primary_container, shelf_light * 0.6))
        .shadow(Shadow::drop(Color::BLACK).opacity(0.35).blur(24.0).offset(0.0, 6.0))
        .opacity(shown);

    layers.push(Box::new(at(shelf_x, shelf_y, shelf)));

    layers.push(Box::new(at(
        shelf_x + inside + EDGE - buttons_width,
        shelf_y + shelf_height - EDGE - CHIP,
        Rectangle::new().width(buttons_width).height(CHIP).opacity(shown).child(buttons),
    )));

    // every item goes to its place, and the one in hand follows the pointer
    let mut hand: Option<Box<dyn Widget>> = None;
    let mut named: Option<(BarItem, f32, f32)> = None;

    for (part, items) in order.iter().enumerate() {
        let mut x = begin(part, now[part], lengths[part]);

        for (item, wide) in items {
            let id = key_of(*item);

            if Some(*item) != taken {
                let (at_x, at_y) = flat(x, row);

                let left = spring(format!("{id} x"), at_x);
                let up = spring(format!("{id} y"), at_y);

                let sample = parts[part].iter_mut().find(|piece| piece.item == *item).and_then(|piece| piece.sample.take());

                layers.push(Box::new(at(left, up, on_bar(&c, *item, &id, flat(*wide, size), sample).opacity(shown))));

                if motion::is_hovered(&id) && held.is_none() {
                    named = Some((*item, x + wide / 2.0, motion::lingers(&id)));
                }
            }

            x += wide + GAP;
        }
    }

    for (item, (x, y), (wide, _)) in &chips {
        if Some(*item) == taken {
            continue;
        }

        let id = key_of(*item);

        let (x, y) = (spring(format!("{id} x"), *x), spring(format!("{id} y"), *y));

        layers.push(Box::new(at(x, y, chip(&c, *item, &id, *wide, false).opacity(shown))));
    }

    if let (Some((id, start, point)), Some(item)) = (&held, taken)
        && let Some((_, (x, y), (wide, tall))) = home.iter().chain(&chips).find(|(known, ..)| *known == item)
    {
        let chip_wide = chip_width(&c, item);

        // it turns into its chip under the pointer, wherever on the item it was taken
        let part = |at: f32, size: f32| (at / size).clamp(0.0, 1.0);

        let (x, y) = (point.x - part(start.x - x, *wide) * chip_wide, point.y - part(start.y - y, *tall) * CHIP);

        // so that it flies on from here once it is let go
        motion::put(&format!("{id} x"), x);
        motion::put(&format!("{id} y"), y);

        hand = Some(Box::new(at(x, y, chip(&c, item, id, chip_wide, true))));
    }

    if let Some((item, middle, amount)) = named.filter(|(.., amount)| *amount > 0.0) {
        let label = ui::label(&c, &bar::name_of(item));

        let (along, across) = flat(width_of(&label), height_of(&label));

        let along = (middle - along / 2.0).clamp(8.0, long - along - 8.0);
        let across = if over { wide - tall - 4.0 - across } else { tall + 4.0 };

        let (left, up) = flat(along, across);

        layers.push(Box::new(at(left, up, label.opacity(amount))));
    }

    layers.extend(hand);

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-arrange")
        .keyboard(Keyboard::Exclusive)
        .on_key(|key| {
            if matches!(key, Key::Escape | Key::Enter) {
                set(false);
            }
        })
        .child(
            grip::ground(&format!("arrange ground {}", monitor.name), Rectangle::new().width(Parent).height(Parent), let_go)
                .child(Stack::new(layers).width(Parent).height(Parent)),
        )
}

/// An item lying on the bar. The cover keeps its buttons from doing what they usually do.
fn on_bar(c: &Scheme, item: BarItem, id: &str, (width, tall): (f32, f32), sample: Option<Row>) -> Rectangle {
    let body: Box<dyn Widget> = match sample {
        Some(row) => Box::new(row),
        None => Box::new(
            Rectangle::new()
                .width(width)
                .height(tall)
                .radius(tall.min(width) / 2.0)
                .fill(c.surface_container_highest)
                .align_child(Center, Center)
                .child(icon(&bar::symbol_of(item), 20.0, c.on_surface_variant)),
        ),
    };

    let cover = Rectangle::new()
        .width(width)
        .height(tall)
        .radius(tall.min(width) / 2.0)
        .fill(alpha(c.on_surface, 0.1 * motion::hover(id)))
        .cursor(amane::Grab)
        .on_hover(hovers(id));

    Rectangle::new().width(width).height(tall).child(Stack::new(vec![body, Box::new(grip::piece(cover, id))]).width(width).height(tall))
}

fn hovers(id: &str) -> impl Fn(bool) + 'static {
    let id = String::from(id);

    move |inside| motion::set_hovered(&id, inside)
}

fn chip_width(c: &Scheme, item: BarItem) -> f32 {
    width_of(&strong(bar::name_of(item), BODY, c.on_surface)) + 20.0 + 10.0 + 28.0
}

/// An item on the shelf or in hand: its icon and its name.
fn chip(c: &Scheme, item: BarItem, id: &str, width: f32, lifted: bool) -> Rectangle {
    let (fill, ink) = if lifted { (c.primary, c.on_primary) } else { (c.surface_container_highest, c.on_surface) };

    let row = Row::new(vec![
        Box::new(icon(&bar::symbol_of(item), 20.0, ink)) as Box<dyn Widget>,
        Box::new(strong(bar::name_of(item), BODY, ink)),
    ])
    .gap(10.0)
    .align(Center);

    let chip = Rectangle::new()
        .width(width)
        .height(CHIP)
        .radius(if lifted { CHIP / 2.0 } else { ui::corner() })
        .fill(lit(id, fill, ink))
        .padding(Padding { left: 14.0, right: 14.0, ..Default::default() })
        .align_child(Start, Center)
        .cursor(if lifted { amane::Grabbing } else { amane::Grab })
        .on_hover(hovers(id))
        .child(row);

    let chip = if lifted { chip.shadow(Shadow::drop(Color::BLACK).opacity(0.4).blur(16.0).offset(0.0, 4.0)) } else { chip };

    grip::piece(chip, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_lands_between_its_neighbours() {
        let widths = [40.0, 100.0, 40.0];

        let places = [0.0, 25.0, 60.0, 110.0, 400.0].map(|x| place_at(x, 4.0, &widths));

        assert_eq!(places, [0, 1, 1, 2, 3]);
    }

    #[test]
    fn hidden_items_come_back_to_their_neighbours() {
        let mut bar = Bar::default();

        for item in [BarItem::Clock, BarItem::Workspaces, BarItem::Visualizer] {
            bar.put(item, None);

            let to = usual(&bar, item);

            bar.put(item, Some(to));
        }

        assert_eq!(bar.left, Bar::default().left);
        assert_eq!(bar.right.iter().filter(|item| **item != BarItem::Visualizer).copied().collect::<Vec<_>>(), Bar::default().right);
        assert_eq!(bar.right[0], BarItem::Visualizer);
    }
}
