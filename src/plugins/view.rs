//! Draws the panel of a plugin.
//!
//! Pieces with a ground of their own, like entries and fields, are joined into groups the way the
//! panels of the shell are, so a plugin only has to say what is in its panel.

use amane::{
    Align, Center, Color, Column, Image, Padding, Parent, Rectangle, Row, SpaceBetween, Stack, Start,
    TextInput, Widget,
};
use serde_json::json;

use super::node::{Icon, Kind, Node};
use super::{Event, Plugins, send};
use crate::config::keep;
use crate::panels::inset;
use crate::theme::{Scheme, parse_hex};
use crate::ui::motion::{self, STEADY, glide};
use crate::ui::{
    self, BODY, Corners, Ends, INNER, Items, Look, ROW_GAP, SMALL, TITLE, icon, icons, lit, shapes, squeezed, strong, surface, tap, text,
    width_of,
};

const GAP: f32 = 10.0;

/// Between the edge of a plate and what is on it.
const PAD: f32 = 14.0;

/// How tall a plate is: with one line, with two, and as a button.
const LINE: f32 = 48.0;
const LINES: f32 = 56.0;
const PRESS: f32 = 44.0;

/// What stands at the end of an entry, and the picture at its beginning.
const TAIL: f32 = 36.0;
const TILE: f32 = 32.0;

/// Where a piece is drawn: the plugin and item it belongs to, how much room it has, and what it is a part of.
#[derive(Clone, Copy)]
struct Place<'a> {
    c: &'a Scheme,
    name: &'a str,
    width: f32,
    /// How round a group is here, and on which sides it ends with this piece.
    round: f32,
    ends: Ends,
    /// As tall as what is beside it.
    tall: Option<f32>,
    /// A button here is one of the plates of a group.
    joined: bool,
    /// On a card, where a plate of the usual colour would not be seen.
    raised: bool,
    /// Takes no more room than it needs.
    tight: bool,
}

impl<'a> Place<'a> {
    fn new(c: &'a Scheme, name: &'a str, width: f32, round: f32) -> Self {
        Self { c, name, width: width.max(0.0), round, ends: Ends::ALL, tall: None, joined: false, raised: false, tight: false }
    }

    /// The same place for a piece that stands by itself.
    fn within(self, width: f32) -> Self {
        Self { width: width.max(0.0), ends: Ends::ALL, tall: None, joined: false, ..self }
    }

    fn id(self, node: &Node) -> String {
        format!("plugin {} {:?} {}", self.name, node.kind, node.action.unwrap_or(usize::MAX))
    }

    fn corners(self) -> Corners {
        self.ends.corners(self.round, INNER)
    }

    /// The corners of what can be pressed.
    fn pressed(self, id: &str) -> Corners {
        self.ends.corners(squeezed(id, self.round, self.round.min(10.0)), squeezed(id, INNER, 4.0))
    }

    fn ground(self) -> Color {
        surface::inner(if self.raised { self.c.surface_container_highest } else { self.c.surface_container_high })
    }
}

/// Whether it has a ground of its own, which can be joined to the ones around it.
fn is_plate(node: &Node) -> bool {
    match node.kind {
        Kind::Card | Kind::Entry | Kind::Input => true,
        Kind::Switch => !node.text.is_empty(),
        Kind::Button => node.style != "plain" && node.size.is_none(),
        Kind::Row => is_block(node) && node.align.is_empty(),
        _ => false,
    }
}

/// A row of nothing but plates is one plate cut into pieces. A gap keeps them apart.
fn is_block(row: &Node) -> bool {
    row.kind == Kind::Row && row.gap.is_none() && !row.children.is_empty() && row.children.iter().all(is_plate)
}

/// The panel of an item, no taller than there is room.
pub fn panel(c: &Scheme, name: &'static str, room: f32) -> Rectangle {
    let plugins = Plugins::read();

    let item = plugins.item(name);
    let width = item.and_then(|item| item.panel).unwrap_or(320.0);

    let Some(node) = item.and_then(|item| item.node.as_ref()) else {
        return ui::sheet(c, width, 96.0, inset()).align_child(Center, Center).child(ui::loader(36.0, c.primary));
    };

    let body = draw(Place::new(c, name, width - inset() * 2.0, ui::corner()), node);
    let height = ui::height_of(&*body);

    if height + inset() * 2.0 <= room {
        return ui::sheet(c, width, height + inset() * 2.0, inset()).child(Row::new(vec![body]));
    }

    let view = (width - inset() * 2.0, room - inset() * 2.0);

    ui::sheet(c, width, room, inset()).clip().child(ui::scroll(c, name, view, 0.0, Row::new(vec![body])))
}

