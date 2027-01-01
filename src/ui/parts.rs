use std::cell::RefCell;
use std::f32::consts::PI;

use amane::{
    Apps, Button, Canvas, Center, Color, Column, Full, Image, Padding, Parent, Pointer, Rectangle, Row, Scroll, Size,
    SpaceBetween, Stack, Start, Text, TextInput, Weight, Widget, children,
};

use emojis::Emoji;

use super::shapes::{self, Form, Wave};

use crate::config::Settings;
use crate::fonts::EmojiFont;
use crate::services::account::Account;
use crate::services::held::held;
use crate::services::{self, emoji};
use crate::theme::{Scheme, alpha, mix, own_color};

use super::icons;
use super::motion::{self, QUICK};
use super::surface;

/// Secondary details. Nothing in the shell is set smaller than this.
pub const SMALL: f32 = 13.0;
pub const BODY: f32 = 15.0;
pub const TITLE: f32 = 19.0;

pub type Items = Vec<Box<dyn Widget>>;

pub fn text(content: impl Into<String>, size: f32, color: Color) -> Text {
    Text::new(content).size(size).color(color)
}

pub fn strong(content: impl Into<String>, size: f32, color: Color) -> Text {
    text(content, size, color).weight(Weight::Medium)
}

/// An icon in the usual, filled style.
pub fn icon(name: &str, size: f32, color: Color) -> Text {
    Text::new(name).font("Amend4 Symbols Fill").size(size).color(color)
}

/// An icon for what is off or not chosen, next to filled ones that are.
pub fn line_icon(name: &str, size: f32, color: Color) -> Text {
    Text::new(name).font("Amend4 Symbols Outline").size(size).color(color)
}

/// An icon on a Material shape.
pub fn badge(name: &str, form: Form, size: f32, fill: Color, ink: Color) -> Rectangle {
    let back = shapes::shape(form, size, 0.0, fill);

    Rectangle::new().width(size).height(size).child(stack_center(size, size, back, icon(name, (size * 0.5).round(), ink)))
}

/// The width of a widget that knows its own, 0 for one that fills its parent.
pub fn width_of(widget: &dyn Widget) -> f32 {
    match widget.width() {
        Size::Fixed(width) => width.ceil(),
        Size::Parent => 0.0,
    }
}

pub fn space(width: f32, height: f32) -> Rectangle {
    Rectangle::new().width(width).height(height)
}

pub fn fill_width(height: f32) -> Rectangle {
    Rectangle::new().width(Parent).height(height)
}

/// A widget given a fixed box to sit in the middle of.
pub fn boxed(width: f32, height: f32, child: impl Widget + 'static) -> Rectangle {
    Rectangle::new().width(width).height(height).align_child(Center, Center).child(child)
}

pub fn at(x: f32, y: f32, child: Rectangle) -> Rectangle {
    let (width, height) = (width_of(&child), height_of(&child));

    Rectangle::new().width(width).height(height).translate(x, y).child(child)
}

/// The same downwards, for what is in something that scrolls. The place is made of space here:
/// amane cuts off where the pointer counts before it shifts things, not after.
pub fn below(y: f32, child: Rectangle) -> Rectangle {
    let (width, height) = (child.width(), height_of(&child));

    Rectangle::new().width(width).height(y + height).padding(Padding { top: y, ..Default::default() }).child(child)
}

pub fn height_of(widget: &dyn Widget) -> f32 {
    match widget.height() {
        Size::Fixed(height) => height.ceil(),
        Size::Parent => 0.0,
    }
}

/// Makes a rectangle clickable and lets the pointer light it up.
pub fn tap(rectangle: Rectangle, id: &str, action: impl Fn() + 'static) -> Rectangle {
    tap_with(rectangle, id, move |button| {
        if button == Button::Left {
            action();
        }
    })
}

pub fn tap_with(rectangle: Rectangle, id: &str, action: impl Fn(Button) + 'static) -> Rectangle {
    let (hovered, held) = (String::from(id), String::from(id));

    rectangle
        .name(id)
        .cursor(Pointer)
        .on_hover(move |inside| motion::set_hovered(&hovered, inside))
        .on_drag(move |_| motion::press(&held))
        .on_click(move |button| {
            motion::release();

            action(button);
        })
}

/// How round a panel is.
pub const SHEET: f32 = 28.0;

/// Between two pieces that are joined, how round they are there, and between two groups.
pub const ROW_GAP: f32 = 3.0;
pub const INNER: f32 = 6.0;
pub const APART: f32 = 8.0;

/// How round a group is. It lies along the edge of a panel, so that both corners turn about one middle.
pub fn corner() -> f32 {
    (SHEET - crate::panels::inset()).clamp(12.0, 20.0)
}

