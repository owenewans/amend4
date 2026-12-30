use amane::{Center, Column, End, Key, Padding, Parent, Rectangle, Row, Stack, Start, Window, children, close_window, open_window, window_size};

use crate::i18n::t;
use crate::services::clipboard::Clips;
use crate::services::memory::{self, Event, Happened, Memory, Report, Share, clock, size};
use crate::services::windows;
use crate::theme::{Scheme, Theme, alpha};
use crate::ui::shapes::{Form, graph};
use crate::ui::{self, BODY, Items, Look, SMALL, icons, meter, strong, surface, text, width_of};

const NAME: &str = "memory";

const EDGE: f32 = 20.0;
const PAD: f32 = 16.0;
const PICTURE: f32 = 32.0;
const NUMBER: f32 = 150.0;

pub fn open() {
    if Memory::read().report.is_none() {
        memory::tell_nothing();

        return;
    }

    if !windows::raise(NAME, "amend4-memory") {
        open_window(NAME, view);
    }
}

pub fn view() -> Window {
    let c = Theme::colors();

    let (width, height) = match window_size() {
        (width, height) if width > 1.0 => (width, height),
        _ => (760.0, 760.0),
    };

    let inside = (width - EDGE * 2.0).min(900.0);

    let memory = Memory::read();

    let content = memory.report.as_ref().map_or_else(|| Column::new(Vec::new()), |report| content(&c, report, inside));

    let content = Rectangle::new().width(inside).height(ui::height_of(&content) + EDGE).child(content);

    Window::new()
        .title(t("Memory report", "Отчёт о памяти"))
        .size(760.0, 760.0)
        .resizable(true)
        .on_key(|key| {
            if key == Key::Escape {
                close_window(NAME);
            }
        })
        .child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(c.surface)
                .padding(Padding { top: EDGE, ..Default::default() })
                .align_child(Center, Start)
                .child(ui::scroll(&c, "memory report list", (inside + EDGE, height - EDGE), EDGE, content)),
        )
}

fn content(c: &Scheme, report: &Report, width: f32) -> Column {
    let mut parts: Items = vec![Box::new(head(c, report, width)), Box::new(ui::space(1.0, 12.0)), Box::new(history(c, report, width))];

    let mut add = |name: &str, rows: Vec<Rectangle>| {
        if rows.is_empty() {
            return;
        }

        parts.push(Box::new(ui::space(1.0, 18.0)));
        parts.push(Box::new(Rectangle::new().width(width).height(26.0).padding(Padding { left: 4.0, ..Default::default() }).child(strong(name, BODY, c.primary))));
        parts.push(Box::new(Rectangle::new().width(width).height(rows.iter().map(|row| ui::height_of(row) + ui::ROW_GAP).sum::<f32>() - ui::ROW_GAP).child(ui::rows(rows))));
    };

    add(t("What filled it", "Что заняло память"), holders(c, report, width));
    add(t("What led to it", "Что к этому привело"), events(c, report, width));

    if !report.closed.is_empty() {
        add(t("Closed", "Закрытые программы"), vec![words(c, &report.closed.join(", "), width, BODY)]);
    }

    let journal = if report.journal.is_empty() {
        String::from(t("Nothing is written there, or it may not be read", "Там ничего нет, или его нельзя прочитать"))
    } else {
        report.journal.join("\n")
    };

    add(t("System log", "Журнал системы"), vec![words(c, &journal, width, SMALL)]);

    Column::new(parts)
}

fn head(c: &Scheme, report: &Report, width: f32) -> Rectangle {
    const BADGE: f32 = 56.0;

    let copy = ui::button(c, "memory copy", Some(icons::CONTENT_COPY), t("Copy", "Скопировать"), Look::Tonal, || {
        if let Some(report) = &Memory::read().report {
            Clips::copy_text(&report.text());
        }
    });

    let badge = ui::badge(icons::MEMORY_ALT, Form::Clover(4), BADGE, c.error_container, c.on_error_container);

    let beside = width - BADGE - 16.0 - width_of(&copy) - 16.0;

    let why = text(report.why(), BODY, c.on_surface_variant).wrap().max_lines(3);
    let tall = why.height_in(beside);

    let lines = Column::new(children![
        strong(report.title(), 20.0, c.on_surface),
        Rectangle::new().width(beside).height(tall).child(why),
        text(memory::day(report.at), SMALL, c.outline),
    ])
    .gap(4.0)
    .width(beside);

    let height = ui::height_of(&lines).max(26.0 + tall + 26.0).max(BADGE);

    Rectangle::new().width(width).height(height).align_child(Start, Center).child(Row::new(children![badge, lines, copy]).gap(16.0).align(Center))
}

