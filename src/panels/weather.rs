//! The forecast: now, the next hours and the week.

use amane::{Center, Column, End, Full, Padding, Parent, Rectangle, Row, Start, TextInput, Weight, Widget, children};

use crate::config::Settings;
use crate::i18n::{self, t};
use crate::services::clock::time_text;
use crate::services::weather::{Forecast, State, Weather, degrees, describe, state_text};
use crate::theme::Scheme;
use crate::ui::sky::{live_sky, sky};
use crate::ui::{self, BODY, Ends, Items, Look, ROW_GAP, SMALL, icons, strong, text};

/// The field for the city.
const CITY: &str = "weather city";
const INSIDE: f32 = 408.0;

pub fn view(c: &Scheme) -> Rectangle {
    let weather = Weather::read();

    let Some(now) = &weather.forecast else {
        return without(c, weather.state);
    };

    let facts = facts(c, now);

    let mut hours: Items = Vec::new();

    for hour in now.hours.iter().step_by(3).take(8) {
        hours.push(Box::new(
            Column::new(children![
                strong(degrees(hour.temperature), BODY, c.on_surface),
                sky(c, hour.code, hour.day, 28.0),
                text(time_text(hour.hour, 0), SMALL, c.on_surface_variant),
            ])
            .gap(6.0)
            .align(Center),
        ));
    }

    const HOURS: f32 = 14.0 + 78.0 + 12.0;

    let paper = ui::surface::inner(c.surface_container_high);

    let plate = |height: f32, padding: Padding| ui::fill_width(height).fill(paper).padding(padding);

    let hours = plate(HOURS, Padding { top: 14.0, right: 16.0, bottom: 12.0, left: 16.0 }).child(
        Row::new(hours).width(Parent).justify(amane::SpaceBetween),
    );

    let days_height = now.days.len() as f32 * DAY + 10.0 + 10.0;

    let days = week(c, now);

    let days = plate(days_height, Padding { top: 10.0, right: 16.0, bottom: 10.0, left: 16.0 }).child(Column::new(days).width(Parent));

    let height = super::inset() * 2.0 + NOW + FACTS + HOURS + days_height + ROW_GAP * 3.0;

    let block = children![
        current(c, now, INSIDE, Ends::ALL.below(0, 4), true),
        facts,
        Ends::ALL.below(2, 4).on(hours),
        Ends::ALL.below(3, 4).on(days),
    ];

    ui::sheet(c, INSIDE + super::inset() * 2.0, height, super::inset()).child(Column::new(block).gap(ROW_GAP).width(Parent))
}

/// Before there is a forecast: the city to ask about, and why there is none for it.
fn without(c: &Scheme, state: State) -> Rectangle {
    const WIDTH: f32 = 340.0;

    if state == State::Loading {
        return ui::sheet(c, WIDTH, 150.0, 24.0).child(ui::waiting(c, state_text(state)));
    }

    let input = super::typed_into(TextInput::new(CITY)).placeholder(t("City", "Город")).on_submit(|city: String| {
        Settings::change(|config| {
            config.weather.city = String::from(city.trim());
            config.weather.by_address = false;
        });
    });

    let field = ui::field(c, Some(icons::LOCATION_ON), WIDTH - super::inset() * 2.0 - 48.0 - ROW_GAP, 48.0, input);

    let colors = Look::Tonal.colors(c);

    let find = ui::piece("weather here", (48.0, 48.0), Ends::ALL.beside(1, 2), colors, ui::icon(icons::MY_LOCATION, 24.0, colors.1), || {
        Settings::change(|config| config.weather.by_address = true);
    });

    let mut rows: Items = vec![Box::new(Row::new(children![Ends::ALL.beside(0, 2).on(field), find]).gap(ROW_GAP))];

    if state != State::NoCity {
        rows.push(Box::new(strong(state_text(state), SMALL, c.error)));
    }

    let height = super::inset() * 2.0 + 48.0 + if rows.len() > 1 { 28.0 } else { 0.0 };

    ui::sheet(c, WIDTH, height, super::inset()).child(Column::new(rows).gap(8.0).align(Center).width(Parent))
}

pub const NOW: f32 = 128.0;