/// On which sides a piece is at the end of its group.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ends {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Ends {
    pub const ALL: Self = Self { left: true, right: true, top: true, bottom: true };

    /// The same for one of several pieces beside each other.
    pub fn beside(self, index: usize, count: usize) -> Self {
        Self { left: self.left && index == 0, right: self.right && index + 1 == count, ..self }
    }

    /// The same for one of several pieces under each other.
    pub fn below(self, index: usize, count: usize) -> Self {
        Self { top: self.top && index == 0, bottom: self.bottom && index + 1 == count, ..self }
    }

    /// Round where the group has a corner, and tight where it goes on.
    pub fn corners(self, outer: f32, inner: f32) -> Corners {
        let corner = |one: bool, other: bool| if one && other { outer } else { inner };

        Corners(
            corner(self.top, self.left),
            corner(self.top, self.right),
            corner(self.bottom, self.left),
            corner(self.bottom, self.right),
        )
    }

    /// The usual corners of a piece that does not change.
    pub fn on(self, rectangle: Rectangle) -> Rectangle {
        self.corners(corner(), INNER).on(rectangle)
    }
}

/// How round the corners are: at the top left and right, then at the bottom left and right.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Corners(pub f32, pub f32, pub f32, pub f32);

impl Corners {
    pub fn all(radius: f32) -> Self {
        Self(radius, radius, radius, radius)
    }

    pub fn on(self, rectangle: Rectangle) -> Rectangle {
        rectangle.radius_top_left(self.0).radius_top_right(self.1).radius_bottom_left(self.2).radius_bottom_right(self.3)
    }

    /// The corners of what lies this far inside.
    pub fn inside(self, by: f32) -> Self {
        let less = |radius: f32| (radius - by).max(0.0);

        Self(less(self.0), less(self.1), less(self.2), less(self.3))
    }
}

/// A corner that tightens while its element is held, as Material buttons do.
pub fn squeezed(id: &str, rest: f32, tight: f32) -> f32 {
    (rest + (tight - rest) * motion::pressed(id)).max(0.0)
}

/// A bar segment, a choice or a row in a group: round where the group ends, tight where it goes on.
pub fn joined(rectangle: Rectangle, (first, last): (bool, bool), outer: f32, inner: f32) -> Rectangle {
    let (left, right) = (if first { outer } else { inner }, if last { outer } else { inner });

    rectangle.radius_top_left(left).radius_bottom_left(left).radius_top_right(right).radius_bottom_right(right)
}

/// Rows that belong together: a small gap between them, and round corners only around the group.
pub fn rows(list: Vec<Rectangle>) -> Column {
    let count = list.len();

    let list = list.into_iter().enumerate().map(|(index, row)| Box::new(Ends::ALL.below(index, count).on(row)) as Box<dyn Widget>);

    Column::new(list.collect()).gap(ROW_GAP).width(Parent)
}

/// A button that is a piece of a group.
pub fn piece(
    id: &str,
    (width, height): (f32, f32),
    ends: Ends,
    (fill, ink): (Color, Color),
    child: impl Widget + 'static,
    action: impl Fn() + 'static,
) -> Rectangle {
    let corners = ends.corners(squeezed(id, corner(), 10.0), squeezed(id, INNER, 4.0));

    let piece = corners.on(Rectangle::new().width(width).height(height)).fill(lit(id, fill, ink));

    tap(piece.align_child(Center, Center).child(child), id, action)
}

/// A list whose rows move to their new places when it changes, and fade in when they are new.
pub struct Sliding {
    place: String,
    rows: Items,
    tall: f32,
}

impl Sliding {
    pub fn new(place: &str) -> Self {
        Self { place: String::from(place), rows: Vec::new(), tall: 0.0 }
    }

    /// Where the next row begins.
    pub fn tall(&self) -> f32 {
        self.tall
    }

    pub fn space(&mut self, height: f32) {
        self.tall += height;
    }

    pub fn row(&mut self, id: &str, height: f32, row: impl Widget + 'static) {
        let name = format!("{} {id}", self.place);

        let top = motion::glide(format!("{name} top"), self.tall, motion::STEADY);
        let here = motion::glide_from(format!("{name} here"), 0.0, 1.0, motion::STEADY);

        self.tall += height;

        let row = fill_width(height).child(Stack::new(vec![Box::new(row) as Box<dyn Widget>]));

        self.rows.push(Box::new(below(top, if here < 1.0 { row.opacity(here) } else { row })));
    }

    pub fn done(self) -> Rectangle {
        fill_width(self.tall.max(1.0)).child(Stack::new(self.rows))
    }
}

/// The corners of a row that is the first or the last of a group. They change with its neighbours.
pub fn grouped(id: &str, rectangle: Rectangle, (first, last): (bool, bool)) -> Rectangle {
    let (top, bottom) = turned(id, (first, last));

    Corners(top, top, bottom, bottom).on(rectangle)
}