/// The space around what is in a widget, and how round the groups in it are.
const EDGE: f32 = 20.0;
const ROUND: f32 = 12.0;

/// How tall a widget of a plugin is, or nothing while there is none to show.
pub fn widget_height(c: &Scheme, name: &'static str) -> Option<(f32, f32)> {
    let plugins = Plugins::read();

    let item = plugins.item(name).filter(|item| item.desktop && item.visible)?;

    let width = item.panel?;

    let body = draw(Place::new(c, name, width - EDGE * 2.0, ROUND), item.node.as_ref()?);

    Some((width, ui::height_of(&*body).ceil() + EDGE * 2.0))
}

/// What a plugin has put on the desktop.
pub fn widget(c: &Scheme, name: &'static str, width: f32) -> Option<Box<dyn Widget>> {
    let plugins = Plugins::read();

    Some(draw(Place::new(c, name, width - EDGE * 2.0, ROUND), plugins.item(name)?.node.as_ref()?))
}

pub fn color(c: &Scheme, name: &str, usual: Color) -> Color {
    match name {
        "" => usual,
        "primary" => c.primary,
        "secondary" => c.secondary,
        "tertiary" => c.tertiary,
        "error" => c.error,
        "muted" => c.on_surface_variant,
        "text" => c.on_surface,
        other => parse_hex(other).unwrap_or(usual),
    }
}

/// A symbol or a picture at a size, or nothing.
pub fn picture(sign: &Icon, size: f32, ink: Color) -> Option<Box<dyn Widget>> {
    match sign {
        Icon::None => None,
        Icon::Symbol(symbol) => Some(Box::new(icon(symbol, size, ink))),
        Icon::File(path) => {
            let pixels = (size * 2.0) as u32;

            Some(Box::new(Rectangle::new().width(size).height(size).fill(Image::contain(path).thumbnail(pixels, pixels).sharp())))
        }
    }
}

fn act(place: Place, node: &Node) -> impl Fn(serde_json::Value) + Clone + 'static {
    let (name, action) = (String::from(place.name), node.action);

    move |value| {
        if let Some(action) = action {
            send(&name, |item| Event::Act(item, action, value));
        }
    }
}

fn aligned(name: &str) -> Align {
    match name {
        "center" => Align::Center,
        "end" | "right" => Align::End,
        _ => Align::Start,
    }
}

