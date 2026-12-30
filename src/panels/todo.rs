//! The to-do list, on a panel of its own and on the desktop.

use std::collections::HashMap;

use amane::{
    Center, Color, Column, Full, Padding, Parent, Rectangle, Row, Service, Stack, Start, TextInput, Widget, children,
};
use chrono::{Local, NaiveDate};

use crate::config::keep;
use crate::i18n::t;
use crate::services::clock::Clock;
use crate::services::held::shared;
use crate::services::todo::{Task, Todo, parse};
use crate::theme::{Scheme, alpha, mix};
use crate::ui::motion::{self, QUICK, glide, spring};
use crate::ui::shapes::{self, Form};
use crate::ui::{self, BODY, Items, Look, SMALL, Sliding, icon, icons, strong, tap, text};

const WIDTH: f32 = 400.0;

const FIELD: f32 = 48.0;
const HEADING: f32 = 32.0;

/// The buttons at the end of a line are all of one size and stand under each other.
const BUTTON: f32 = 32.0;

/// The space at the ends of a row, which is the same as above and below what is in it.
const SIDE: f32 = 6.0;

/// The sign in front of a task.
const SIGN: f32 = 28.0;

/// The text of a task: this many lines, and the space around it.
const LINES: usize = 3;
const AROUND: f32 = 22.0;
const GAP: f32 = 10.0;

/// What is being typed, by the place of the list.
#[derive(Default)]
pub struct Typing {
    /// The task whose text is a field right now.
    edited: Option<(&'static str, u32)>,
    typed: HashMap<&'static str, String>,
}

shared!(Typing);

impl Service for Typing {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub fn reset() {
    Typing::write().edited = None;
}

/// Leaves the text that is being changed. Says whether there was one.
pub fn back() -> bool {
    Typing::read().edited.is_some() && Typing::write().edited.take().is_some()
}

pub fn view(c: &Scheme, room: f32) -> Rectangle {
    let padding = super::inset();

    let inside = WIDTH - padding * 2.0;

    let head = padding * 2.0 + FIELD + GAP;

    let (list, tall) = tasks(c, "panel", inside, room - head);

    ui::sheet(c, WIDTH, head + tall, padding).child(
        Column::new(children![field(c, "panel", true), Rectangle::new().width(Parent).height(tall).child(Column::new(vec![list]).width(Parent).height(Parent))]).gap(GAP).width(Parent),
    )
}

/// The room the words take that stand in for an empty list.
const EMPTY: f32 = 132.0;

/// The list as a card on the desktop, as large as it was made.
pub fn card(c: &Scheme, place: &'static str, (width, height): (f32, f32)) -> Column {
    let room = height - FIELD - GAP;

    let (list, _) = tasks(c, place, width, room);

    Column::new(children![
        field(c, place, false),
        Rectangle::new().width(Parent).height(room).child(Column::new(vec![list]).width(Parent).height(Parent)),
    ])
    .gap(GAP)
    .width(Parent)
}

fn field(c: &Scheme, place: &'static str, focused: bool) -> Rectangle {
    let input = keep(&format!("todo {place}"));

    let typed = Typing::read().typed.get(place).cloned().unwrap_or_default();

    let add = move |typed: &str| {
        Todo::add(typed);

        TextInput::set_text(input, "");

        Typing::write().typed.remove(place);
    };

    let field = TextInput::new(input)
        .placeholder(t("New task", "Новое дело"))
        .size(BODY)
        .color(c.on_surface)
        .reach(18.0, 12.0)
        .on_change(move |typed| drop(Typing::write().typed.insert(place, typed)))
        .on_submit(move |typed| add(&typed));

    let field = if focused { super::typed_into(field) } else { field };

    // what was understood as a time stands beside it before it is added
    let due = parse(&typed, Local::now().naive_local()).1.map(|due| due.text(Local::now().date_naive()));

    let mut row: Items = vec![Box::new(ui::fill_width(24.0).align_child(Start, Center).child(field))];

    if let Some(due) = due {
        row.push(Box::new(chip(c, icons::SCHEDULE, &due, (c.secondary_container, c.on_secondary_container))));
    }

    let written = !typed.trim().is_empty();

    let id = format!("todo {place} add");

    let on = glide(format!("{id} on"), if written { 1.0 } else { 0.0 }, QUICK);

    let (fill, ink) = (mix(c.surface_container_high, c.primary, on), mix(c.on_surface_variant, c.on_primary, on));

    let button = Rectangle::new()
        .width(FIELD - 10.0)
        .height(FIELD - 10.0)
        .radius(ui::squeezed(&id, 12.0 + 7.0 * on, 9.0))
        .fill(ui::lit(&id, fill, ink))
        .align_child(Center, Center)
        .child(icon(icons::ADD, 22.0, ink));

    row.push(Box::new(tap(button, &id, move || add(&typed))));

    ui::fill_width(FIELD)
        .radius(ui::corner())
        .fill(ui::surface::inner(c.surface_container_highest))
        .padding(Padding { left: 18.0, right: 5.0, ..Default::default() })
        .align_child(Start, Center)
        .child(Row::new(row).gap(8.0).align(Center).width(Parent))
}

fn chip(_: &Scheme, symbol: &str, label: &str, (fill, ink): (Color, Color)) -> Rectangle {
    let label = strong(label, SMALL, ink);

    Rectangle::new()
        .width(ui::width_of(&label) + 14.0 + 4.0 + 16.0)
        .height(24.0)
        .radius(8.0)
        .fill(fill)
        .align_child(Center, Center)
        .child(Row::new(children![icon(symbol, 14.0, ink), label]).gap(4.0).align(Center))
}

/// The groups the list falls into.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Late,
    Today,
    Later,
    Someday,
    Done,
}

impl Part {
    fn of(task: &Task, now: chrono::NaiveDateTime) -> Self {
        match task.due {
            _ if task.done => Part::Done,
            None => Part::Someday,
            Some(due) if due.is_past(now) => Part::Late,
            Some(due) if due.date() == now.date() => Part::Today,
            Some(_) => Part::Later,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Part::Late => t("Late", "Просрочено"),
            Part::Today => t("Today", "Сегодня"),
            Part::Later => t("Later", "Позже"),
            Part::Someday => t("No date", "Без даты"),
            Part::Done => t("Done", "Готово"),
        }
    }