/// How round such a row is right now, at the top and at the bottom.
pub fn turned(id: &str, (first, last): (bool, bool)) -> (f32, f32) {
    let now = |side: &str, end: bool| motion::glide(format!("{id} {side} corner"), if end { corner() } else { INNER }, motion::STEADY);

    (now("top", first), now("bottom", last))
}

/// A card on a panel. One card holds one kind of thing.
pub fn group(c: &Scheme, width: impl Into<Size>, height: f32, padding: impl Into<Padding>) -> Rectangle {
    Ends::ALL.on(Rectangle::new().width(width).height(height)).fill(surface::inner(c.surface_container_high)).padding(padding)
}

/// A surface colour with the hover of `id` laid over it.
pub fn lit(id: &str, base: Color, ink: Color) -> Color {
    let amount = motion::hover(id) * 0.1;

    if base.alpha() == 0 { alpha(ink, amount) } else { alpha(mix(alpha(base, 1.0), ink, amount), opacity(base)) }
}

fn opacity(color: Color) -> f32 {
    if color.alpha() == 255 { 1.0 } else { f32::from(color.alpha()) / 255.0 }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Filled,
    Tonal,
    Plain,
}

impl Look {
    pub fn colors(self, c: &Scheme) -> (Color, Color) {
        match self {
            Look::Filled => (c.primary, c.on_primary),
            Look::Tonal => (c.secondary_container, c.on_secondary_container),
            Look::Plain => (Color::TRANSPARENT, c.on_surface),
        }
    }
}

pub fn icon_button(c: &Scheme, id: &str, name: &str, size: f32, look: Look, action: impl Fn() + 'static) -> Rectangle {
    tap(icon_face(c, id, name, size, look), id, action)
}

/// What such a button looks like, for a list that finds out itself where it is clicked.
pub fn icon_face(c: &Scheme, id: &str, name: &str, size: f32, look: Look) -> Rectangle {
    let (fill, ink) = look.colors(c);

    Rectangle::new()
        .width(size)
        .height(size)
        .radius(squeezed(id, tile_corner(size), size * 0.18))
        .fill(lit(id, fill, ink))
        .align_child(Center, Center)
        .child(icon(name, (size * 0.6).round(), ink))
}

/// A button that stays on. It is round while it is on, so the state does not hang on colour.
pub fn icon_toggle(c: &Scheme, id: &str, name: &str, size: f32, on: bool, action: impl Fn() + 'static) -> Rectangle {
    let amount = motion::glide(format!("toggle {id}"), if on { 1.0 } else { 0.0 }, QUICK);
    let round = motion::spring(format!("toggle shape {id}"), if on { 1.0 } else { 0.0 });

    let fill = mix(c.surface_container_highest, c.primary, amount);
    let ink = mix(c.on_surface_variant, c.on_primary, amount);

    let rest = tile_corner(size);

    let symbol = if on { icon(name, (size * 0.55).round(), ink) } else { line_icon(name, (size * 0.55).round(), ink) };

    let button = Rectangle::new()
        .width(size)
        .height(size)
        .radius(squeezed(id, rest + (size / 2.0 - rest) * round, size * 0.18))
        .fill(lit(id, fill, ink))
        .align_child(Center, Center)
        .child(symbol);

    tap(button, id, action)
}

pub const BUTTON: f32 = 40.0;

pub fn button(
    c: &Scheme,
    id: &str,
    name: Option<&str>,
    label: impl Into<String>,
    look: Look,
    action: impl Fn() + 'static,
) -> Rectangle {
    button_in(c, id, name, label, look, 0.0, action)
}

/// The same, and at least this wide.
pub fn button_in(
    c: &Scheme,
    id: &str,
    name: Option<&str>,
    label: impl Into<String>,
    look: Look,
    least: f32,
    action: impl Fn() + 'static,
) -> Rectangle {
    let (fill, ink) = look.colors(c);

    let label = strong(label, BODY, ink);

    // an icon needs less room beside it than text does
    let mut width = width_of(&label) + if name.is_some() { 36.0 } else { 40.0 };
    let mut row: Items = Vec::new();

    if let Some(name) = name {
        row.push(Box::new(icon(name, 20.0, ink)));

        width += 20.0 + 8.0;
    }

    row.push(Box::new(label));

    let button = Rectangle::new()
        .width(width.max(least))
        .height(BUTTON)
        .radius(squeezed(id, corner(), 10.0))
        .fill(lit(id, fill, ink))
        .align_child(Center, Center)
        .child(Row::new(row).gap(8.0).align(Center));

    tap(button, id, action)
}

/// One of several choices that do not fit on a line together.
pub fn choice(c: &Scheme, id: &str, label: &str, chosen: bool, action: impl Fn() + 'static) -> Rectangle {
    let wide = width_of(&strong(label, BODY, c.on_surface)) + 32.0;

    choice_in(c, id, label, chosen, wide, (true, true), action)
}

