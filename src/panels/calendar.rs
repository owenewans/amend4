//! A month at a glance, the day that was picked in it, and the running timers.

use std::collections::HashSet;
use std::time::Duration;

use amane::{Center, Color, Column, End, Full, Parent, Rectangle, Row, Scroll, Service, Stack, Start, Weight, children};
use chrono::{Datelike, Days, Months, NaiveDate};

use crate::config::Settings;
use crate::i18n::{self, plural, t};
use crate::services::clock::Clock;
use crate::services::held::shared;
use crate::services::timers::{Timer, Timers, length_text};
use crate::services::todo::{Due, Todo};
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, alpha};
use crate::ui::motion::spring;
use crate::ui::shapes::{self, Form};
use crate::ui::{self, APART, BODY, Items, Look, SMALL, TITLE, icon, icons, joined, lit, squeezed, strong, tap, text};
use crate::windows;

const HEADER: f32 = 40.0;
const WEEKDAYS: f32 = 26.0;
const WEEK: f32 = 38.0;

/// Around the days, inside their card.
const EDGE: f32 = 8.0;

/// Between the heading and the card with the days.
const GAP: f32 = 8.0;

pub const HEIGHT: f32 = HEADER + GAP + EDGE * 2.0 + WEEKDAYS + WEEK * 6.0;

/// How many months away from this one the calendar was turned, and the day that was clicked.
#[derive(Default)]
pub struct Turned {
    months: i32,
    picked: Option<NaiveDate>,
}

shared!(Turned);