fn history(c: &Scheme, report: &Report, width: f32) -> Rectangle {
    const TALL: f32 = 148.0;
    const GRAPH: f32 = 74.0;
    const TIMES: f32 = 28.0;

    let from = report.history.first().map_or(report.at, |(at, _)| *at);
    let long = (report.at - from).max(1) as f32;

    let mut values = Vec::new();
    let mut place = 0;

    for step in 0..=90 {
        let at = from + (long * step as f32 / 90.0) as i64;

        while report.history.get(place + 1).is_some_and(|(next, _)| *next <= at) {
            place += 1;
        }

        values.extend(report.history.get(place).map(|(_, share)| *share));
    }

    let used = format!("{} / {}", size(report.total.saturating_sub(report.available)), size(report.total));

    let swap = format!("{} {} / {}", t("swap", "подкачка"), size(report.swap.0), size(report.swap.1));

    let top = Row::new(children![strong(used, 22.0, c.on_surface), text(swap, BODY, c.on_surface_variant)]).gap(12.0).align(Center);

    let times = ui::spread(text(clock(from), SMALL, c.on_surface_variant), text(clock(report.at), SMALL, c.on_surface_variant));

    let layers = children![
        ui::at(0.0, TALL - TIMES - GRAPH, Rectangle::new().width(width).height(GRAPH).child(graph(&values, width, GRAPH, c.error, alpha(c.error, 0.2)))),
        ui::at(PAD, 10.0, Rectangle::new().width(width - PAD * 2.0).height(30.0).align_child(Start, Center).child(top)),
        ui::at(PAD, TALL - TIMES + 4.0, Rectangle::new().width(width - PAD * 2.0).height(20.0).child(times)),
    ];

    Rectangle::new().width(width).height(TALL).radius(ui::corner()).clip().fill(surface::inner(c.surface_container)).child(Stack::new(layers))
}

fn holders(c: &Scheme, report: &Report, width: f32) -> Vec<Rectangle> {
    let most = report.programs.iter().map(|share| share.bytes).chain(report.others().iter().map(|(bytes, _)| *bytes)).max().unwrap_or(1).max(1);

    let programs = report.programs.iter().map(|share| {
        let sign = ui::app(c, &share.name, PICTURE);

        holder(c, sign, share, most, width)
    });

    let others = report.others().into_iter().map(|(bytes, name)| {
        let sign = ui::badge(icons::DEVELOPER_BOARD, Form::Circle, PICTURE, c.surface_container_highest, c.on_surface_variant);

        holder(c, sign, &Share { name: String::from(name), bytes, grown: 0, command: String::new() }, most, width)
    });

    programs.chain(others).collect()
}

fn holder(c: &Scheme, sign: Rectangle, share: &Share, most: u64, width: f32) -> Rectangle {
    let room = width - PAD * 2.0 - PICTURE - 14.0 - NUMBER - 12.0;

    let names = Rectangle::new().width(room).height(40.0).align_child(Start, Center).child(ui::two_lines(c, &share.name, &share.command));

    let number = if share.grown > 0 { format!("{}  +{}", size(share.bytes), size(share.grown)) } else { size(share.bytes) };

    let numbers = Column::new(children![
        Rectangle::new().width(NUMBER).height(18.0).align_child(End, Center).child(strong(number, 14.0, c.on_surface)),
        meter(share.bytes as f32 / most as f32, NUMBER, 4.0, c.error, c.surface_container_highest),
    ])
    .gap(6.0);

    row(c, 56.0, width).align_child(Start, Center).child(Row::new(children![sign, ui::space(14.0, 1.0), names, ui::space(12.0, 1.0), numbers]).align(Center))
}

fn events(c: &Scheme, report: &Report, width: f32) -> Vec<Rectangle> {
    let event = |event: &Event| {
        let strongly = matches!(event.what, Happened::Full { .. } | Happened::Stopped);

        let time = Rectangle::new().width(76.0).height(20.0).align_child(Start, Center).child(text(clock(event.at), SMALL, c.on_surface_variant));

        let said = Report::said(event);
        let said = if strongly { strong(said, BODY, c.error) } else { text(said, BODY, c.on_surface) };

        let said = Rectangle::new().width(width - PAD * 2.0 - 76.0).height(20.0).align_child(Start, Center).child(said.elide());

        row(c, 40.0, width).align_child(Start, Center).child(Row::new(children![time, said]).align(Center))
    };

    report.events.iter().map(event).collect()
}

fn words(c: &Scheme, content: &str, width: f32, large: f32) -> Rectangle {
    let inside = width - PAD * 2.0;

    let content = text(content, large, c.on_surface_variant).wrap().max_lines(400);

    let tall = content.height_in(inside).ceil();

    row(c, tall + 24.0, width).align_child(Start, Center).child(Rectangle::new().width(inside).height(tall).child(content))
}

fn row(c: &Scheme, height: f32, width: f32) -> Rectangle {
    Rectangle::new().width(width).height(height).fill(surface::inner(c.surface_container)).padding(Padding { left: PAD, right: PAD, ..Default::default() })
}