/// The same in a row where they are one piece, told whether it is the first and the last there.
pub fn choice_in(
    c: &Scheme,
    id: &str,
    label: &str,
    chosen: bool,
    width: f32,
    ends: (bool, bool),
    action: impl Fn() + 'static,
) -> Rectangle {
    const TALL: f32 = 36.0;

    let (fill, ink) = if chosen { (c.primary, c.on_primary) } else { (c.surface_container_highest, c.on_surface_variant) };

    let button = Rectangle::new()
        .width(width)
        .height(TALL)
        .fill(lit(id, fill, ink))
        .align_child(Center, Center)
        .child(strong(label, BODY, ink));

    tap(chosen_round(id, button, ends, chosen, TALL), id, action)
}

/// A piece of a row of choices as tall as this. The chosen one is round, whatever is beside it.
pub fn chosen_round(id: &str, piece: Rectangle, ends: (bool, bool), chosen: bool, tall: f32) -> Rectangle {
    let round = motion::spring(format!("chosen {id}"), if chosen { 1.0 } else { 0.0 });

    let on_the_way = |rest: f32, tight: f32| squeezed(id, rest + (tall / 2.0 - rest) * round, tight);

    joined(piece, ends, on_the_way(corner().min(tall / 2.0), 8.0), on_the_way(INNER, 4.0))
}

pub fn switch(c: &Scheme, id: &str, on: bool, action: impl Fn(bool) + 'static) -> Rectangle {
    let id = format!("switch {id}");

    let amount = motion::glide(id.as_str(), if on { 1.0 } else { 0.0 }, QUICK);
    let place = motion::spring(format!("{id} place"), if on { 1.0 } else { 0.0 });

    let size = 16.0 + 8.0 * place + (12.0 - 8.0 * place) * motion::pressed(&id);

    let knob = Rectangle::new()
        .width(size)
        .height(size)
        .radius(Full)
        .fill(mix(c.outline, c.on_primary, amount))
        .translate(16.0 + 20.0 * place - size / 2.0, 16.0 - size / 2.0)
        .align_child(Center, Center);

    let knob = if on { knob.child(icon(icons::CHECK, 16.0, alpha(c.primary, amount))) } else { knob };

    let track = Rectangle::new()
        .width(52.0)
        .height(32.0)
        .radius(Full)
        .fill(lit(&id, mix(c.surface_container_highest, c.primary, amount), c.on_surface))
        .border(2.0 * (1.0 - amount), c.outline)
        .child(knob);

    tap(track, &id, move || action(!on))
}

/// One choice out of a few: a connected button group, where the chosen one rounds off.
pub fn segmented<T: Copy + PartialEq + 'static>(
    c: &Scheme,
    id: &str,
    options: &[(T, String)],
    chosen: T,
    choose: impl Fn(T) + Clone + 'static,
) -> Rectangle {
    segmented_in(c, id, options, chosen, 0.0, choose)
}

pub fn segmented_in<T: Copy + PartialEq + 'static>(
    c: &Scheme,
    id: &str,
    options: &[(T, String)],
    chosen: T,
    least: f32,
    choose: impl Fn(T) + Clone + 'static,
) -> Rectangle {
    let last = options.len().saturating_sub(1);

    let needed: f32 = options.iter().map(|(_, label)| width_of(&strong(label.as_str(), BODY, c.on_surface)) + 32.0).sum();
    let spare = ((least - needed - ROW_GAP * last as f32) / options.len().max(1) as f32).max(0.0);

    let mut cells: Items = Vec::new();
    let mut total = ROW_GAP * last as f32;

    for (index, (value, label)) in options.iter().enumerate() {
        let name = format!("{id} {label}");

        let on = *value == chosen;

        let amount = motion::glide(format!("segment {name}"), if on { 1.0 } else { 0.0 }, QUICK);
        let fill = mix(c.surface_container_highest, c.primary, amount);
        let ink = mix(c.on_surface_variant, c.on_primary, amount);

        let label = strong(label.as_str(), BODY, ink);
        let width = width_of(&label) + 32.0 + spare;

        total += width;

        let cell = Rectangle::new()
            .width(width)
            .height(BUTTON)
            .fill(lit(&name, fill, ink))
            .align_child(Center, Center)
            .child(label);

        let (value, choose) = (*value, choose.clone());

        let cell = chosen_round(&name, cell, (index == 0, index == last), on, BUTTON);

        cells.push(Box::new(tap(cell, &name, move || choose(value))));
    }

    Rectangle::new().width(total).height(BUTTON).child(Row::new(cells).gap(ROW_GAP))
}

/// How a slider is drawn.
#[derive(Clone, Copy)]
pub struct Track<'a> {
    pub height: f32,
    pub front: Color,
    pub back: Color,
    /// Drawn in the track itself, which then says what the slider is for.
    pub symbol: Option<(&'a str, Color, Color)>,
    /// Ripples the played part, at this many seconds along.
    pub wave: Option<f32>,
    /// Whether the wheel moves it. On a page that scrolls it would catch the wheel on the way.
    pub wheel: bool,
}

