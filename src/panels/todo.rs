//! The to-do list, on a panel of its own and on the desktop.

use std::collections::HashMap;

use amane::{
    Center, Color, Column, Full, Padding, Parent, Rectangle, Row, ScrollArea, Service, Stack, Start, TextInput, Widget, children,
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
const HEADING: f32 = 30.0;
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

    let (list, tall) = tasks(c, "panel", inside);

    let head = padding * 2.0 + FIELD + GAP;
    let tall = tall.max(EMPTY).min(room - head);

    ui::sheet(c, WIDTH, head + tall, padding).child(
        Column::new(children![field(c, "panel", true), Rectangle::new().width(Parent).height(tall).child(Column::new(vec![list]).width(Parent).height(Parent))]).gap(GAP).width(Parent),
    )
}

/// The room the words take that stand in for an empty list.
const EMPTY: f32 = 132.0;

/// The list as a card on the desktop, as large as it was made.
pub fn card(c: &Scheme, place: &'static str, (width, height): (f32, f32)) -> Column {
    let (list, _) = tasks(c, place, width);

    Column::new(children![
        field(c, place, false),
        Rectangle::new().width(Parent).height(height - FIELD - GAP).child(Column::new(vec![list]).width(Parent).height(Parent)),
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
        .on_change(move |typed| drop(Typing::write().typed.insert(place, typed)))
        .on_submit(move |typed| add(&typed));

    let field = if focused { field.focused() } else { field };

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
        .radius(ui::squeezed(&id, 12.0 + 7.0 * (1.0 - on), 9.0))
        .fill(ui::lit(&id, fill, ink))
        .align_child(Center, Center)
        .child(icon(icons::ADD, 22.0, ink));

    row.push(Box::new(tap(button, &id, move || add(&typed))));

    ui::fill_width(FIELD)
        .radius(Full)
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
#[derive(Clone, Copy, PartialEq)]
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
}

/// All the tasks in their groups, and how tall that is.
fn tasks(c: &Scheme, place: &'static str, width: f32) -> (Box<dyn Widget>, f32) {
    let todo = Todo::read();
    let now = Clock::read().now.naive_local();

    let sorted = todo.sorted();

    if sorted.is_empty() {
        return (Box::new(ui::empty(c, icons::CHECKLIST, t("Nothing to do", "Дел нет"), "")), EMPTY);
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

    let tall = list.tall();

    (Box::new(ScrollArea::new(keep(&format!("todo list {place}")), list.done())), tall)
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
        row.push(Box::new(ui::icon_button(c, &format!("todo {place} clear"), icons::DELETE_SWEEP, 28.0, Look::Plain, Todo::clear_done)));
    }

    ui::fill_width(HEADING)
        .padding(Padding { left: 6.0, right: 6.0, ..Default::default() })
        .align_child(Start, Center)
        .child(Row::new(row).align(Center).width(Parent))
}

fn row(c: &Scheme, place: &'static str, task: &Task, part: Part, width: f32) -> (Rectangle, f32) {
    const BOX: f32 = 26.0;
    const LINES: usize = 3;
    const BUTTON: f32 = 32.0;

    let id = format!("todo {place} row {}", task.id);
    let number = task.id;

    let done = glide(format!("{id} done"), if task.done { 1.0 } else { 0.0 }, QUICK);
    let form = spring(format!("{id} form"), if task.done { 1.0 } else { 0.0 });

    // round while it is open, and a cookie with a tick once it is done
    let ring = if part == Part::Late { c.error } else { c.outline };

    let check = format!("{id} check");

    let mut mark: Items = vec![
        Box::new(shapes::morph(Form::Circle, Form::Cookie(9), form.clamp(0.0, 1.0), BOX, 0.0, mix(ring, c.primary, done))),
        Box::new(ui::boxed(
            BOX,
            BOX,
            Rectangle::new().width((BOX - 5.0) * (1.0 - done)).height((BOX - 5.0) * (1.0 - done)).radius(Full).fill(ui::lit(
                &check,
                c.surface_container_high,
                c.on_surface,
            )),
        )),
    ];

    if done > 0.0 {
        mark.push(Box::new(ui::boxed(BOX, BOX, icon(icons::CHECK, 18.0, alpha(c.on_primary, done)))));
    }

    let mark = tap(Rectangle::new().width(BOX).height(BOX).child(Stack::new(mark)), &check, move || Todo::toggle(number));

    let inside = width - 14.0 - BOX - 12.0 - BUTTON - 8.0;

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
        let words = text(task.text.as_str(), BODY, mix(c.on_surface, c.on_surface_variant, done)).wrap();

        let one = ui::height_of(&text("x", BODY, c.on_surface));

        tall = words.height_in(inside).min(one * LINES as f32).max(one).ceil();

        lines.push(Box::new(ui::fill_width(tall).child(words.max_lines(LINES).elide())));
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

    let height = tall + 22.0;

    let words = Rectangle::new().width(inside).height(tall).child(Column::new(lines).gap(6.0).width(Parent));

    let words = tap(words, &format!("{id} text"), move || {
        TextInput::set_text(keep(&format!("todo {place} edit")), &words_of(number));

        Typing::write().edited = Some((place, number));
    });

    let shown = glide(format!("{id} shown"), if motion::is_over(&id) { 1.0 } else { 0.0 }, QUICK);

    let delete = ui::icon_button(c, &format!("{id} delete"), icons::DELETE, BUTTON, Look::Plain, move || Todo::remove(number));

    let hovered = id.clone();

    let row = ui::fill_width(height)
        .fill(mix(ui::surface::inner(c.surface_container_high), c.on_surface, 0.06 * shown))
        .padding(Padding { left: 14.0, right: 8.0, ..Default::default() })
        .align_child(Start, Center)
        .on_hover(move |inside| motion::set_over(&hovered, inside))
        .child(Row::new(children![mark, words, delete.opacity(shown)]).gap(12.0).align(Center).width(Parent));

    (row, height)
}

/// The text of a task as it goes into the field.
fn words_of(id: u32) -> String {
    Todo::read().tasks.iter().find(|task| task.id == id).map(|task| task.text.clone()).unwrap_or_default()
}
