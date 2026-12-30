use amane::{Apps, Center, Color, Column, End, Rectangle, Row, Service, Stack, Start, Widget, children};
use chrono::{Local, NaiveDate, Timelike};

use super::{Card, EDGE, INDENT, LIST, NUMBER, Order, PAD, PICTURE, ROW, Show, Tasks, lay};
use crate::config::Settings;
use crate::i18n::{russian, t};
use crate::services::held::held;
use crate::services::stats::size_text;
use crate::services::usage::{self, Day, REST, Spent, Usage};
use crate::services::window_name;
use crate::theme::Scheme;
use crate::ui::shapes::Form;
use crate::ui::{self, Items, icons, meter, scroll, segmented, strong, surface, width_of};

pub(super) fn periods(c: &Scheme, period: u64) -> Rectangle {
    segmented(
        c,
        "tasks period",
        &[(1, String::from(t("Today", "Сегодня"))), (7, String::from(t("7 days", "7 дней"))), (30, String::from(t("30 days", "30 дней")))],
        period,
        |period| Tasks::write().period = period,
    )
}

pub(super) fn beside(which: Rectangle, periods: Rectangle) -> Rectangle {
    let wide = width_of(&which) + 12.0 + width_of(&periods);

    Rectangle::new().width(wide).height(40.0).align_child(Start, Center).child(Row::new(children![which, periods]).gap(12.0).align(Center))
}

fn time_text(seconds: f32) -> String {
    let minutes = (seconds / 60.0) as u64;

    let (hour, minute) = (t("h", "ч"), t("min", "мин"));

    match (minutes / 60, minutes % 60) {
        (0, 0) if seconds < 1.0 => String::from("–"),
        (0, 0) => format!("< 1 {minute}"),
        (0, minutes) => format!("{minutes} {minute}"),
        (hours, 0) => format!("{hours} {hour}"),
        (hours, minutes) => format!("{hours} {hour} {minutes} {minute}"),
    }
}

fn traffic_text(bytes: u64) -> String {
    if bytes == 0 { String::from("–") } else { size_text(bytes as f64) }
}

fn energy_text(energy: f32, capacity: f32) -> String {
    let text = match () {
        () if energy <= 0.0 => return String::from("–"),
        () if capacity > 0.0 && energy / capacity < 0.01 => return String::from("< 1%"),
        () if capacity > 0.0 => return format!("{:.0}%", energy / capacity * 100.0),
        () => format!("{energy:.1} {}", t("Wh", "Вт·ч")),
    };

    if russian() { text.replace('.', ",") } else { text }
}

fn value_of(spent: &Spent, order: Order) -> f32 {
    match order {
        Order::Traffic => spent.traffic() as f32,
        Order::Energy => spent.energy,
        _ => spent.seconds,
    }
}

fn history(days: &[(NaiveDate, Day)], order: Order) -> Vec<f32> {
    let values: Vec<f32> = match days {
        [(_, today)] => (0..=Local::now().hour()).map(|hour| today.hours.get(&hour).map_or(0.0, |spent| value_of(spent, order))).collect(),
        days => days.iter().map(|(_, day)| value_of(&day.whole(), order)).collect(),
    };

    let most = values.iter().copied().fold(0.0, f32::max).max(f32::MIN_POSITIVE);

    values.into_iter().map(|value| value / most).collect()
}

pub(super) fn cards(c: &Scheme, width: f32, tasks: &Tasks) -> (Column, f32) {
    let usage = Usage::read();
    let days = usage.last(tasks.period);

    let whole = days.iter().fold(Spent::default(), |mut sum, (_, day)| {
        sum.add(&day.whole());

        sum
    });

    let card = |name, symbol, form, level, detail, (color, ink): (Color, Color), order| Card {
        name,
        symbol,
        form,
        level,
        detail,
        history: history(&days, order).into(),
        color,
        ink,
        order: Some(order),
        cores: &[],
    };

    let a_day = whole.seconds / days.iter().filter(|(_, day)| !day.programs.is_empty()).count().max(1) as f32;

    let on_average = if tasks.period > 1 { format!("{} {}", time_text(a_day), t("a day", "в день")) } else { String::new() };

    let mut cards = vec![
        card(t("Time", "Время"), icons::SCHEDULE, Form::Cookie(9), time_text(whole.seconds), on_average, (c.primary, c.on_primary), Order::Time),
        card(
            t("Internet", "Интернет"),
            icons::SWAP_VERT,
            Form::Circle,
            traffic_text(whole.traffic()),
            format!("↓ {}  ↑ {}", traffic_text(whole.received), traffic_text(whole.sent)),
            (c.tertiary, c.on_tertiary),
            Order::Traffic,
        ),
    ];

    if usage.battery {
        cards.push(card(
            t("Battery", "Батарея"),
            icons::BATTERY_FULL,
            Form::Clover(4),
            energy_text(whole.energy, usage.capacity),
            String::from(t("of a charge", "от заряда")),
            (c.secondary, c.on_secondary),
            Order::Energy,
        ));
    }

    lay(c, width, cards, tasks.measure)
}