/// The weather right now, as the desktop widget shows it too.
pub fn current(c: &Scheme, now: &Forecast, width: f32, ends: Ends, moving: bool) -> Rectangle {
    let ink = c.on_primary_container;

    let temperature = text(degrees(now.temperature), 60.0, ink).weight(Weight::SemiBold);

    let range = now.days.first().map_or_else(String::new, |day| {
        format!("{} / {}", degrees(day.high), degrees(day.low))
    });

    let place = Row::new(children![ui::icon(icons::LOCATION_ON, 18.0, ink), text(now.place.as_str(), BODY, ink).elide()])
        .gap(4.0)
        .align(Center)
        .width(Parent);

    let left = Column::new(children![
        place,
        Rectangle::new().width(ui::width_of(&temperature)).height(66.0).align_child(Start, Center).child(temperature),
        strong(describe(now.code), BODY, ink).elide(),
    ])
    .width(Parent);

    let right = Column::new(children![live_sky(c, now.code, now.day, 80.0, moving.then(|| ui::motion::seconds(true))), text(range, SMALL, ink)]).gap(6.0).align(End);

    ends.on(Rectangle::new().width(width).height(NOW))
        .padding(Padding { top: 14.0, right: 18.0, bottom: 12.0, left: 18.0 })
        .fill(ui::surface::sky(c))
        .align_child(Start, Center)
        .child(Row::new(children![left, right]).width(Parent).align(Center))
}

const FACTS: f32 = 76.0;

fn facts(c: &Scheme, now: &Forecast) -> Row {
    let wind = if crate::config::Settings::read().config.weather.fahrenheit { "mph" } else { t("m/s", "м/с") };

    let rain = now.days.first().map_or(0, |day| day.rain);

    let facts = [
        (icons::DEVICE_THERMOSTAT, t("Feels like", "Ощущается"), degrees(now.feels_like)),
        (icons::RAINY, t("Rain", "Осадки"), format!("{rain}%")),
        (icons::HUMIDITY, t("Humidity", "Влажность"), format!("{}%", now.humidity)),
        (icons::AIR, t("Wind", "Ветер"), format!("{:.0} {wind}", now.wind)),
    ];

    let width = (INSIDE - 3.0 * ROW_GAP) / 4.0;

    let cards = facts.into_iter().enumerate().map(|(index, (symbol, name, value))| {
        let card = Rectangle::new().width(width).height(FACTS).fill(ui::surface::inner(c.surface_container_high)).align_child(Center, Center).child(
            Column::new(children![
                Row::new(children![ui::icon(symbol, 18.0, c.primary), strong(value, BODY, c.on_surface)]).gap(4.0).align(Center),
                text(name, SMALL, c.on_surface_variant),
            ])
            .gap(4.0)
            .align(Center),
        );

        Box::new(Ends::ALL.below(1, 4).beside(index, 4).on(card)) as Box<dyn Widget>
    });

    Row::new(cards.collect()).gap(ROW_GAP)
}

const DAY: f32 = 32.0;

/// Each day's range on one scale, so a warm day stands out without reading the numbers.
fn week(c: &Scheme, now: &Forecast) -> Items {
    const TRACK: f32 = 130.0;

    let low = now.days.iter().map(|day| day.low).fold(f32::INFINITY, f32::min);
    let high = now.days.iter().map(|day| day.high).fold(f32::NEG_INFINITY, f32::max);

    let mut lines: Items = Vec::new();

    for (index, day) in now.days.iter().enumerate() {
        let name = if index == 0 { t("Today", "Сегодня") } else { i18n::weekday(day.weekday) };

        let span = (high - low).max(1.0);
        let left = (day.low - low) / span * TRACK;
        let width = ((day.high - day.low) / span * TRACK).max(8.0);

        let bar = Rectangle::new().width(TRACK).height(8.0).radius(Full).fill(c.surface_container_highest).child(
            Rectangle::new().width(width).height(8.0).radius(Full).fill(c.primary).translate(left.min(TRACK - width), 0.0),
        );

        let rain = if day.rain >= 20 { format!("{}%", day.rain) } else { String::new() };

        let cell = |width: f32, align: amane::Align, child: amane::Text| {
            Rectangle::new().width(width).height(DAY).align_child(align, Center).child(child)
        };

        lines.push(Box::new(
            Row::new(children![
                ui::fill_width(DAY).align_child(Start, Center).child(strong(name, BODY, c.on_surface)),
                ui::boxed(26.0, DAY, sky(c, day.code, true, 24.0)),
                cell(36.0, amane::Align::Start, text(rain, SMALL, c.on_surface_variant)),
                cell(34.0, amane::Align::End, text(degrees(day.low), BODY, c.on_surface_variant)),
                bar,
                cell(34.0, amane::Align::End, strong(degrees(day.high), BODY, c.on_surface)),
            ])
            .gap(10.0)
            .align(Center)
            .width(Parent),
        ));
    }

    lines
}