impl Service for Turned {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub fn reset() {
    *Turned::write() = Turned::default();
}

fn turn(by: i32) {
    let mut turned = Turned::write();

    turned.months = (turned.months + by).clamp(-1200, 1200);
}

/// Shows a day in the panel, and the month it is in.
pub fn pick(day: NaiveDate) {
    let today = Clock::read().now.date_naive();

    let mut turned = Turned::write();

    turned.months = (day.year() - today.year()) * 12 + day.month() as i32 - today.month() as i32;
    turned.picked = Some(day);
}

fn shown_month(today: NaiveDate, turned: i32) -> NaiveDate {
    let first = today.with_day(1).unwrap_or(today);

    let months = Months::new(turned.unsigned_abs());

    let month = if turned < 0 { first.checked_sub_months(months) } else { first.checked_add_months(months) };

    month.unwrap_or(first)
}

/// The day in the top left cell: the start of the week the month begins in.
fn first_cell(month: NaiveDate, monday_first: bool) -> NaiveDate {
    let weekday = month.weekday();

    let before = if monday_first { weekday.num_days_from_monday() } else { weekday.num_days_from_sunday() };

    month.checked_sub_days(Days::new(u64::from(before))).unwrap_or(month)
}

/// The month with its heading. What a click on a day does depends on where the calendar is.
pub fn month(c: &Scheme, place: &str, width: f32, choose: fn(NaiveDate)) -> Rectangle {
    let today = Clock::read().now.date_naive();
    let turned = Turned::read();
    let monday_first = Settings::read().config.monday_first;

    let month = shown_month(today, turned.months);

    // the mark belongs to the panel that tells about the day
    let picked = turned.picked.filter(|_| Panels::read().is_open(Panel::Calendar));

    let title = format!("{} {}", i18n::month(month.month()), month.year());

    let mut header: Items = vec![Box::new(
        ui::fill_width(HEADER)
            .padding(amane::Padding { left: 6.0, ..Default::default() })
            .align_child(Start, Center)
            .child(strong(title, TITLE, c.on_surface).elide()),
    )];

    if turned.months != 0 {
        header.push(Box::new(ui::icon_button(c, &format!("{place} today"), icons::TODAY, 36.0, Look::Tonal, reset)));
    }

    header.push(Box::new(
        Row::new(children![
            arrow(c, &format!("{place} earlier"), icons::CHEVRON_LEFT, true, || turn(-1)),
            arrow(c, &format!("{place} later"), icons::CHEVRON_RIGHT, false, || turn(1)),
        ])
        .gap(2.0),
    ));

    let cell = ((width - EDGE * 2.0) / 7.0).floor();

    let mut weekdays: Items = Vec::new();

    for column in 0..7 {
        let weekday = if monday_first { column } else { (column + 6) % 7 };

        let ink = if weekday >= 5 { c.tertiary } else { c.on_surface_variant };

        weekdays.push(Box::new(ui::boxed(cell, WEEKDAYS, strong(i18n::weekday(weekday), SMALL, ink))));
    }

    // the days something is still to be done on
    let busy: HashSet<NaiveDate> =
        Todo::read().tasks.iter().filter(|task| !task.done).filter_map(|task| task.due.map(Due::date)).collect();

    let mut rows: Items = vec![Box::new(Row::new(weekdays))];

    let mut day = first_cell(month, monday_first);

    for _ in 0..6 {
        let mut week: Items = Vec::new();

        for _ in 0..7 {
            week.push(Box::new(day_cell(c, place, day, (month, today, picked), busy.contains(&day), cell, choose)));

            day = day.succ_opt().unwrap_or(day);
        }

        rows.push(Box::new(Row::new(week)));
    }

    // the last few pixels a seventh cannot share go to both sides
    let side = (width - cell * 7.0) / 2.0;

    let days = ui::group(
        c,
        width,
        HEIGHT - HEADER - GAP,
        amane::Padding { top: EDGE, right: 0.0, bottom: EDGE, left: side },
    )
    .child(Column::new(rows));

    Rectangle::new()
        .width(width)
        .height(HEIGHT)
        .on_scroll(|scroll: Scroll| turn(if scroll.y > 0.0 { 1 } else { -1 }))
        .child(Column::new(children![Row::new(header).gap(6.0).width(Parent).align(Center), days]).gap(GAP).width(Parent))
}

/// Half of the pair that turns the months.
fn arrow(c: &Scheme, id: &str, symbol: &str, first: bool, action: fn()) -> Rectangle {
    let half = Rectangle::new()
        .width(38.0)
        .height(36.0)
        .fill(lit(id, c.surface_container_highest, c.on_surface))
        .align_child(Center, Center)
        .child(icon(symbol, 22.0, c.on_surface));

    tap(joined(half, (first, !first), squeezed(id, ui::corner(), 10.0), squeezed(id, ui::INNER, 4.0)), id, action)
}

fn day_cell(
    c: &Scheme,
    place: &str,
    day: NaiveDate,
    (month, today, picked): (NaiveDate, NaiveDate, Option<NaiveDate>),
    busy: bool,
    width: f32,
    choose: fn(NaiveDate),
) -> Rectangle {
    const MARK: f32 = 34.0;
    const DOT: f32 = 5.0;

    let id = format!("{place} day {day}");

    let number = day.day().to_string();

    let weekend = day.weekday().num_days_from_monday() >= 5;
    let inside = day.month() == month.month();

    let (ink, fill) = match () {
        () if day == today => (c.on_primary, Color::TRANSPARENT),
        () if picked == Some(day) => (c.on_secondary_container, c.secondary_container),
        () if !inside => (alpha(c.on_surface_variant, 0.6), Color::TRANSPARENT),
        () if weekend => (c.tertiary, Color::TRANSPARENT),
        () => (c.on_surface, Color::TRANSPARENT),
    };

    let number = if inside { strong(number, BODY, ink) } else { text(number, BODY, ink) };

    let mark = Rectangle::new().width(MARK).height(MARK).radius(squeezed(&id, 12.0, 8.0)).fill(lit(&id, fill, c.on_surface));

    let mark = if day == today {
        mark.child(ui::stack_center(MARK, MARK, shapes::shape(Form::Cookie(9), MARK, 0.0, c.primary), number))
    } else {
        mark.align_child(Center, Center).child(number)
    };

    let there = spring(format!("{id} busy"), if busy { 1.0 } else { 0.0 }).max(0.0);

    let dot = Rectangle::new().width(DOT * there).height(DOT * there).radius(Full).fill(if day == today { c.on_primary } else { c.primary });

    let low = Rectangle::new().width(MARK).height(MARK).padding(amane::Padding { bottom: 4.0, ..Default::default() }).align_child(Center, End).child(dot);

    // the whole cell takes the click, not just the mark in it
    tap(ui::boxed(width, WEEK, Stack::new(children![mark, low]).width(MARK).height(MARK)), &id, move || choose(day))
}

/// How far a day is from today, in words.
fn away(days: i64) -> String {
    let count = |days: i64| {
        let days = days.unsigned_abs();

        format!("{days} {}", t(if days == 1 { "day" } else { "days" }, plural(days, "день", "дня", "дней")))
    };

    match days {
        1 => String::from(t("tomorrow", "завтра")),
        -1 => String::from(t("yesterday", "вчера")),
        0.. => format!("{} {}", t("in", "через"), count(days)),
        _ => format!("{} {}", count(days), t("ago", "назад")),
    }
}

/// The picked day in large, with what a grid of numbers leaves out.
fn headline(c: &Scheme, width: f32) -> Rectangle {
    const MARK: f32 = 72.0;

    let today = Clock::read().now.date_naive();
    let day = Turned::read().picked.unwrap_or(today);

    let number = text(day.day().to_string(), 30.0, c.on_primary).weight(Weight::Bold);

    let week = format!("{} {}", t("Week", "Неделя"), day.iso_week().week());

    let days = (day - today).num_days();

    let last = if days == 0 { week } else { format!("{week}, {}", away(days)) };

    let words = Column::new(children![
        strong(i18n::whole_weekday(day.weekday().num_days_from_monday()), TITLE, c.on_primary_container),
        text(format!("{} {}", i18n::day_month(day.day(), day.month()), day.year()), BODY, c.on_primary_container),
        text(last, SMALL, c.on_primary_container),
    ])
    .gap(2.0);

    ui::group(c, width, HEADLINE, 14.0).fill(c.primary_container).align_child(Start, Center).child(
        Row::new(children![ui::stack_center(MARK, MARK, shapes::shape(Form::Cookie(12), MARK, 0.0, c.primary), number), words])
            .gap(16.0)
            .align(Center),
    )
}

const HEADLINE: f32 = 100.0;

fn timer_row(c: &Scheme, timer: &Timer) -> Row {
    let id = timer.id;

    let symbol = if timer.running() { icons::PAUSE } else { icons::PLAY_ARROW };

    let name = if timer.label.is_empty() { length_text(timer.total) } else { timer.label.clone() };

    let part = timer.left().as_secs_f32() / timer.total.as_secs_f32().max(1.0);

    let button = format!("timer pause {id}");

    let toggle = Rectangle::new().width(TIMER).height(TIMER).radius(Full).fill(lit(&button, Color::TRANSPARENT, c.on_surface));

    let toggle = toggle.child(Stack::new(children![
        ui::small_ring(part, TIMER, 4.0, c.primary, c.surface_container_highest),
        ui::boxed(TIMER, TIMER, icon(symbol, 22.0, c.on_surface)),
    ]));

    Row::new(children![
        tap(toggle, &button, move || Timers::toggle(id)),
        Column::new(children![
            strong(length_text(timer.left()), TITLE, c.on_surface),
            text(name, SMALL, c.on_surface_variant).elide(),
        ])
        .width(Parent),
        ui::icon_button(c, &format!("timer remove {id}"), icons::CLOSE, 36.0, Look::Plain, move || Timers::remove(id)),
    ])
    .gap(12.0)
    .align(Center)
    .width(Parent)
}

const TIMER: f32 = 44.0;

pub fn view(c: &Scheme) -> Rectangle {
    const INSIDE: f32 = 360.0;

    let padding = super::inset();

    let timers = Timers::read();

    let mut lines: Items = Vec::new();

    for timer in &timers.list {
        lines.push(Box::new(timer_row(c, timer)));
    }

    let presets = [5, 10, 25, 60];

    const MORE: f32 = 44.0;

    let width = ((INSIDE - 24.0 - 34.0 - MORE - 8.0) / 4.0).floor();

    let mut row: Items = vec![Box::new(ui::boxed(34.0, ui::BUTTON, icon(icons::TIMER, 22.0, c.on_surface_variant)))];

    let presets = presets.into_iter().enumerate().map(|(index, minutes)| {
        let id = format!("timer preset {minutes}");

        let label = strong(format!("{minutes} {}", t("min", "мин")), BODY, c.on_surface);

        let button = Rectangle::new()
            .width(width)
            .height(ui::BUTTON)
            .fill(lit(&id, c.surface_container_highest, c.on_surface))
            .align_child(Center, Center)
            .child(label);

        let button = joined(button, (index == 0, false), squeezed(&id, ui::corner(), 10.0), squeezed(&id, ui::INNER, 4.0));

        Box::new(tap(button, &id, move || Timers::add("", Duration::from_secs(minutes * 60)))) as Box<dyn amane::Widget>
    });

    row.extend(presets);

    let more = Rectangle::new()
        .width(MORE)
        .height(ui::BUTTON)
        .fill(lit("timer more", c.surface_container_highest, c.on_surface))
        .align_child(Center, Center)
        .child(icon(icons::ADD, 22.0, c.on_surface));

    let more = joined(more, (false, true), squeezed("timer more", ui::corner(), 10.0), squeezed("timer more", ui::INNER, 4.0));

    row.push(Box::new(tap(more, "timer more", || {
        Panels::close();
        windows::tools::open_at(windows::tools::Page::Timers);
    })));

    lines.push(Box::new(Row::new(row).gap(2.0)));

    let timers_height = 12.0 + timers.list.len() as f32 * (TIMER + 8.0) + ui::BUTTON + 12.0;

    let card = ui::group(c, INSIDE, timers_height, 12.0)
        .child(Column::new(lines).gap(8.0).width(Parent));

    let day = Turned::read().picked.unwrap_or(Clock::read().now.date_naive());

    let (tasks, tasks_height) = super::todo::of_day(c, day, INSIDE);

    // it takes its room with it when the last one goes
    let gap = APART.min(tasks_height);

    let height = HEADLINE + HEIGHT + timers_height + APART * 2.0 + tasks_height + gap + padding * 2.0;

    ui::sheet(c, INSIDE + padding * 2.0, height, padding).clip().child(Stack::new(children![
        Column::new(children![
            headline(c, INSIDE),
            ui::space(1.0, APART),
            month(c, "panel", INSIDE, pick),
            ui::space(1.0, APART),
            card,
            ui::space(1.0, gap),
            tasks,
        ])
        .width(Parent)
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn turning_crosses_years() {
        assert_eq!(shown_month(date(2026, 1, 31), -1), date(2025, 12, 1));
        assert_eq!(shown_month(date(2026, 1, 31), 13), date(2027, 2, 1));
    }

    #[test]
    fn weeks_start_where_the_user_wants() {
        // November 2026 begins on a Sunday
        assert_eq!(first_cell(date(2026, 11, 1), true), date(2026, 10, 26));
        assert_eq!(first_cell(date(2026, 11, 1), false), date(2026, 11, 1));
    }
}
