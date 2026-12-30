use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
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

    fn listen() {
        // a day can change without the minute doing so, when the machine wakes from sleep
        let minute = |time: &DateTime<Local>| (time.date_naive(), time.hour(), time.minute());

        loop {
            let now = Local::now();

            if minute(&now) != minute(&Self::read().now) {
                Self::write().now = now;
            }

            if until(now.timestamp() + 60 - i64::from(now.second())).is_err() {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

/// Waits for a time of the clock, or until somebody sets it. A sleep would not count the time that
/// the machine itself is asleep.
fn until(second: i64) -> io::Result<()> {
    let check = |answer: i32| if answer < 0 { Err(io::Error::last_os_error()) } else { Ok(answer) };

    // SAFETY: these only read what is given to them, and the timer belongs to nobody else
    let mut timer = unsafe {
        let timer = check(libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_CLOEXEC))?;

        File::from_raw_fd(timer)
    };

    // SAFETY: it is made of numbers, and on some systems of spaces between them
    let mut once: libc::itimerspec = unsafe { std::mem::zeroed() };

    once.it_value.tv_sec = second as _;

    let when = libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET;

    // SAFETY: as above
    check(unsafe { libc::timerfd_settime(timer.as_raw_fd(), when, &once, std::ptr::null_mut()) })?;

    match timer.read(&mut [0; 8]) {
        Err(error) if error.raw_os_error() != Some(libc::ECANCELED) => Err(error),
        _ => Ok(()),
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
