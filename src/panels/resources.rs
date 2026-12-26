//! Load now and over the last two minutes.

use std::collections::VecDeque;

use amane::{Center, Color, Column, Parent, Rectangle, Row, Service, children};

use crate::i18n::t;
use crate::services::stats::{HISTORY, Stats, size_text};
use crate::theme::{Scheme, alpha};
use crate::ui::shapes::{Form, graph};
use crate::ui::{self, BODY, Look, SMALL, icons, load_ring, strong, text};
use crate::windows;

const WIDTH: f32 = 420.0;
const PADDING: f32 = 16.0;

/// "4.2 / 15.6 GB", with the unit once when both have the same.
pub fn of(used: u64, total: u64) -> String {
    let (used, total) = (size_text(used as f64), size_text(total as f64));

    let unit = |text: &str| text.rsplit(' ').next().map(String::from);

    if unit(&used) == unit(&total) {
        return format!("{} / {total}", used.split(' ').next().unwrap_or(""));
    }

    format!("{used} / {total}")
}

const MARK: f32 = 72.0;
const PADDING_IN: f32 = 14.0;

struct Chart<'a> {
    title: &'a str,
    detail: String,
    /// The share right now, for things that have a whole to be a share of.
    level: Option<f32>,
    history: &'a VecDeque<f32>,
    color: Color,
}

/// One card: how much it is now on the left, how that came about on the right.
fn chart(c: &Scheme, chart: Chart, (width, height): (f32, f32)) -> Rectangle {
    let values: Vec<f32> = chart.history.iter().copied().collect();

    let color = if chart.level.is_some_and(|level| level > 0.9) { c.error } else { chart.color };

    let mark: Rectangle = match chart.level {
        Some(level) => {
            load_ring(c, &format!("panel {}", chart.title), level, MARK, (color, c.surface_container_highest), true)
        }
        None => ui::badge(icons::SWAP_VERT, Form::Cookie(12), MARK, c.secondary_container, c.on_secondary_container),
    };

    let room = width - PADDING_IN * 2.0 - MARK - 16.0;

    let words = ui::spread(strong(chart.title, BODY, c.on_surface), text(chart.detail, SMALL, c.on_surface_variant));

    let right = Column::new(children![
        Rectangle::new().width(room).height(20.0).child(words),
        graph(&values, HISTORY, room, height - 28.0, color, alpha(color, 0.18)),
    ])
    .gap(8.0);

    ui::group(c, width, height + PADDING_IN * 2.0, PADDING_IN).child(Row::new(children![mark, right]).gap(16.0).align(Center))
}

pub fn charts_height(inside: f32) -> f32 {
    (inside + PADDING_IN * 2.0) * 3.0 + 8.0 * 2.0
}

/// The three charts, shared with the task manager.
pub fn charts(c: &Scheme, width: f32, height: f32) -> Column {
    let stats = Stats::read();

    // the network has no natural top, so the busiest moment sets it
    let busiest = stats.received_history.iter().copied().fold(64.0 * 1024.0, f32::max);

    let traffic: VecDeque<f32> = stats.received_history.iter().map(|value| value / busiest).collect();

    let per_second = t("/s", "/с");

    let network = format!(
        "{} {}{per_second}, {} {}{per_second}",
        t("in", "приём"),
        size_text(f64::from(stats.received)),
        t("out", "отдача"),
        size_text(f64::from(stats.sent)),
    );

    let processor = match (stats.temperature, stats.clock) {
        (Some(degrees), _) => format!("{degrees:.0} °C"),
        (None, Some(clock)) => format!("{clock:.1} GHz"),
        _ => String::new(),
    };

    let size = (width, height);

    Column::new(children![
        chart(
            c,
            Chart {
                title: t("CPU", "Процессор"),
                detail: processor,
                level: Some(stats.cpu),
                history: &stats.cpu_history,
                color: c.primary
            },
            size
        ),
        chart(
            c,
            Chart {
                title: t("Memory", "Память"),
                detail: of(stats.memory_used, stats.memory_total),
                level: Some(stats.memory()),
                history: &stats.memory_history,
                color: c.tertiary
            },
            size
        ),
        chart(
            c,
            Chart { title: t("Network", "Сеть"), detail: network, level: None, history: &traffic, color: c.secondary },
            size
        ),
    ])
    .gap(8.0)
}

pub fn view(c: &Scheme) -> Rectangle {
    const INSIDE: f32 = WIDTH - PADDING * 2.0;
    const ROW: f32 = 76.0;

    let tasks = ui::button(c, "resources tasks", None, t("Task manager", "Диспетчер задач"), Look::Tonal, || {
        crate::state::Panels::close();
        windows::tasks::open();
    });

    let height = PADDING * 2.0 + charts_height(ROW) + 12.0 + ui::BUTTON;

    ui::sheet(c, WIDTH, height, PADDING).child(
        Column::new(children![
            charts(c, INSIDE, ROW),
            Row::new(children![tasks]).width(Parent).justify(amane::End),
        ])
        .gap(12.0)
        .width(Parent),
    )
}
