//! Menus: rows in groups, the way Material 3 Expressive lays them out. A small gap parts one row
//! from the next and a larger one parts the groups, so no lines are needed.

use std::rc::Rc;

use amane::{Center, Column, Padding, Parent, Rectangle, Row, Start};

use crate::theme::{Scheme, alpha};

use super::parts::*;
use super::{icons, motion, surface};

pub const RADIUS: f32 = 20.0;

const PAD: f32 = 6.0;
const ROW: f32 = 44.0;
const TOP: f32 = 52.0;
const PART: f32 = 6.0;

/// The symbol or check mark in front of a row.
const FRONT: f32 = 20.0;
const BETWEEN: f32 = 14.0;

type Act = Rc<dyn Fn()>;

/// What a row ends with.
pub enum Tail {
    None,
    /// Leads to another menu.
    Deeper,
    /// On or off.
    Check(bool),
    /// A second thing to do with it.
    Button(&'static str, Act),
}

pub struct Entry {
    pub id: String,
    pub symbol: Option<&'static str>,
    pub label: String,
    pub tail: Tail,
    pub enabled: bool,
    pub act: Act,
}

impl Entry {
    pub fn new(symbol: &'static str, label: &str, act: impl Fn() + 'static) -> Self {
        Self {
            id: format!("menu {label}"),
            symbol: Some(symbol),
            label: String::from(label),
            tail: Tail::None,
            enabled: true,
            act: Rc::new(act),
        }
    }

    pub fn bare(id: String, label: &str, act: impl Fn() + 'static) -> Self {
        Self { id, symbol: None, ..Self::new("", label, act) }
    }

    pub fn tail(mut self, tail: Tail) -> Self {
        self.tail = tail;

        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;

        self
    }

    fn has_front(&self) -> bool {
        self.symbol.is_some() || matches!(self.tail, Tail::Check(_))
    }
}

/// One of the buttons above the rows.
pub struct Quick {
    pub symbol: &'static str,
    pub on: bool,
    pub act: Box<dyn Fn()>,
}

pub fn menu(c: &Scheme, least: f32, quick: Vec<Quick>, groups: Vec<Vec<Entry>>) -> Rectangle {
    // as wide as its longest row, within reason
    let widest = groups
        .iter()
        .flatten()
        .map(|entry| {
            let label = width_of(&text(entry.label.as_str(), BODY, c.on_surface));

            let tail = if matches!(entry.tail, Tail::None) { 0.0 } else { 40.0 };
            let front = if groups.iter().flatten().any(Entry::has_front) { FRONT + BETWEEN } else { 0.0 };

            front + label + tail + 36.0
        })
        .fold(0.0, f32::max);

    let inside = widest.clamp(least, 380.0).ceil();

    let mut blocks: Items = Vec::new();
    let mut height = PAD * 2.0;

    if !quick.is_empty() {
        blocks.push(Box::new(buttons(c, inside, quick)));

        height += TOP;
    }

    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !blocks.is_empty() {
            blocks.push(Box::new(space(1.0, PART)));

            height += PART;
        }

        let last = group.len() - 1;

        // the names in a group line up, whether or not each row has something in front
        let indented = group.iter().any(Entry::has_front);

        for (index, entry) in group.into_iter().enumerate() {
            blocks.push(Box::new(row(c, entry, (index == 0, index == last), indented)));

            height += ROW;

            if index < last {
                blocks.push(Box::new(space(1.0, ROW_GAP)));

                height += ROW_GAP;
            }
        }
    }

    sheet(c, inside + PAD * 2.0, height, PAD).radius(RADIUS).child(Column::new(blocks).width(Parent))
}

fn row(c: &Scheme, entry: Entry, (first, last): (bool, bool), indented: bool) -> Rectangle {
    let Entry { id, symbol, label, tail, enabled, act } = entry;

    let ink = if enabled { c.on_surface } else { alpha(c.on_surface, 0.4) };

    // the row under the pointer takes a rounder shape of its own
    let near = if enabled { motion::spring(format!("menu shape {id}"), if motion::is_hovered(&id) { 1.0 } else { 0.0 }) } else { 0.0 };

    let corner = |end: bool| {
        let rest = if end { RADIUS - PAD } else { INNER };

        (rest + (RADIUS - PAD - rest) * near).max(0.0)
    };

    let mut parts: Items = Vec::new();

    // a row that is on or off says so in front, unless a symbol stands there
    match (symbol, &tail) {
        (Some(symbol), _) => {
            parts.push(Box::new(icon(symbol, FRONT, if enabled { c.on_surface_variant } else { ink })));
        }
        (None, Tail::Check(true)) => parts.push(Box::new(icon(icons::CHECK, FRONT, c.primary))),
        _ if indented => parts.push(Box::new(space(FRONT, 1.0))),
        _ => {}
    }

    let label = text(label, BODY, ink).elide();

    match tail {
        Tail::None => parts.push(Box::new(label)),
        _ => parts.push(Box::new(fill_width(24.0).align_child(Start, Center).child(label))),
    }

    match tail {
        Tail::Check(true) if symbol.is_some() => parts.push(Box::new(icon(icons::CHECK, FRONT, c.primary))),
        Tail::None | Tail::Check(_) => {}
        Tail::Deeper => parts.push(Box::new(icon(icons::CHEVRON_RIGHT, 20.0, ink))),
        Tail::Button(symbol, act) => {
            parts.push(Box::new(icon_button(c, &format!("{id} more"), symbol, 32.0, Look::Plain, move || act())));
        }
    }

    let body = fill_width(ROW)
        .radius_top_left(corner(first))
        .radius_top_right(corner(first))
        .radius_bottom_left(corner(last))
        .radius_bottom_right(corner(last))
        .padding(Padding { top: 0.0, right: 8.0, bottom: 0.0, left: 14.0 })
        .align_child(Start, Center)
        .child(Row::new(parts).gap(BETWEEN).align(Center).width(Parent));

    let base = surface::inner(c.surface_container_high);

    if !enabled {
        return body.fill(base);
    }

    tap(body.fill(lit(&id, base, c.on_surface)), &id, move || act())
}

fn buttons(c: &Scheme, width: f32, quick: Vec<Quick>) -> Row {
    let count = quick.len();
    let each = (width - ROW_GAP * (count - 1) as f32) / count as f32;

    let row = quick.into_iter().enumerate().map(|(index, Quick { symbol, on, act })| {
        let id = format!("menu quick {symbol}");

        let round = motion::spring(format!("shape {id}"), if on { 1.0 } else { 0.0 });

        let (fill, ink) = if on { (c.primary, c.on_primary) } else { (c.secondary_container, c.on_secondary_container) };

        let button = Rectangle::new()
            .width(each)
            .height(TOP)
            .fill(lit(&id, fill, ink))
            .align_child(Center, Center)
            .child(icon(symbol, 22.0, ink));

        let inner = squeezed(&id, INNER + (RADIUS - PAD - INNER) * round.max(0.0), 18.0);

        Box::new(tap(joined(button, (index == 0, index + 1 == count), RADIUS - PAD, inner), &id, act)) as Box<dyn amane::Widget>
    });

    Row::new(row.collect()).gap(ROW_GAP)
}