pub fn slider(
    c: &Scheme,
    id: &'static str,
    value: f32,
    width: f32,
    height: f32,
    change: impl Fn(f32) + Clone + 'static,
) -> Rectangle {
    let track = Track { height, front: c.primary, back: c.surface_container_highest, symbol: None, wave: None, wheel: true };

    slider_with(id, value, width, track, change)
}

/// The Material slider: a thick track parted by an upright handle.
pub fn slider_with(
    id: &'static str,
    value: f32,
    width: f32,
    track: Track,
    change: impl Fn(f32) + Clone + 'static,
) -> Rectangle {
    const GAP: f32 = 6.0;
    const INNER: f32 = 3.0;

    let height = track.height;

    let held = motion::dragged(id);
    let shown = held.unwrap_or(value).clamp(0.0, 1.0);

    // the handle gets thinner while it is held
    let thick = motion::spring(format!("handle {id}"), if held.is_some() { 2.0 } else { 4.0 }).max(1.0);

    let tall = height + 12.0;
    let middle = 2.0 + (width - 4.0) * shown;
    let top = 6.0;
    let outer = (height / 2.0).min(corner());

    let (before, after) = (middle - 2.0 - GAP, middle + 2.0 + GAP);

    let mut parts: Items = Vec::new();

    if before > 2.0 {
        match track.wave {
            Some(time) if before > 24.0 => {
                let wave = Wave { stroke: height, swing: 2.6, length: 30.0, phase: time * 0.8 };

                parts.push(Box::new(shapes::wavy_line(before, tall, wave, track.front)));
            }
            _ => {
                let filled = Rectangle::new().width(before).height(height).fill(track.front).translate(0.0, top);

                parts.push(Box::new(joined(filled, (true, false), outer.min(before / 2.0), INNER.min(before / 2.0))));
            }
        }
    }

    if width - after > 2.0 {
        let left = width - after;

        let rest = Rectangle::new().width(left).height(height).fill(track.back).translate(after, top);

        parts.push(Box::new(joined(rest, (false, true), outer.min(left / 2.0), INNER.min(left / 2.0))));

        // the end of the way is marked, unless the handle is almost there
        if left > 14.0 {
            let dot = 4.0_f32.min(height);

            parts.push(Box::new(
                Rectangle::new().width(dot).height(dot).radius(Full).fill(track.front).translate(
                    width - dot - (outer - dot / 2.0).clamp(0.0, 8.0),
                    top + (height - dot) / 2.0,
                ),
            ));
        }
    }

    if let Some((symbol, on_front, on_back)) = track.symbol {
        let size = (height * 0.55).round();

        // sits in whichever part of the track has room for it
        let (x, ink) = if before > size + 18.0 { (10.0, on_front) } else { (after + 8.0, on_back) };

        parts.push(Box::new(at(x, top + (height - size - 4.0) / 2.0, boxed(size + 4.0, size + 4.0, icon(symbol, size, ink)))));
    }

    parts.push(Box::new(
        Rectangle::new().width(thick).height(tall).radius(Full).fill(track.front).translate(middle - thick / 2.0, 0.0),
    ));

    let scrolled = change.clone();

    let slider = Rectangle::new()
        .width(width)
        .height(tall)
        .cursor(Pointer)
        .on_drag(move |point| {
            let value = (point.x / width).clamp(0.0, 1.0);

            motion::set_dragged(id, value);

            change(value);
        })
        .child(Stack::new(parts));

    if !track.wheel {
        return slider;
    }

    slider.on_scroll(move |scroll: Scroll| {
        let value = (shown - scroll.y.signum() * 0.05).clamp(0.0, 1.0);

        motion::set_dragged(id, value);

        scrolled(value);
    })
}

/// The rest of a ring or a line, in a faint version of the colour that fills it.
pub fn track(c: &Scheme, front: Color) -> Color {
    mix(c.surface_container_high, front, 0.24)
}

/// A load ring with a rippling edge and its number in the middle. It turns while `moving`,
/// faster under more load.
pub fn load_ring(c: &Scheme, id: &str, value: f32, size: f32, (front, back): (Color, Color), moving: bool) -> Rectangle {
    let shown = motion::level(format!("load {id}"), value.clamp(0.0, 1.0), if moving { 900 } else { 0 }, size * PI);

    let scale = size / 100.0;

    // the speed is fixed: changing it would make the wave jump
    let phase = (motion::seconds(moving) * 0.55).fract();

    let wave = Wave { stroke: 7.0 * scale, swing: 2.8 * scale, length: 25.0 * scale, phase };

    let number = Row::new(children![
        text(format!("{:.0}", value * 100.0), (28.0 * scale).max(BODY), c.on_surface).weight(Weight::SemiBold),
        Rectangle::new().width((13.0 * scale).max(13.0)).height(SMALL + 3.0).align_child(Start, Center).child(strong(
            "%",
            SMALL,
            c.on_surface_variant
        )),
    ])
    .gap(1.0)
    .align(Center);

    Rectangle::new().width(size).height(size).child(Stack::new(children![
        shapes::wavy_ring(size, shown, wave, front, back),
        boxed(size, size, number),
    ]))
}

