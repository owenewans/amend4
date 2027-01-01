//! The parts of a dialog.

use amane::{Center, Color, Column, Padding, Rectangle, Row, Start, children};

use super::parts::{BODY, Ends, Items, Look, ROW_GAP, TITLE, boxed, corner, height_of, icon, piece, strong, text, width_of};
use super::shapes::Form;
use super::surface;
use crate::theme::{Scheme, mix};

pub const PRESS: f32 = 48.0;

const PAD: f32 = 16.0;
const APART: f32 = 14.0;
const BADGE: f32 = 64.0;

const LEFT: Padding = Padding { top: 0.0, right: 0.0, bottom: 0.0, left: PAD };

/// Whether something is asked for, or about to go wrong.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Accent,
    Error,
}

impl Tone {
    fn colors(self, c: &Scheme) -> [Color; 4] {
        match self {
            Tone::Accent => [c.primary_container, c.on_primary_container, c.primary, c.on_primary],
            Tone::Error => [c.error_container, c.on_error_container, c.error, c.on_error],
        }
    }
}

/// The head of a dialog: what it is about, and who wants it.
pub fn hero(c: &Scheme, tone: Tone, symbol: &str, width: f32, title: &str, detail: &str) -> Rectangle {
    let [fill, ink, front, on_front] = tone.colors(c);

    let form = if tone == Tone::Error { Form::Clover(4) } else { Form::Cookie(9) };

    let badge = super::badge(symbol, form, BADGE, front, on_front);

    let beside = width - PAD * 2.0 - BADGE - APART;

    let mut lines: Items = vec![Box::new(strong(title, TITLE, ink).elide())];

    if !detail.is_empty() {
        let line = text(detail, BODY, mix(fill, ink, 0.82)).wrap().max_lines(4).elide();
        let tall = line.height_in(beside);

        lines.push(Box::new(Rectangle::new().width(beside).height(tall).child(line)));
    }

    let words = Column::new(lines).gap(3.0).width(beside);

    let tall = height_of(&words).max(BADGE) + PAD * 2.0;

    let row = Row::new(children![badge, words]).gap(APART).align(Center);

    Rectangle::new().width(width).height(tall).radius(corner()).fill(fill).padding(LEFT).align_child(Start, Center).child(row)
}

/// A button in the last row of a dialog.
pub struct Press {
    id: &'static str,
    symbol: Option<&'static str>,
    label: String,
    look: Look,
    act: Box<dyn Fn()>,
}

impl Press {
    pub fn new(id: &'static str, label: &str, look: Look, act: impl Fn() + 'static) -> Self {
        Self { id, symbol: None, label: String::from(label), look, act: Box::new(act) }
    }

    pub fn symbol(mut self, symbol: &'static str) -> Self {
        self.symbol = Some(symbol);

        self
    }
}

/// The last row of a dialog, as wide as all of it. The buttons share the room evenly when their
/// words fit.
pub fn presses(c: &Scheme, width: f32, list: Vec<Press>) -> Rectangle {
    let count = list.len();

    let faces: Vec<_> = list
        .iter()
        .map(|press| {
            let (fill, ink) = match press.look {
                Look::Plain => (surface::inner(c.surface_container_highest), c.on_surface),
                look => look.colors(c),
            };

            let label = strong(press.label.as_str(), BODY, ink);
            let wide = width_of(&label) + 28.0 + if press.symbol.is_some() { 28.0 } else { 0.0 };

            let mut row: Items = Vec::new();

            if let Some(symbol) = press.symbol {
                row.push(Box::new(icon(symbol, 20.0, ink)));
            }

            row.push(Box::new(label));

            (Row::new(row).gap(8.0).align(Center), wide, (fill, ink))
        })
        .collect();

    let room = width - ROW_GAP * count.saturating_sub(1) as f32;
    let even = room / count.max(1) as f32;

    let is_even = faces.iter().all(|(_, wide, _)| *wide <= even);
    let spare = (room - faces.iter().map(|(_, wide, _)| wide).sum::<f32>()) / count.max(1) as f32;

    let row = list.into_iter().zip(faces).enumerate().map(|(index, (press, (face, wide, colors)))| {
        let wide = if is_even { even } else { wide + spare };

        Box::new(piece(press.id, (wide, PRESS), Ends::ALL.beside(index, count), colors, face, press.act)) as Box<dyn amane::Widget>
    });

    boxed(width, PRESS, Row::new(row.collect()).gap(ROW_GAP))
}
