//! The forecast from Open-Meteo, for a city the user typed in. Nothing guesses the location.

use std::time::{Duration, Instant};

use amane::Service;
use serde_json::Value;

use crate::config::Settings;
use crate::i18n::{self, t};
use crate::services::held::shared;
use crate::ui::icons;

use super::web;

#[derive(Clone, PartialEq)]
pub struct Hour {
    pub hour: u32,
    pub temperature: f32,
    pub code: u32,
    pub day: bool,
}

#[derive(Clone, PartialEq)]
pub struct Day {
    /// Days since Monday.
    pub weekday: u32,
    pub high: f32,
    pub low: f32,
    pub code: u32,
    pub rain: u32,
}

#[derive(Clone, PartialEq)]
pub struct Forecast {
    pub place: String,
    pub temperature: f32,
    pub feels_like: f32,
    pub code: u32,
    pub day: bool,
    pub humidity: u32,
    pub wind: f32,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
}

#[derive(PartialEq, Clone, Copy)]
pub enum State {
    NoCity,
    Loading,
    NotFound,
    Offline,
    Ready,
}

pub struct Weather {
    pub state: State,
    pub forecast: Option<Forecast>,
}

shared!(Weather);

impl Service for Weather {
    fn new() -> Self {
        Self { state: State::Loading, forecast: None }
    }

    fn listen() {
        let mut last: Option<(crate::config::Weather, Instant)> = None;

        loop {
            let wanted = Settings::read().config.weather.clone();

            // after a failure it tries again sooner
            let wait = Duration::from_secs(if Self::read().state == State::Ready { 900 } else { 60 });

            if last.as_ref().is_some_and(|(config, at)| *config == wanted && at.elapsed() < wait) {
                std::thread::sleep(Duration::from_secs(1));

                continue;
            }

            let result = if wanted.city.trim().is_empty() { Err(State::NoCity) } else { fetch(&wanted) };

            let mut weather = Self::write();

            match result {
                Ok(forecast) => {
                    weather.state = State::Ready;
                    weather.forecast = Some(forecast);
                }
                // an old forecast is better than none while the network is away
                Err(State::Offline) if weather.forecast.is_some() => weather.state = State::Offline,
                Err(state) => {
                    weather.state = state;
                    weather.forecast = None;
                }
            }

            drop(weather);

            last = Some((wanted, Instant::now()));
        }
    }
}

fn fetch(config: &crate::config::Weather) -> Result<Forecast, State> {
    let language = if i18n::russian() { "ru" } else { "en" };

    let places = web::json(&format!(
        "https://geocoding-api.open-meteo.com/v1/search?count=1&language={language}&name={}",
        web::encode(config.city.trim())
    ))
    .ok_or(State::Offline)?;

    let place = places["results"].get(0).ok_or(State::NotFound)?;

    let unit = if config.fahrenheit { "&temperature_unit=fahrenheit&wind_speed_unit=mph" } else { "&wind_speed_unit=ms" };

    let answer = web::json(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&timezone=auto&forecast_days=7{unit}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day,relative_humidity_2m,wind_speed_10m\
         &hourly=temperature_2m,weather_code,is_day\
         &daily=temperature_2m_max,temperature_2m_min,weather_code,precipitation_probability_max",
        place["latitude"], place["longitude"],
    ))
    .ok_or(State::Offline)?;

    parse(&answer, place["name"].as_str().unwrap_or(&config.city)).ok_or(State::Offline)
}

