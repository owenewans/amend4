//! Countdown timers and a stopwatch. They keep going with every window closed.

use std::any::TypeId;
use std::time::{Duration, Instant};

use amane::Service;

use crate::i18n::t;
use crate::services::held::shared;

use super::capture::tell;

#[derive(Clone, PartialEq)]
pub struct Timer {
    pub id: u32,
    pub label: String,
    pub total: Duration,
    left: Duration,
    running: Option<Instant>,
}

impl Timer {
    pub fn left(&self) -> Duration {
        match self.running {
            Some(since) => self.left.saturating_sub(since.elapsed()),
            None => self.left,
        }
    }

    pub fn running(&self) -> bool {
        self.running.is_some()
    }
}

#[derive(Default)]
pub struct Timers {
    pub list: Vec<Timer>,
    pub laps: Vec<Duration>,
    watch: Duration,
    watch_since: Option<Instant>,
    next: u32,
    shown: Vec<u64>,
}

shared!(Timers);

impl Service for Timers {
    fn new() -> Self {
        Self::default()
    }

    fn follows() -> Vec<TypeId> {
        vec![TypeId::of::<Self>()]
    }

    /// The next time one of them shows something else, or rings.
    fn next(&self) -> Option<Duration> {
        let into = |time: Duration, step: u128| time.as_millis() % step;

        let timers = self.list.iter().filter(|timer| timer.running()).map(|timer| into(timer.left(), 1000));

        let watch = self.watch_since.map(|_| 100 - into(self.stopwatch(), 100));

        // a moment later, so that it is certainly over
        timers.chain(watch).min().map(|milliseconds| Duration::from_millis(milliseconds as u64 + 1))
    }

    fn update(&mut self) -> bool {
        self.list.retain(|timer| {
            let done = timer.running() && timer.left().is_zero();

            if done {
                let name = if timer.label.is_empty() { length_text(timer.total) } else { timer.label.clone() };

                // nobody who looks at the timers waits for the message
                std::thread::spawn(move || {
                    super::sound::alarm();

                    tell(t("Time is up", "Время вышло"), &name);
                });
            }

            !done
        });

        // whole seconds for the timers, tenths for the stopwatch
        let shown: Vec<u64> = self
            .list
            .iter()
            .map(|timer| timer.left().as_millis().div_ceil(1000) as u64)
            .chain([self.stopwatch().as_millis() as u64 / 100])
            .collect();

        let changed = shown != self.shown;

        self.shown = shown;

        changed
    }
}

impl Timers {
    pub fn add(label: &str, total: Duration) {
        let mut timers = Self::write();

        timers.next += 1;

        let id = timers.next;

        timers.list.push(Timer { id, label: String::from(label), total, left: total, running: Some(Instant::now()) });
    }

    pub fn toggle(id: u32) {
        for timer in Self::write().list.iter_mut().filter(|timer| timer.id == id) {
            timer.left = timer.left();
            timer.running = if timer.running() { None } else { Some(Instant::now()) };
        }
    }

    pub fn remove(id: u32) {
        Self::write().list.retain(|timer| timer.id != id);
    }

    pub fn stopwatch(&self) -> Duration {
        self.watch + self.watch_since.map_or(Duration::ZERO, |since| since.elapsed())
    }

    pub fn watch_running(&self) -> bool {
        self.watch_since.is_some()
    }

    pub fn toggle_watch() {
        let mut timers = Self::write();

        timers.watch = timers.stopwatch();
        timers.watch_since = if timers.watch_running() { None } else { Some(Instant::now()) };
    }

    pub fn reset_watch() {
        let mut timers = Self::write();

        timers.watch = Duration::ZERO;
        timers.watch_since = None;
        timers.laps.clear();
    }

    pub fn lap() {
        let mut timers = Self::write();

        let time = timers.stopwatch();

        timers.laps.push(time);
    }
}

/// Reads "25", "5m", "1h30m", "90s" or "12:30". A bare number is minutes. What follows is a name.
pub fn parse(text: &str) -> Option<(Duration, String)> {
    let (time, label) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));

    let seconds = if let Some((minutes, seconds)) = time.split_once(':') {
        minutes.parse::<u64>().ok()?.checked_mul(60)? + seconds.parse::<u64>().ok().filter(|seconds| *seconds < 60)?
    } else if let Ok(minutes) = time.parse::<u64>() {
        minutes.checked_mul(60)?
    } else {
        let mut sum = 0_u64;
        let mut number = String::new();

        for letter in time.chars() {
            if letter.is_ascii_digit() {
                number.push(letter);

                continue;
            }

            let factor = match letter {
                'h' | 'ч' => 3600,
                'm' | 'м' => 60,
                's' | 'с' => 1,
                _ => return None,
            };

            sum = sum.checked_add(number.parse::<u64>().ok()?.checked_mul(factor)?)?;

            number.clear();
        }

        if !number.is_empty() {
            return None;
        }

        sum
    };

    (1..=86_400 * 7).contains(&seconds).then(|| (Duration::from_secs(seconds), String::from(label.trim())))
}

/// "4:59", or "1:04:59" past an hour.
pub fn length_text(time: Duration) -> String {
    super::track::time_text(Duration::from_secs(time.as_millis().div_ceil(1000) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timers_are_read_in_every_form() {
        let seconds = |text| parse(text).map(|(time, _)| time.as_secs());

        assert_eq!(seconds("25"), Some(1500));
        assert_eq!(seconds("1h30m"), Some(5400));
        assert_eq!(seconds("12:30"), Some(750));
        assert_eq!(seconds("90с"), Some(90));
        assert_eq!(parse("5m чай с мятой").unwrap().1, "чай с мятой");
        assert_eq!([seconds("0"), seconds("5x"), seconds("1:75"), seconds("")], [None; 4]);
    }
}
