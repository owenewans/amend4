use amane::{Center, Color, Column, Padding, Rectangle, Row, Start, children};

use super::parts::{BODY, Ends, Items, Look, ROW_GAP, SMALL, TITLE, boxed, corner, height_of, icon, piece, strong, text, width_of};
use super::shapes::Form;
use super::surface;
use crate::theme::{Scheme, mix};

pub const PRESS: f32 = 48.0;

const PAD: f32 = 16.0;
const APART: f32 = 14.0;
const BADGE: f32 = 64.0;

const LEFT: Padding = Padding { top: 0.0, right: 0.0, bottom: 0.0, left: PAD };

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

pub fn hero(c: &Scheme, tone: Tone, symbol: &str, width: f32, title: &str, details: &[&str]) -> Rectangle {
    hero_with(c, tone, symbol, width, title, details, None)
}

pub fn hero_with(c: &Scheme, tone: Tone, symbol: &str, width: f32, title: &str, details: &[&str], tail: Option<Rectangle>) -> Rectangle {
    let [fill, ink, front, on_front] = tone.colors(c);

    let form = if tone == Tone::Error { Form::Clover(4) } else { Form::Cookie(9) };

    let badge = super::badge(symbol, form, BADGE, front, on_front);

    let mut beside = width - PAD * 2.0 - BADGE - APART;

    if let Some(tail) = &tail {
        beside -= width_of(tail) + APART;
    }

    let mut lines: Items = vec![Box::new(strong(title, TITLE, ink).elide())];

    for (index, detail) in details.iter().enumerate().filter(|(_, detail)| !detail.is_empty()) {
        let line = text(*detail, if index == 0 { BODY } else { SMALL }, mix(fill, ink, 0.82)).wrap().max_lines(4).elide();
        let tall = line.height_in(beside);

        lines.push(Box::new(Rectangle::new().width(beside).height(tall).child(line)));
    }

    let words = Column::new(lines).gap(3.0).width(beside);

    let tall = height_of(&words).max(BADGE) + PAD * 2.0;

    let mut row: Items = vec![Box::new(badge), Box::new(words)];

    if let Some(tail) = tail {
        row.push(Box::new(tail));
    }

    Rectangle::new().width(width).height(tall).radius(corner()).fill(fill).padding(LEFT).align_child(Start, Center).child(Row::new(row).gap(APART).align(Center))
}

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

pub fn told(c: &Scheme, width: f32, sign: Rectangle, title: &str, detail: &str) -> Rectangle {
    let beside = width - PAD * 2.0 - width_of(&sign) - APART;

    let mut lines: Items = Vec::new();

    for (words, size, ink, most) in [(title, BODY, c.on_surface, 5), (detail, SMALL, c.on_surface_variant, 3)] {
        if !words.is_empty() {
            let line = text(words, size, ink).wrap().max_lines(most).elide();
            let tall = line.height_in(beside);

            lines.push(Box::new(Rectangle::new().width(beside).height(tall).child(line)));
        }
    }

    let words = Column::new(lines).gap(3.0).width(beside);

    let tall = (height_of(&words) + 24.0).max(56.0);

    Rectangle::new()
        .width(width)
        .height(tall)
        .fill(surface::inner(c.surface_container_high))
        .padding(LEFT)
        .align_child(Start, Center)
        .child(Row::new(children![sign, words]).gap(APART).align(Center))
}

pub fn plain_sign(c: &Scheme, symbol: &str, size: f32) -> Rectangle {
    super::badge(symbol, Form::Circle, size, c.secondary_container, c.on_secondary_container)
}