fn parse(answer: &Value, place: &str) -> Option<Forecast> {
    let current = &answer["current"];
    let (hourly, daily) = (&answer["hourly"], &answer["daily"]);

    let number = |value: &Value| value.as_f64().unwrap_or(0.0) as f32;

    // hours are listed from midnight at that place, "2026-11-17T09:00"
    let now = current["time"].as_str()?.get(..13)?;
    let times = hourly["time"].as_array()?;
    let first = times.iter().position(|time| time.as_str().is_some_and(|time| time.starts_with(now)))? + 1;

    let hours = (first..times.len().min(first + 24))
        .filter_map(|index| {
            Some(Hour {
                hour: times[index].as_str()?.get(11..13)?.parse().ok()?,
                temperature: number(&hourly["temperature_2m"][index]),
                code: number(&hourly["weather_code"][index]) as u32,
                day: number(&hourly["is_day"][index]) > 0.0,
            })
        })
        .collect();

    let days = daily["time"]
        .as_array()?
        .iter()
        .enumerate()
        .filter_map(|(index, date)| {
            let date: chrono::NaiveDate = date.as_str()?.parse().ok()?;

            Some(Day {
                weekday: chrono::Datelike::weekday(&date).num_days_from_monday(),
                high: number(&daily["temperature_2m_max"][index]),
                low: number(&daily["temperature_2m_min"][index]),
                code: number(&daily["weather_code"][index]) as u32,
                rain: number(&daily["precipitation_probability_max"][index]) as u32,
            })
        })
        .collect();

    Some(Forecast {
        place: String::from(place),
        temperature: number(&current["temperature_2m"]),
        feels_like: number(&current["apparent_temperature"]),
        code: number(&current["weather_code"]) as u32,
        day: number(&current["is_day"]) > 0.0,
        humidity: number(&current["relative_humidity_2m"]) as u32,
        wind: number(&current["wind_speed_10m"]),
        hours,
        days,
    })
}

pub fn degrees(temperature: f32) -> String {
    let rounded = temperature.round() as i32;

    if rounded < 0 { format!("\u{2212}{}°", -rounded) } else { format!("{rounded}°") }
}

/// What a WMO weather code means.
pub fn describe(code: u32) -> &'static str {
    match code {
        0 => t("Clear", "Ясно"),
        1 => t("Mostly clear", "Малооблачно"),
        2 => t("Partly cloudy", "Переменная облачность"),
        3 => t("Overcast", "Пасмурно"),
        45 | 48 => t("Fog", "Туман"),
        51..=57 => t("Drizzle", "Морось"),
        61 | 63 | 80 | 81 => t("Rain", "Дождь"),
        65 | 82 => t("Heavy rain", "Сильный дождь"),
        66 | 67 => t("Freezing rain", "Ледяной дождь"),
        71..=77 | 85 | 86 => t("Snow", "Снег"),
        95..=99 => t("Thunderstorm", "Гроза"),
        _ => t("Unknown", "Неизвестно"),
    }
}

pub fn state_icon(state: State) -> &'static str {
    match state {
        State::Offline => icons::CLOUD_OFF,
        State::Loading | State::Ready => icons::PARTLY_CLOUDY_DAY,
        State::NoCity | State::NotFound => icons::LOCATION_ON,
    }
}

pub fn state_text(state: State) -> &'static str {
    match state {
        State::NoCity => t("Choose a city", "Указать город"),
        State::NotFound => t("City not found", "Город не найден"),
        State::Offline => t("No connection", "Нет связи"),
        State::Loading | State::Ready => t("Loading", "Загружаю"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_start_after_the_current_one() {
        let answer = serde_json::json!({
            "current": {"time": "2026-11-17T09:45", "temperature_2m": 18.6, "is_day": 1, "weather_code": 1},
            "hourly": {
                "time": ["2026-11-17T08:00", "2026-11-17T09:00", "2026-11-17T10:00", "2026-11-17T11:00"],
                "temperature_2m": [1, 2, 3, 4], "weather_code": [0, 0, 61, 0], "is_day": [1, 1, 1, 1]
            },
            "daily": {"time": ["2026-11-17"], "temperature_2m_max": [23], "temperature_2m_min": [13]}
        });

        let forecast = parse(&answer, "Cuenca").unwrap();

        assert_eq!(forecast.hours.iter().map(|hour| hour.hour).collect::<Vec<_>>(), [10, 11]);
        assert_eq!((forecast.hours[0].code, forecast.days[0].weekday), (61, 1));
        assert_eq!(degrees(forecast.temperature), "19°");
        assert_eq!(degrees(-3.4), "−3°");
    }
}