fn draw(place: Place, node: &Node) -> Box<dyn Widget> {
    let Place { c, width, .. } = place;

    match node.kind {
        Kind::Column => Box::new(column(place, node)),
        Kind::Row if is_block(node) => Box::new(block(place, node)),
        Kind::Row => Box::new(row(place, node)),
        Kind::Card => Box::new(card(place, node)),
        Kind::Text => words(place, node),
        Kind::Icon => {
            let size = node.size.unwrap_or(24.0);

            picture(&node.icon, size, color(c, &node.color, c.on_surface)).unwrap_or_else(|| Box::new(ui::space(size, size)))
        }
        Kind::Image => {
            let width = node.width.unwrap_or(width).min(width);
            let height = node.height.unwrap_or(width * 0.6);

            let frame = Rectangle::new().width(width).height(height).radius(place.round.min(height / 2.0));

            Box::new(match &node.icon {
                Icon::File(path) => frame.clip().fill(Image::cover(path).thumbnail((width * 2.0) as u32, (height * 2.0) as u32)),
                _ => frame.fill(c.surface_container_highest),
            })
        }
        Kind::Button if place.joined => Box::new(press(place, node)),
        Kind::Button => Box::new(button(place, node)),
        Kind::Entry => Box::new(entry(place, node)),
        Kind::Switch => Box::new(switch(place, node)),
        Kind::Slider => {
            let act = act(place, node);

            let id = keep(&place.id(node));

            Box::new(ui::slider(c, id, node.value, node.width.unwrap_or(width).min(width), 16.0, move |part| act(json!(part))))
        }
        Kind::Progress => {
            let front = color(c, &node.color, c.primary);

            Box::new(ui::meter(node.value, node.width.unwrap_or(width).min(width), 8.0, front, c.surface_container_highest))
        }
        Kind::Ring => {
            let size = node.size.unwrap_or(96.0);
            let front = color(c, &node.color, c.primary);

            let ring = ui::small_ring(node.value, size, (size * 0.09).max(3.0), front, c.surface_container_highest);

            Box::new(ui::stack_center(size, size, ring, strong(node.text.as_str(), size * 0.24, c.on_surface)))
        }
        Kind::Graph => {
            let (width, height) = (node.width.unwrap_or(width).min(width), node.height.unwrap_or(64.0));
            let line = color(c, &node.color, c.primary);

            let graph = shapes::graph(&node.values, width, height, line, crate::theme::alpha(line, 0.2));

            Box::new(Rectangle::new().width(width).height(height).radius(place.round.min(height / 2.0)).clip().child(graph))
        }
        Kind::Input => {
            let act = act(place, node);

            let id = keep(&format!("{} {}", place.name, node.id));

            let input = TextInput::new(id).placeholder(node.text.as_str()).on_submit(move |typed| {
                act(json!(typed));

                TextInput::set_text(id, "");
            });

            let sign = match &node.icon {
                Icon::Symbol(symbol) => Some(symbol.as_str()),
                _ => None,
            };

            let field = ui::field(c, sign, node.width.unwrap_or(width).min(width), place.tall.unwrap_or(LINE), input);

            Box::new(place.corners().on(field))
        }
        Kind::Digits => {
            let signs: String = node.text.chars().filter(|sign| sign.is_ascii_digit() || *sign == ':').collect();

            let size = (node.width.unwrap_or(width).min(width), node.height.unwrap_or(64.0));

            // four as heavy as the clock on the desktop, unless it says otherwise
            let weight = node.size.map_or(6, |size| size.round() as u8);

            let ink = color(c, &node.color, c.primary);

            if node.font.is_empty() {
                Box::new(ui::digits::line(&format!("plugin {} digits {}", place.name, node.id), &signs, size, weight, ink))
            } else {
                Box::new(ui::digits::written(&node.font, &signs, size, weight, ink))
            }
        }
        Kind::Space => Box::new(ui::space(node.width.unwrap_or(1.0), node.height.unwrap_or(GAP))),
        Kind::Spacer => Box::new(ui::space(1.0, 1.0)),
    }
}

fn column(place: Place, node: &Node) -> Column {
    let place = place.within(node.width.unwrap_or(place.width).min(place.width));

    let align = aligned(&node.align);

    // a button is as wide as the column, unless what is in it stands to one side or in the middle
    let is_plate = |child: &Node| is_plate(child) && (child.kind != Kind::Button || align == Align::Start);

    let joins = |upper: usize| {
        let pair = node.children.get(upper).zip(node.children.get(upper + 1));

        node.gap.is_none() && pair.is_some_and(|(upper, lower)| is_plate(upper) && is_plate(lower))
    };

    let mut children: Items = Vec::new();

    for (index, child) in node.children.iter().enumerate() {
        let (above, below) = (index > 0 && joins(index - 1), joins(index));

        if index > 0 {
            children.push(Box::new(ui::space(1.0, if above { ROW_GAP } else { node.gap.unwrap_or(GAP) })));
        }

        let ends = Ends { top: !above, bottom: !below, ..Ends::ALL };

        children.push(draw(Place { ends, joined: is_plate(child), ..place }, child));
    }

    Column::new(children).align(align).width(place.width)
}

/// Plates beside each other, as tall as the tallest.
fn block(place: Place, node: &Node) -> Row {
    let count = node.children.len();
    let tight = place.tight || !node.align.is_empty();

    let bare = |child: &Node| child.kind == Kind::Button && child.text.is_empty();

    // an icon is content with a square, unless there is nothing else to take the room
    let squares = tight || node.children.iter().any(|child| !bare(child) && child.width.is_none());

    let widths = |tall: f32| -> Vec<f32> {
        let own = |child: &Node| {
            child.width.or_else(|| match child.kind {
                Kind::Button if bare(child) => squares.then_some(tall),
                Kind::Button if tight => Some(width_of(&label(place.c, child)) + PAD * 2.0),
                _ => None,
            })
        };

        let taken: f32 = node.children.iter().filter_map(own).sum::<f32>() + ROW_GAP * (count - 1) as f32;
        let sharing = node.children.iter().filter(|child| own(child).is_none()).count().max(1) as f32;

        let share = ((place.width - taken) / sharing).max(0.0);

        node.children.iter().map(|child| own(child).unwrap_or(share)).collect()
    };

    let place = Place { joined: true, ..place };

    let tall = place.tall.unwrap_or_else(|| {
        let least = node.children.iter().map(lines).fold(0.0, f32::max);

        // how tall a card is only shows when it is drawn
        let cards = node.children.iter().zip(widths(least)).filter(|(child, _)| matches!(child.kind, Kind::Card | Kind::Row));

        cards.map(|(child, width)| ui::height_of(&*draw(Place { width, ..place }, child))).fold(least, f32::max)
    });

    let children = node
        .children
        .iter()
        .zip(widths(tall))
        .enumerate()
        .map(|(index, (child, width))| draw(Place { width, ends: place.ends.beside(index, count), tall: Some(tall), ..place }, child));

    sided(Row::new(children.collect()).gap(ROW_GAP), &node.align, place.width)
}