/// A small plain ring, for where a wave would be too fine to see.
pub fn small_ring(value: f32, size: f32, stroke: f32, front: Color, back: Color) -> Canvas {
    let wave = Wave { stroke, swing: 0.0, length: size, phase: 0.0 };

    shapes::wavy_ring(size, value, wave, front, back)
}

/// A plain progress line, for things that cannot be dragged. A dot marks its end, as on a slider.
pub fn meter(value: f32, width: f32, height: f32, front: Color, back: Color) -> Rectangle {
    let dot = height.min(4.0);

    let filled = (width * value.clamp(0.0, 1.0)).max(height);

    let rest = width - filled - height.min(4.0);
    let end = (height - dot) / 2.0;

    let mut parts: Items = Vec::new();

    if rest > height {
        parts.push(Box::new(Rectangle::new().width(rest).height(height).radius(Full).fill(back).translate(width - rest, 0.0)));

        parts.push(Box::new(
            Rectangle::new().width(dot).height(dot).radius(Full).fill(front).translate(width - end - dot, end),
        ));
    }

    parts.push(Box::new(Rectangle::new().width(filled).height(height).radius(Full).fill(front)));

    Rectangle::new().width(width).height(height).child(Stack::new(parts))
}

/// A title with an optional second line, cut off when there is no room.
pub fn two_lines(c: &Scheme, title: &str, detail: &str) -> Column {
    let mut lines: Items = vec![Box::new(strong(title, BODY, c.on_surface).elide())];

    if !detail.is_empty() {
        lines.push(Box::new(text(detail, SMALL, c.on_surface_variant).elide()));
    }

    Column::new(lines).gap(1.0).width(Parent)
}

/// A selectable row in a list.
pub fn list_row(
    c: &Scheme,
    id: &str,
    selected: bool,
    height: f32,
    child: impl Widget + 'static,
    action: impl Fn(Button) + 'static,
) -> Rectangle {
    let fill = if selected { c.secondary_container } else { lit(id, Color::TRANSPARENT, c.on_surface) };

    tap_with(row_of(height, child).radius(squeezed(id, corner(), 10.0)).fill(fill), id, action)
}

/// A row that is a card of its own, for lists put together with [`rows`], which rounds it.
pub fn card_row(
    c: &Scheme,
    id: &str,
    selected: bool,
    height: f32,
    child: impl Widget + 'static,
    action: impl Fn(Button) + 'static,
) -> Rectangle {
    let base = if selected { c.secondary_container } else { surface::inner(c.surface_container_high) };

    tap_with(row_of(height, child).fill(lit(id, base, c.on_surface)), id, action)
}

fn row_of(height: f32, child: impl Widget + 'static) -> Rectangle {
    fill_width(height)
        .padding(Padding { top: 0.0, right: 14.0, bottom: 0.0, left: 14.0 })
        .align_child(Start, Center)
        .child(child)
}

pub fn spread(left: impl Widget + 'static, right: impl Widget + 'static) -> Row {
    Row::new(children![left, right]).width(Parent).justify(SpaceBetween).align(Center)
}

pub fn field(c: &Scheme, name: Option<&str>, width: impl Into<Size>, height: f32, input: TextInput) -> Rectangle {
    const PAD: f32 = 18.0;

    let mut row: Items = Vec::new();

    if let Some(name) = name {
        row.push(Box::new(icon(name, 22.0, c.on_surface_variant)));
    }

    // all of the box can be pressed, and not only the line of letters in it
    let input = input.size(BODY).color(c.on_surface).reach(PAD, ((height - BODY * 1.3) / 2.0).max(0.0).floor());

    row.push(Box::new(input));

    // it can be joined to a button beside it, which gives it other corners
    Corners::all(corner().min(height / 2.0))
        .on(Rectangle::new().width(width).height(height))
        .fill(c.surface_container_highest)
        .padding(Padding { top: 0.0, right: PAD, bottom: 0.0, left: PAD })
        .align_child(Start, Center)
        .child(Row::new(row).width(Parent).gap(12.0).align(Center))
}

/// What a list says when there is nothing in it: a line of text, and what to do about it.
pub fn empty(c: &Scheme, name: &str, title: &str, detail: &str) -> Rectangle {
    let mark = badge(name, Form::Clover(4), 72.0, c.secondary_container, c.on_secondary_container);

    message(c, mark, title, detail)
}

/// What stands in for something that is on its way.
pub fn waiting(c: &Scheme, title: &str) -> Rectangle {
    let mark = Rectangle::new().width(56.0).height(56.0).child(loader(56.0, c.primary));

    message(c, mark, title, "")
}

