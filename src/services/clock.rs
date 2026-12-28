use std::time::Duration;

use amane::Service;
use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};

use crate::config::Settings;
use crate::i18n;
use crate::services::held::shared;

/// The time, to the minute. Windows showing it redraw once a minute.
pub struct Clock {
    pub now: DateTime<Local>,
}

shared!(Clock);

impl Service for Clock {
    fn new() -> Self {
        Self { now: Local::now() }
    }

    fn interval() -> Duration {
        Duration::from_millis(500)
    }

    fn update(&mut self) -> bool {
        let now = Local::now();

        // a day can change without the minute doing so, when the machine wakes from sleep
        let changed = (now.date_naive(), now.hour(), now.minute())
            != (self.now.date_naive(), self.now.hour(), self.now.minute());

        self.now = now;

        changed
    }
}

impl Clock {
    pub fn time(&self) -> String {
        time_text(self.now.hour(), self.now.minute())
    }

    /// "Tue 17 Nov", or "вт 17 ноя".
    pub fn short_date(&self) -> String {
        short(self.now.date_naive())
    }

    pub fn long_date(&self) -> String {
        let weekday = capital(i18n::weekday(self.now.weekday().num_days_from_monday()));

        format!("{weekday}, {}", i18n::day_month(self.now.day(), self.now.month()))
    }
}

pub fn short(day: NaiveDate) -> String {
    let month: String = i18n::month(day.month()).chars().take(3).collect();

    let month = if i18n::russian() { month.to_lowercase() } else { month };

    format!("{} {} {month}", capital(i18n::weekday(day.weekday().num_days_from_monday())), day.day())
}

/// Russian weekdays are not written with a capital, except at the start of a line.
fn capital(word: &str) -> String {
    let mut letters = word.chars();

    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

pub fn time_text(hour: u32, minute: u32) -> String {
    if Settings::read().config.clock_24h {
        return format!("{hour:02}:{minute:02}");
    }

    format!("{}:{minute:02}", (hour + 11) % 12 + 1)
}