/// How tall a plate is by itself.
fn lines(node: &Node) -> f32 {
    match node.kind {
        Kind::Entry if !node.detail.is_empty() || !node.app.is_empty() => LINES,
        Kind::Entry | Kind::Input | Kind::Switch => LINE,
        Kind::Button => PRESS,
        _ => 0.0,
    }
}

fn card(place: Place, node: &Node) -> Rectangle {
    let Place { c, width, .. } = place;

    let width = node.width.unwrap_or(width).min(width);

    let inside = Place { round: (place.round - PAD).max(8.0), raised: true, ..place.within(width - PAD * 2.0) };

    let children = node.children.iter().map(|child| draw(inside, child));
    let body = Column::new(children.collect()).gap(node.gap.unwrap_or(6.0)).align(aligned(&node.align)).width(Parent);

    let height = (ui::height_of(&body) + PAD * 2.0).max(place.tall.unwrap_or(0.0));
    let id = place.id(node);

    let base = surface::inner(match node.color.as_str() {
        "" => c.surface_container_high,
        "primary" => c.primary_container,
        "secondary" => c.secondary_container,
        "tertiary" => c.tertiary_container,
        "error" => c.error_container,
        other => color(c, other, c.surface_container_high),
    });

    let card = Rectangle::new().width(width).height(height).padding(PAD).align_child(Start, Center).child(body);

    if node.action.is_none() {
        return place.corners().on(card).fill(base);
    }

    let act = act(place, node);

    tap(place.pressed(&id).on(card).fill(lit(&id, base, c.on_surface)), &id, move || act(json!(null)))
}

/// With a text it is a line that can be pressed as a whole.
fn switch(place: Place, node: &Node) -> Rectangle {
    let Place { c, width, .. } = place;

    let id = place.id(node);

    let (act, whole) = (act(place, node), act(place, node));

    let switch = ui::switch(c, &id, node.on, move |on| act(json!(on)));

    if node.text.is_empty() {
        return switch;
    }

    let title = strong(node.text.as_str(), BODY, c.on_surface);

    let line = Rectangle::new()
        .width(node.width.unwrap_or(width).min(width))
        .height(place.tall.unwrap_or(LINE))
        .padding(Padding { left: PAD, right: PAD, ..Default::default() })
        .align_child(Start, Center)
        .child(ui::spread(title, switch));

    let (id, on) = (format!("{id} line"), node.on);

    tap(place.pressed(&id).on(line).fill(lit(&id, place.ground(), c.on_surface)), &id, move || whole(json!(!on)))
}

/// Text breaks into lines where it does not fit.
fn words(place: Place, node: &Node) -> Box<dyn Widget> {
    let Place { c, width, .. } = place;

    let ink = color(c, &node.color, if node.style == "small" { c.on_surface_variant } else { c.on_surface });

    let size = node.size.unwrap_or(match node.style.as_str() {
        "small" => SMALL,
        "title" => TITLE,
        "large" => 36.0,
        _ => BODY,
    });

    let bold = node.bold || matches!(node.style.as_str(), "title" | "large");

    let line = if bold { strong(node.text.as_str(), size, ink) } else { text(node.text.as_str(), size, ink) };
    let line = if node.font.is_empty() { line } else { line.font(&node.font) };

    if width_of(&line) <= width && !node.text.contains('\n') {
        return Box::new(line);
    }

    let height = line.height_in(width).ceil();

    Box::new(Rectangle::new().width(width).height(height).child(line.wrap()))
}