fn message(c: &Scheme, mark: Rectangle, title: &str, detail: &str) -> Rectangle {
    let mut lines: Items = vec![Box::new(mark), Box::new(space(1.0, 4.0)), Box::new(strong(title, BODY, c.on_surface))];

    if !detail.is_empty() {
        lines.push(Box::new(text(detail, SMALL, c.on_surface_variant)));
    }

    Rectangle::new()
        .width(Parent)
        .height(Parent)
        .align_child(Center, Center)
        .child(Column::new(lines).gap(6.0).align(Center))
}

/// The Material loading indicator: one shape turning into the next as it goes round.
pub fn loader(size: f32, color: Color) -> Canvas {
    const FORMS: [Form; 7] = [
        Form::Sunny(10),
        Form::Cookie(9),
        Form::Polygon(5),
        Form::Pill,
        Form::Sunny(8),
        Form::Cookie(4),
        Form::Circle,
    ];

    /// Seconds for each shape.
    const EACH: f32 = 0.65;

    let time = motion::seconds(true) / EACH;

    let index = time as usize;

    // changes quickly and then rests in its shape for a moment
    let part = (time.fract() * 1.7).min(1.0);
    let part = part * part * (3.0 - 2.0 * part);

    let turn = (index % 360) as f32 * 90.0 + 90.0 * part + time * 10.0;

    shapes::morph(FORMS[index % FORMS.len()], FORMS[(index + 1) % FORMS.len()], part, size, turn, color)
}

/// The thin edge that keeps a panel apart from a widget of the same colour under it.
pub fn rim(c: &Scheme) -> Color {
    alpha(c.outline_variant, 0.55)
}

thread_local! {
    /// The panel that is being drawn.
    static DRAWN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Draws a panel whose sheet moves from the size it had to the one it needs now.
pub fn sized<T>(panel: impl std::fmt::Debug, draw: impl FnOnce() -> T) -> T {
    DRAWN.set(Some(format!("sheet {panel:?}")));

    let drawn = draw();

    DRAWN.set(None);

    drawn
}

/// The panel is closed, and opens at the size it has then.
pub fn unsized_again() {
    motion::forget_all("sheet ");
}

/// The background of a panel. What belongs together sits on it in a [`group`] or in [`rows`].
pub fn sheet(c: &Scheme, width: f32, height: f32, padding: f32) -> Rectangle {
    let drawn = DRAWN.with_borrow(Clone::clone);

    let now = |side: &str, size: f32| match &drawn {
        Some(panel) => motion::glide(format!("{panel} {side}"), size.round(), motion::QUICK).round(),
        None => size,
    };

    let (wide, tall) = (now("width", width), now("height", height));

    let sheet = paper(c, wide, tall, padding);

    // what is on it has its size already, and is uncovered
    if wide < width.round() || tall < height.round() { sheet.clip() } else { sheet }
}

fn paper(c: &Scheme, width: f32, height: f32, padding: f32) -> Rectangle {
    Rectangle::new()
        .width(width)
        .height(height)
        .radius(SHEET)
        .fill(surface::paint(c, c.surface_container_low))
        .border(1.0, rim(c))
        .on_hover(|_| motion::set_hovered("", true))
        .on_click(|_| {})
        .padding(padding)
}

/// The label of something that only shows an icon: its name, and what else can be done with it.
pub fn label(c: &Scheme, name: &str) -> Rectangle {
    let name = strong(name, SMALL, c.on_surface);

    Rectangle::new()
        .width(width_of(&name) + 24.0)
        .height(30.0)
        .radius(12.0)
        .fill(c.surface_container_highest)
        .border(1.0, rim(c))
        .align_child(Center, Center)
        .child(name)
}

pub fn stack_center(width: f32, height: f32, back: Canvas, front: Text) -> Stack {
    Stack::new(children![back, boxed(width, height, front)]).width(width).height(height)
}

pub fn avatar(c: &Scheme, size: f32) -> Rectangle {
    let account = Account::read();

    let back = Rectangle::new().width(size).height(size).radius(Full).fill(c.primary_container);

    if let Some(path) = &account.picture {
        let picture = Rectangle::new().width(size).height(size).radius(Full).fill(Image::cover(path).thumbnail(256, 256));

        return back.child(picture);
    }

    let ink = c.on_primary_container;

    match account.shown().chars().next().filter(|sign| sign.is_alphanumeric()) {
        Some(letter) => back.align_child(Center, Center).child(strong(letter.to_uppercase().to_string(), (size * 0.46).round(), ink)),
        None => back.align_child(Center, Center).child(icon(icons::PERSON, (size * 0.6).round(), ink)),
    }
}

/// The icon of a program, by the id its windows carry.
pub fn app(c: &Scheme, app: &str, size: f32) -> Rectangle {
    app_tile(c, app, size, tile_corner(size), 0.0)
}

pub fn has_icon(app: &str) -> bool {
    services::app_icon(&held::<Apps>(), app).is_some() || super::tint::drawn(app).is_some()
}

/// How round a tile of this size is.
pub fn tile_corner(size: f32) -> f32 {
    (size * 0.29).round()
}

/// The same with other corners, and standing out by this much, from 0 to 1.
pub fn app_tile(c: &Scheme, app: &str, size: f32, corner: f32, front: f32) -> Rectangle {
    let (plate, ink) = super::tint::accent(c, front);

    if let Some(symbol) = services::own_symbol(app) {
        let tile = Rectangle::new().width(size).height(size).radius(corner).fill(plate);

        return tile.align_child(Center, Center).child(icon(symbol, (size * 0.58).round(), ink));
    }

    match services::app_icon(&held::<Apps>(), app).or_else(|| super::tint::drawn(app)) {
        Some(path) => super::tint::tile(c, &path, size, corner, front),
        None => stand_in_with(c, app, size, corner),
    }
}

/// Only the sign of a program, for a button, which is a plate already.
pub fn app_sign(c: &Scheme, app: &str, size: f32, ink: Color) -> Rectangle {
    if let Some(symbol) = services::own_symbol(app) {
        return boxed(size, size, icon(symbol, size, ink));
    }

    match services::app_icon(&held::<Apps>(), app).or_else(|| super::tint::drawn(app)) {
        Some(path) => super::tint::sign(&path, size, ink),
        None => stand_in(c, app, size),
    }
}

/// Stands in for the icon of a program that has none: its letter, on a colour that stays the same for it.
pub fn stand_in(c: &Scheme, name: &str, size: f32) -> Rectangle {
    stand_in_with(c, name, size, tile_corner(size))
}

fn stand_in_with(c: &Scheme, name: &str, size: f32, corner: f32) -> Rectangle {
    // FNV, as close names have to look different
    let mark = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |mark, byte| (mark ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));

    let plate = own_color(c, (mark >> 17) as usize);

    let letter = services::short_id(name).chars().find(|letter| letter.is_alphanumeric());

    let sign = match letter {
        Some(letter) => text(letter.to_uppercase().to_string(), (size * 0.54).round(), surface::on(plate)).weight(Weight::Bold),
        None => icon(icons::WINDOW, (size * 0.58).round(), surface::on(plate)),
    };

    Rectangle::new().width(size).height(size).radius(corner).fill(plate).align_child(Center, Center).child(sign)
}

