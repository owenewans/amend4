//! Draws the panel of a plugin.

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
use crate::ui::{self, BODY, Items, Look, SMALL, TITLE, icon, icons, lit, shapes, squeezed, strong, surface, tap, text, width_of};

const GAP: f32 = 10.0;

/// Where a piece is drawn: the plugin and item it belongs to, and how much room it has.
#[derive(Clone, Copy)]
struct Place<'a> {
    c: &'a Scheme,
    name: &'a str,
    width: f32,
}

impl Place<'_> {
    fn within(self, width: f32) -> Self {
        Self { width: width.max(0.0), ..self }
    }

    fn id(self, node: &Node) -> String {
        format!("plugin {} {:?} {}", self.name, node.kind, node.action.unwrap_or(usize::MAX))
    }
}

/// The panel of an item, no taller than there is room.
pub fn panel(c: &Scheme, name: &'static str, room: f32) -> Rectangle {
    let plugins = Plugins::read();

    let item = plugins.item(name);
    let width = item.and_then(|item| item.panel).unwrap_or(320.0);

    let Some(node) = item.and_then(|item| item.node.as_ref()) else {
        return ui::sheet(c, width, 96.0, inset()).align_child(Center, Center).child(ui::loader(36.0, c.primary));
    };

    let place = Place { c, name, width: width - inset() * 2.0 };

    let body = draw(place, node);
    let height = ui::height_of(&*body);

    if height + inset() * 2.0 <= room {
        return ui::sheet(c, width, height + inset() * 2.0, inset()).child(Row::new(vec![body]));
    }

    let view = (width - inset() * 2.0, room - inset() * 2.0);

    ui::sheet(c, width, room, inset()).clip().child(ui::scroll(c, name, view, 0.0, Row::new(vec![body])))
}

/// The space around what is in a widget.
const EDGE: f32 = 20.0;

/// How tall a widget of a plugin is, or nothing while there is none to show.
pub fn widget_height(c: &Scheme, name: &'static str) -> Option<(f32, f32)> {
    let plugins = Plugins::read();

    let item = plugins.item(name).filter(|item| item.desktop && item.visible)?;

    let width = item.panel?;

    let body = draw(Place { c, name, width: width - EDGE * 2.0 }, item.node.as_ref()?);

    Some((width, ui::height_of(&*body).ceil() + EDGE * 2.0))
}