/// What needs no width of its own takes what the others leave.
fn stretches(node: &Node) -> bool {
    // without a text there is only the switch itself
    if node.kind == Kind::Switch && node.text.is_empty() {
        return false;
    }

    matches!(
        node.kind,
        Kind::Column | Kind::Card | Kind::Entry | Kind::Switch | Kind::Slider | Kind::Progress | Kind::Graph | Kind::Input | Kind::Spacer
    )
}

fn row(place: Place, node: &Node) -> Row {
    let gap = node.gap.unwrap_or(GAP);

    let free = |child: &Node| stretches(child) && child.width.is_none();

    let gaps = gap * node.children.len().saturating_sub(1) as f32;

    // first what has a width, then the rest shares what is left
    let mut drawn: Vec<Option<Box<dyn Widget>>> =
        node.children.iter().map(|child| (!free(child)).then(|| draw(place.within(child.width.unwrap_or(place.width)), child))).collect();

    let taken: f32 = drawn.iter().flatten().map(|widget| width_of(&**widget)).sum::<f32>() + gaps;

    let sharing = node.children.iter().filter(|child| free(child)).count().max(1) as f32;
    let share = ((place.width - taken) / sharing).max(0.0).floor();

    let children: Items = node
        .children
        .iter()
        .zip(&mut drawn)
        .map(|(child, drawn)| {
            drawn.take().unwrap_or_else(|| {
                if child.kind == Kind::Spacer { Box::new(ui::space(share, 1.0)) } else { draw(place.within(share), child) }
            })
        })
        .collect();

    sided(Row::new(children).gap(gap).align(Center), &node.align, place.width)
}

fn sided(row: Row, align: &str, width: f32) -> Row {
    match align {
        "spread" => row.width(width).justify(SpaceBetween),
        "center" => row.width(width).justify(amane::Justify::Center),
        "end" | "right" => row.width(width).justify(amane::Justify::End),
        _ => row,
    }
}

/// The icon and the words of a button.
fn label(c: &Scheme, node: &Node) -> Row {
    let ink = colors(c, node).1;

    let mut parts: Items = Vec::new();

    if let Icon::Symbol(symbol) = &node.icon {
        parts.push(Box::new(icon(symbol, 20.0, ink)));
    }

    if !node.text.is_empty() {
        parts.push(Box::new(strong(node.text.as_str(), BODY, ink)));
    }

    Row::new(parts).gap(8.0).align(Center)
}

fn look(node: &Node) -> Look {
    match node.style.as_str() {
        "filled" => Look::Filled,
        "plain" => Look::Plain,
        _ => Look::Tonal,
    }
}

fn colors(c: &Scheme, node: &Node) -> (Color, Color) {
    if node.style == "quiet" { (surface::inner(c.surface_container_high), c.on_surface) } else { look(node).colors(c) }
}

/// A button that is one of the plates of a group.
fn press(place: Place, node: &Node) -> Rectangle {
    let Place { c, width, .. } = place;

    let id = place.id(node);
    let act = act(place, node);

    let (fill, ink) = colors(c, node);

    let plate = Rectangle::new()
        .width(node.width.unwrap_or(width).min(width))
        .height(place.tall.unwrap_or(PRESS))
        .fill(lit(&id, fill, ink))
        .align_child(Center, Center)
        .child(label(c, node));

    tap(place.pressed(&id).on(plate), &id, move || act(json!(null)))
}

fn button(place: Place, node: &Node) -> Rectangle {
    let c = place.c;

    let look = look(node);

    let act = act(place, node);
    let id = place.id(node);

    let symbol = match &node.icon {
        Icon::Symbol(symbol) => Some(symbol.as_str()),
        _ => None,
    };

    if node.text.is_empty() {
        return ui::icon_button(c, &id, symbol.unwrap_or(icons::EXTENSION), node.size.unwrap_or(40.0), look, move || act(json!(null)));
    }

    ui::button(c, &id, symbol, &node.text, look, move || act(json!(null)))
}