/// An emoji in the font from the settings, or None when there is no picture of it.
pub fn emoji(emoji: &Emoji, size: f32) -> Option<Rectangle> {
    emoji_in(emoji::font(&Settings::read().config.emoji_font), emoji, size)
}

pub fn emoji_in(font: Option<&'static EmojiFont>, emoji: &Emoji, size: f32) -> Option<Rectangle> {
    let place = Rectangle::new().width(size).height(size);

    let detail = (size * 2.5) as u32;

    match emoji::picture(font, emoji) {
        emoji::Picture::Ready(path) => Some(place.fill(Image::contain(path).thumbnail(detail, detail).sharp())),
        emoji::Picture::Soon => Some(place),
        emoji::Picture::Never => None,
    }
}

pub fn wifi_icon(strength: u8) -> &'static str {
    match strength {
        0..=10 => icons::SIGNAL_WIFI_0_BAR,
        11..=35 => icons::NETWORK_WIFI_1_BAR,
        36..=60 => icons::NETWORK_WIFI_2_BAR,
        61..=80 => icons::NETWORK_WIFI_3_BAR,
        _ => icons::SIGNAL_WIFI_4_BAR,
    }
}

pub fn volume_icon(volume: u8, muted: bool) -> &'static str {
    match volume {
        _ if muted => icons::VOLUME_OFF,
        0 => icons::VOLUME_MUTE,
        1..=50 => icons::VOLUME_DOWN,
        _ => icons::VOLUME_UP,
    }
}

pub fn microphone_icon(muted: bool) -> &'static str {
    if muted { icons::MIC_OFF } else { icons::MIC }
}

pub fn battery_icon(percent: u8, charging: bool) -> &'static str {
    match percent {
        _ if charging => icons::BATTERY_CHARGING_FULL,
        0..=10 => icons::BATTERY_ALERT,
        11..=30 => icons::BATTERY_1_BAR,
        31..=55 => icons::BATTERY_3_BAR,
        56..=85 => icons::BATTERY_5_BAR,
        _ => icons::BATTERY_FULL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // amane panics when a rectangle is rounded both as a whole and by corner
    #[test]
    fn cards_can_be_grouped() {
        let c = crate::theme::ready_made("nord", crate::config::Mode::Dark).expect("the scheme is there");

        let card = |id: &str| card_row(&c, id, false, 52.0, space(1.0, 1.0), |_| {});

        rows(vec![card("one"), card("two"), card("three")]);
    }
}