    /// The sign of its tasks. The less time there is, the more points it has.
    fn sign(self, c: &Scheme) -> (Form, Color, Color) {
        match self {
            Part::Late => (Form::Sunny(8), c.error, c.on_error),
            Part::Today => (Form::Cookie(4), c.primary, c.on_primary),
            Part::Later => (Form::Polygon(5), c.tertiary, c.on_tertiary),
            Part::Someday => (Form::Circle, c.outline, c.surface),
            Part::Done => (Form::Cookie(9), c.primary, c.on_primary),
        }
    }
}

/// All the tasks in their groups, and how tall that is where there is only so much room.
fn tasks(c: &Scheme, place: &'static str, width: f32, room: f32) -> (Box<dyn Widget>, f32) {
    let todo = Todo::read();
    let now = Clock::read().now.naive_local();

    let sorted = todo.sorted();

    if sorted.is_empty() {
        return (Box::new(ui::empty(c, icons::CHECKLIST, t("Nothing to do", "Дел нет"), "")), EMPTY.min(room));
    }

    let parts: Vec<Part> = sorted.iter().map(|task| Part::of(task, now)).collect();

    // one group needs no name, unless the name says something
    let named = parts.iter().any(|part| *part != parts[0]) || matches!(parts[0], Part::Late | Part::Done);

    let mut list = Sliding::new(&format!("todo {place}"));

    for (index, (task, part)) in sorted.iter().zip(&parts).enumerate() {
        let first = index == 0 || parts[index - 1] != *part;
        let last = parts.get(index + 1) != Some(part);

        if first && named {
            list.space(if index == 0 { 0.0 } else { 6.0 });

            list.row(&format!("heading {}", part.name()), HEADING, heading(c, place, *part));
        } else if !first {
            list.space(ui::ROW_GAP);
        }

        let (row, height) = row(c, place, task, *part, width);

        list.row(&format!("task {}", task.id), height, ui::grouped(&format!("todo {place} {}", task.id), row, (first, last)));
    }

    let tall = list.tall().max(EMPTY).min(room);

    (Box::new(ui::scroll::rounded(c, keep(&format!("todo list {place}")), (width, tall), ui::corner(), 0.0, list.done())), tall)
}

/// What is due on one day, and how tall that is.
pub fn of_day(c: &Scheme, day: NaiveDate, width: f32) -> (Rectangle, f32) {
    const MOST: usize = 4;

    let todo = Todo::read();
    let now = Clock::read().now.naive_local();

    let due: Vec<&Task> = todo.sorted().into_iter().filter(|task| task.due.is_some_and(|due| due.date() == day)).take(MOST).collect();

    let mut list = Sliding::new("todo calendar");

    for (index, task) in due.iter().enumerate() {
        if index > 0 {
            list.space(ui::ROW_GAP);
        }

        let (row, height) = row(c, "calendar", task, Part::of(task, now), width);

        let ends = (index == 0, index + 1 == due.len());

        list.row(&format!("task {}", task.id), height, ui::grouped(&format!("todo calendar {}", task.id), row, ends));
    }

    let tall = list.tall();

    (list.done(), tall)
}

fn heading(c: &Scheme, place: &str, part: Part) -> Rectangle {
    let name = strong(part.name(), SMALL, if part == Part::Late { c.error } else { c.on_surface_variant });

    let mut row: Items = vec![Box::new(ui::fill_width(20.0).align_child(Start, Center).child(name))];

    if part == Part::Done {
        row.push(Box::new(ui::icon_button(c, &format!("todo {place} clear"), icons::DELETE_SWEEP, BUTTON, Look::Plain, Todo::clear_done)));
    }

    ui::fill_width(HEADING)
        .padding(Padding { left: SIDE + 2.0, right: SIDE, ..Default::default() })
        .align_child(Start, Center)
        .child(Row::new(row).align(Center).width(Parent))
}

fn row(c: &Scheme, place: &'static str, task: &Task, part: Part, width: f32) -> (Rectangle, f32) {
    let id = format!("todo {place} row {}", task.id);
    let number = task.id;

    let done = glide(format!("{id} done"), if task.done { 1.0 } else { 0.0 }, QUICK);

    let near = glide(format!("{id} near"), if motion::is_over(&id) { 1.0 } else { 0.0 }, QUICK);

    let mark = mark(c, &id, part, near, move || Todo::toggle(number));

    let inside = width - (SIDE + 2.0) - SIGN - 12.0 - 8.0 - BUTTON - SIDE;

    let edited = Typing::read().edited == Some((place, number));

    let mut lines: Items = Vec::new();
    let mut tall;

    if edited {
        let input = keep(&format!("todo {place} edit"));

        let field = TextInput::new(input).focused().size(BODY).color(c.on_surface).on_submit(move |typed| {
            Todo::edit(number, &typed);

            Typing::write().edited = None;
        });

        tall = 22.0;

        lines.push(Box::new(ui::fill_width(tall).align_child(Start, Center).child(field)));
    } else {
        let words = crossed(c, &task.text, inside, done);

        tall = ui::height_of(&words);

        lines.push(Box::new(words));
    }

    if let Some(due) = task.due.filter(|_| !task.done) {
        let colors = match part {
            Part::Late => (c.error_container, c.on_error_container),
            Part::Today => (c.primary_container, c.on_primary_container),
            _ => (c.surface_container_highest, c.on_surface_variant),
        };

        let name = format!("{id} due");

        // a click takes the time off again
        let chip = chip(c, icons::SCHEDULE, &due.text(Local::now().date_naive()), colors);

        lines.push(Box::new(tap(chip, &name, move || Todo::undated(number))));

        tall += 6.0 + 24.0;
    }

    let height = tall + AROUND;

    let words = Rectangle::new().width(inside).height(tall).child(Column::new(lines).gap(6.0).width(Parent));

    let words = tap(words, &format!("{id} text"), move || {
        TextInput::set_text(keep(&format!("todo {place} edit")), &words_of(number));

        Typing::write().edited = Some((place, number));
    });

    let delete = ui::icon_button(c, &format!("{id} delete"), icons::DELETE, BUTTON, Look::Plain, move || Todo::remove(number));

    let hovered = id.clone();

    let row = ui::fill_width(height)
        .fill(mix(ui::surface::inner(c.surface_container_high), c.on_surface, 0.06 * near))
        .padding(Padding { left: SIDE + 2.0, right: SIDE, ..Default::default() })
        .align_child(Start, Center)
        .name(&id)
        .on_hover(move |inside| motion::set_over(&hovered, inside))
        .child(Row::new(children![mark, ui::space(12.0, 1.0), words, ui::space(8.0, 1.0), delete.opacity(near)]).align(Center).width(Parent));

    (row, height)
}

/// The sign in front of a task, which turns into a tick under the pointer and stays one when the
/// task is done.
fn mark(c: &Scheme, row: &str, part: Part, near: f32, act: impl Fn() + 'static) -> Rectangle {
    let id = format!("{row} mark");

    let (form, fill, ink) = part.sign(c);

    // from the form it had before to the one it has now
    let kind = format!("{part:?}");
    let new = motion::fresh(&id, &kind);

    let over = motion::hover(&id);

    let tick = if part == Part::Done { 1.0 } else { near };

    // it opens up to hold the tick
    let size = SIGN * (0.6 + 0.4 * spring(format!("{id} open"), if part == Part::Done { 1.0 } else { near })) * (1.0 - 0.12 * (new * std::f32::consts::PI).sin());

    let back = shapes::shape(form, size, spring(format!("{id} turn"), if part == Part::Done { 40.0 } else { over * 45.0 }), {
        mix(motion::color(&format!("{id} fill"), fill), c.primary, if part == Part::Done { 0.0 } else { over * 0.25 })
    });

    let mut layers: Items = vec![Box::new(ui::boxed(SIGN, SIGN, ui::boxed(size, size, back)))];

    if tick > 0.0 {
        layers.push(Box::new(ui::boxed(SIGN, SIGN, icon(icons::CHECK, 18.0, alpha(ink, tick)))));
    }

    tap(Rectangle::new().width(SIGN).height(SIGN).child(Stack::new(layers)), &id, act)
}

/// The words of a task, which are crossed out line by line as it gets done.
fn crossed(c: &Scheme, words: &str, width: f32, done: f32) -> Rectangle {
    let ink = mix(c.on_surface, c.on_surface_variant, done);

    let measure = |words: &str| ui::width_of(&text(words, BODY, ink));

    let mut rows = super::media::broken(words, width, measure);

    // the last line that fits ends in dots
    if rows.len() > LINES {
        let rest: Vec<String> = rows.drain(LINES - 1..).map(|(row, _)| row).collect();

        rows.push((rest.join(" "), width));
    }

    let one = ui::height_of(&text("x", BODY, ink)).ceil();

    let whole: f32 = rows.iter().map(|(_, wide)| wide.min(width)).sum();

    let mut crossed = whole * done;

    let mut layers: Items = Vec::new();

    for (index, (row, wide)) in rows.iter().enumerate() {
        let top = index as f32 * one;

        layers.push(Box::new(Rectangle::new().width(width).height(one).translate(0.0, top).child(text(row.as_str(), BODY, ink).elide())));

        let line = crossed.clamp(0.0, wide.min(width));

        crossed -= wide.min(width);

        if line > 0.5 {
            layers.push(Box::new(Rectangle::new().width(line).height(1.5).radius(Full).fill(ink).translate(0.0, top + (one / 2.0).round())));
        }
    }

    Rectangle::new().width(width).height(one * rows.len().max(1) as f32).child(Stack::new(layers))
}

/// The text of a task as it goes into the field.
fn words_of(id: u32) -> String {
    Todo::read().tasks.iter().find(|task| task.id == id).map(|task| task.text.clone()).unwrap_or_default()
}