/// A line of a list: a picture, a name with something under it, and what stands at the end.
fn entry(place: Place, node: &Node) -> Rectangle {
    let c = place.c;

    let width = node.width.unwrap_or(place.width).min(place.width);
    let height = place.tall.unwrap_or(lines(node));

    let id = place.id(node);
    let over = format!("{id} over");

    let near = glide(format!("{id} near"), if motion::is_over(&over) { 1.0 } else { 0.0 }, STEADY);
    let on = motion::spring(format!("{id} on"), if node.on { 1.0 } else { 0.0 });

    let mut row: Items = Vec::new();

    let ink = color(c, &node.color, if node.on { c.on_secondary_container } else { c.on_surface });

    // what has a shape of its own keeps the same distance on all sides
    let mut sides = (PAD, PAD);
    let mut room = width;

    if !node.app.is_empty() {
        row.push(Box::new(ui::app(c, &node.app, TILE)));

        sides.0 = ((LINES - TILE) / 2.0).min(PAD);
        room -= TILE + 12.0;
    } else if let Some(sign) = picture(&node.icon, 24.0, ink) {
        row.push(sign);

        room -= 24.0 + 12.0;
    }

    let ending = Place { tight: true, tall: Some(TAIL), ..place.within((room - sides.0 - PAD) / 2.0) };

    // what comes with the pointer pushes the words aside
    let ends: Items = node
        .children
        .iter()
        .filter(|child| !child.hover || near > 0.0)
        .map(|child| {
            let end = draw(ending, child);

            if !child.hover {
                return end;
            }

            let (wide, tall) = (width_of(&*end), ui::height_of(&*end));

            Box::new(Rectangle::new().width((wide * near).round()).height(tall).clip().opacity(near).child(Row::new(vec![end])))
        })
        .collect();

    if node.children.last().is_some_and(|last| last.kind == Kind::Button || is_block(last)) {
        sides.1 = ((height - TAIL) / 2.0).min(PAD);
    }

    let taken: f32 = ends.iter().map(|end| width_of(&**end) + 12.0).sum::<f32>() + sides.0 + sides.1;

    row.push(Box::new(
        Rectangle::new()
            .width((room - taken).max(0.0))
            .height(height)
            .align_child(Start, Center)
            .child(ui::two_lines(c, &node.text, &node.detail)),
    ));

    row.extend(ends);

    let base = if node.on { surface::inner(c.secondary_container) } else { place.ground() };

    // one that is on rounds up, as what is chosen does everywhere
    let corners = {
        let up = |corner: f32| corner + (place.round - corner) * on;

        let Corners(one, two, three, four) = if node.action.is_some() { place.pressed(&id) } else { place.corners() };

        Corners(up(one), up(two), up(three), up(four))
    };

    let plate = corners.on(Rectangle::new().width(width).height(height));

    let line = Rectangle::new()
        .width(width)
        .height(height)
        .padding(Padding { left: sides.0, right: sides.1, ..Default::default() })
        .align_child(Start, Center)
        .child(Row::new(row).gap(12.0).align(Center));

    // a part of the ground can be filled, to show how far something is
    let part = glide(format!("{id} part"), node.value, STEADY);

    let mut layers: Items = Vec::new();

    if part > 0.0 {
        let fill = if node.color == "error" { c.error_container } else { c.secondary_container };

        layers.push(Box::new(Rectangle::new().width((width * part).round()).height(height).fill(fill)));
    }

    layers.push(Box::new(line));

    let plate = if part > 0.0 { plate.clip() } else { plate }.child(Stack::new(layers).width(width).height(height));

    if node.action.is_none() {
        return plate.fill(base);
    }

    let act = act(place, node);

    let line = tap(plate.fill(lit(&id, base, c.on_surface)), &id, move || act(json!(null)));

    if !node.children.iter().any(|child| child.hover) {
        return line;
    }

    // a button on it takes the hover from the entry, but not from this
    Rectangle::new().width(width).height(height).name(&over).on_hover(move |inside| motion::set_over(&over, inside)).child(line)
}

/// The icon of an item in the bar, inside the ring of its progress when it has one.
pub fn sign(c: &Scheme, item: &super::Item, size: f32, ink: Color) -> Option<Box<dyn Widget>> {
    let sign = picture(&item.icon, size, ink);

    let Some(part) = item.progress else {
        return sign;
    };

    const RING: f32 = 26.0;

    let front = color(c, &item.color, c.primary);

    let mut layers: Items = vec![Box::new(ui::small_ring(part, RING, 2.5, front, c.surface_container_highest))];

    if let Some(sign) = picture(&item.icon, 14.0, ink) {
        layers.push(Box::new(Rectangle::new().width(RING).height(RING).align_child(Center, Center).child(Row::new(vec![sign]))));
    }

    Some(Box::new(Stack::new(layers).width(RING).height(RING)))
}