/// What a plugin has put on the desktop.
pub fn widget(c: &Scheme, name: &'static str, width: f32) -> Option<Box<dyn Widget>> {
    let plugins = Plugins::read();

    Some(draw(Place { c, name, width: width - EDGE * 2.0 }, plugins.item(name)?.node.as_ref()?))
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

            Some(Box::new(Rectangle::new().width(size).height(size).fill(Image::contain(path).thumbnail(pixels, pixels))))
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
        Kind::Column => {
            let width = node.width.unwrap_or(width).min(width);

            let children = node.children.iter().map(|child| draw(place.within(width), child));

            Box::new(Column::new(children.collect()).gap(node.gap.unwrap_or(GAP)).align(aligned(&node.align)).width(width))
        }
        Kind::Row => Box::new(row(place, node)),
        Kind::Card => {
            const INSIDE: f32 = 14.0;

            let width = node.width.unwrap_or(width).min(width);

            let children = node.children.iter().map(|child| draw(place.within(width - INSIDE * 2.0), child));
            let body = Column::new(children.collect()).gap(node.gap.unwrap_or(6.0)).align(aligned(&node.align)).width(Parent);

            let height = ui::height_of(&body) + INSIDE * 2.0;
            let id = place.id(node);

            let base = surface::inner(match node.color.as_str() {
                "" => c.surface_container_high,
                "primary" => c.primary_container,
                "secondary" => c.secondary_container,
                "tertiary" => c.tertiary_container,
                "error" => c.error_container,
                other => color(c, other, c.surface_container_high),
            });

            let card = Rectangle::new().width(width).height(height).padding(INSIDE).child(body);

            if node.action.is_none() {
                return Box::new(card.radius(18.0).fill(base));
            }

            let act = act(place, node);

            Box::new(tap(card.radius(squeezed(&id, 18.0, 12.0)).fill(lit(&id, base, c.on_surface)), &id, move || act(json!(null))))
        }
        Kind::Text => words(place, node),
        Kind::Icon => {
            let size = node.size.unwrap_or(24.0);

            picture(&node.icon, size, color(c, &node.color, c.on_surface)).unwrap_or_else(|| Box::new(ui::space(size, size)))
        }
        Kind::Image => {
            let width = node.width.unwrap_or(width).min(width);
            let height = node.height.unwrap_or(width * 0.6);

            let frame = Rectangle::new().width(width).height(height).radius(14.0);

            Box::new(match &node.icon {
                Icon::File(path) => frame.clip().fill(Image::cover(path).thumbnail((width * 2.0) as u32, (height * 2.0) as u32)),
                _ => frame.fill(c.surface_container_highest),
            })
        }
        Kind::Button => Box::new(button(place, node)),
        Kind::Entry => Box::new(entry(place, node)),
        Kind::Switch => {
            let act = act(place, node);

            let switch = ui::switch(c, &place.id(node), node.on, move |on| act(json!(on)));

            if node.text.is_empty() {
                return Box::new(switch);
            }

            let title = strong(node.text.as_str(), BODY, c.on_surface);

            Box::new(Rectangle::new().width(width).height(40.0).align_child(Start, Center).child(ui::spread(title, switch)))
        }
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

            let graph = shapes::graph(&node.values, node.values.len().max(2), width, height, line, crate::theme::alpha(line, 0.2));

            Box::new(Rectangle::new().width(width).height(height).radius(12.0).clip().child(graph))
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

            Box::new(ui::field(c, sign, node.width.unwrap_or(width).min(width), 44.0, input))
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

    let row = Row::new(children).gap(gap).align(Center);

    match node.align.as_str() {
        "spread" => row.width(place.width).justify(SpaceBetween),
        "center" => row.width(place.width).justify(amane::Justify::Center),
        "end" | "right" => row.width(place.width).justify(amane::Justify::End),
        _ => row,
    }
}

fn button(place: Place, node: &Node) -> Rectangle {
    let c = place.c;

    let look = match node.style.as_str() {
        "filled" => Look::Filled,
        "plain" => Look::Plain,
        _ => Look::Tonal,
    };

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
    let Place { c, width, .. } = place;

    let height = if node.detail.is_empty() { 46.0 } else { 56.0 };

    let mut row: Items = Vec::new();

    let ink = color(c, &node.color, c.on_surface);
    let mut room = width - 28.0;

    if let Some(sign) = picture(&node.icon, 24.0, ink) {
        row.push(sign);

        room -= 24.0 + 12.0;
    }

    let id = place.id(node);
    let over = format!("{id} over");

    let near = glide(format!("{id} near"), if motion::is_over(&over) { 1.0 } else { 0.0 }, STEADY);

    // what comes with the pointer pushes the words aside
    let ends: Items = node
        .children
        .iter()
        .filter(|child| !child.hover || near > 0.0)
        .map(|child| {
            let end = draw(place.within(room / 2.0), child);

            if !child.hover {
                return end;
            }

            let (wide, tall) = (width_of(&*end), ui::height_of(&*end));

            Box::new(Rectangle::new().width((wide * near).round()).height(tall).clip().opacity(near).child(Row::new(vec![end])))
        })
        .collect();

    let taken: f32 = ends.iter().map(|end| width_of(&**end) + 12.0).sum();

    row.push(Box::new(
        Rectangle::new()
            .width((room - taken).max(0.0))
            .height(height)
            .align_child(Start, Center)
            .child(ui::two_lines(c, &node.text, &node.detail)),
    ));

    row.extend(ends);

    let base = surface::inner(c.surface_container_high);

    let line = Rectangle::new()
        .width(width)
        .height(height)
        .padding(Padding { left: 14.0, right: 14.0, ..Default::default() })
        .align_child(Start, Center)
        .child(Row::new(row).gap(12.0).align(Center));

    if node.action.is_none() {
        return line.radius(14.0).fill(base);
    }

    let act = act(place, node);

    let line = tap(line.radius(squeezed(&id, 14.0, 9.0)).fill(lit(&id, base, c.on_surface)), &id, move || act(json!(null)));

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