pub(super) fn programs(c: &Scheme, tasks: &Tasks, width: f32, height: f32) -> Rectangle {
    let usage = Usage::read();
    let apps = held::<Apps>();

    let mut list: Vec<(String, String, Spent)> = usage::programs(&usage.last(tasks.period))
        .into_iter()
        .map(|(id, spent)| {
            let name = if id == REST { String::from(t("Everything else", "Остальное")) } else { window_name(&apps, &id, "") };

            (id, name, spent)
        })
        .filter(|(_, name, spent)| {
            let is_seen = spent.seconds >= 30.0 || spent.traffic() >= 64 * 1024 || spent.energy > 0.0;

            is_seen && name.to_lowercase().contains(&tasks.query)
        })
        .collect();

    list.sort_by(|(_, one, first), (_, other, second)| {
        let order = |order| value_of(second, order).total_cmp(&value_of(first, order));

        order(tasks.measure).then(order(Order::Time)).then(order(Order::Traffic)).then_with(|| one.cmp(other))
    });

    if list.is_empty() {
        let (title, detail) = match () {
            () if !Settings::read().config.count_usage => (t("Counting is off", "Счётчик выключен"), t("It is turned on in the settings, under General", "Включается в настройках, в «Общих»")),
            () if !tasks.query.is_empty() => (t("Nothing found", "Ничего не найдено"), ""),
            () => (t("Nothing yet", "Пока пусто"), t("Counted from now on, on this computer only", "Считается с этого момента, только на этом компьютере")),
        };

        return Rectangle::new().width(width).height(height).align_child(Center, Start).child(ui::empty(c, icons::SCHEDULE, title, detail));
    }

    let most = |order| list.iter().map(|(_, _, spent)| value_of(spent, order)).fold(0.0, f32::max).max(f32::MIN_POSITIVE);

    let mut columns = vec![(Order::Time, most(Order::Time), c.primary), (Order::Traffic, most(Order::Traffic), c.tertiary)];

    if usage.battery {
        columns.push((Order::Energy, most(Order::Energy), c.secondary));
    }

    let count = list.len();
    let whole = count as f32 * (ROW + ui::ROW_GAP) - ui::ROW_GAP + EDGE;

    let offset = scroll::sight(LIST, tasks.period ^ Show::Usage as u64, height, whole).offset;

    let rows: Items = list
        .iter()
        .enumerate()
        .map(|(index, row)| (index, index as f32 * (ROW + ui::ROW_GAP), row))
        .filter(|(_, top, _)| *top < offset + height && top + ROW > offset)
        .map(|(index, top, (id, name, spent))| {
            let picture = if id == REST {
                ui::badge(icons::DATA_USAGE, Form::Circle, PICTURE, c.surface_container_highest, c.on_surface_variant)
            } else {
                ui::app(c, id, PICTURE)
            };

            let traffic = if spent.traffic() > 0 { format!("↓ {}  ↑ {}", traffic_text(spent.received), traffic_text(spent.sent)) } else { String::new() };

            let room = width - PAD * 2.0 - INDENT - NUMBER * columns.len() as f32;

            let mut line: Items = vec![
                Box::new(picture),
                Box::new(ui::space(INDENT - PICTURE, 1.0)),
                Box::new(Rectangle::new().width(room).height(ROW).align_child(Start, Center).child(ui::two_lines(c, name, &traffic))),
            ];

            for (order, most, color) in &columns {
                let value = match order {
                    Order::Traffic => traffic_text(spent.traffic()),
                    Order::Energy => energy_text(spent.energy, usage.capacity),
                    _ => time_text(spent.seconds),
                };

                let share = value_of(spent, *order) / most;
                let ink = if share > 0.0 { c.on_surface } else { c.on_surface_variant };

                line.push(Box::new(
                    Rectangle::new().width(NUMBER).height(ROW).align_child(End, Center).child(
                        Column::new(children![
                            Rectangle::new().width(NUMBER - 14.0).height(18.0).align_child(End, Center).child(strong(value, 14.0, ink)),
                            meter(share, NUMBER - 14.0, 4.0, *color, c.surface_container_highest),
                        ])
                        .gap(4.0),
                    ),
                ));
            }

            let row = Rectangle::new()
                .width(width)
                .height(ROW)
                .fill(surface::inner(c.surface_container))
                .align_child(Center, Center)
                .child(Row::new(line).align(Center));

            Box::new(ui::below(top, ui::Ends::ALL.below(index, count).on(row))) as Box<dyn Widget>
        })
        .collect();

    ui::scroll(c, LIST, (width + EDGE, height), EDGE, Rectangle::new().width(width).height(whole).child(Stack::new(rows)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_short() {
        assert_eq!(time_text(0.0), "–");
        assert!(time_text(40.0).starts_with("< 1 "));
        assert!(time_text(3600.0).starts_with("1 ") && !time_text(3600.0).contains("0 "));
        assert_eq!(time_text(3720.0).matches(' ').count(), 3);
    }

    #[test]
    fn energy_is_a_part_of_the_battery() {
        assert_eq!((energy_text(25.0, 50.0), energy_text(0.1, 50.0)), (String::from("50%"), String::from("< 1%")));
        assert!(energy_text(2.5, 0.0).starts_with('2'));
    }
}
