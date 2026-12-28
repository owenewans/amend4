//! Things to do, with the time they are due and a reminder when it comes.

use std::fs;
use std::time::Duration;

use amane::Service;
use chrono::{Datelike, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike, Weekday};
use serde::{Deserialize, Serialize};

use super::notify::Note;
use crate::config::write_atomically;
use crate::i18n::t;
use crate::paths;
use crate::services::held::shared;
use crate::ui::icons;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: u32,
    pub text: String,
    pub done: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<Due>,
    /// The reminder has come up already.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    told: bool,
}

/// When something is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Due {
    pub at: NaiveDateTime,
    /// Off when only the day matters.
    pub timed: bool,
}

/// The hour a reminder comes for something that only has a day.
const MORNING: u32 = 9;

impl Due {
    fn day(day: NaiveDate) -> Self {
        Self { at: day.and_time(NaiveTime::from_hms_opt(MORNING, 0, 0).expect("a time of day")), timed: false }
    }

    pub fn date(self) -> NaiveDate {
        self.at.date()
    }

    pub fn is_past(self, now: NaiveDateTime) -> bool {
        if self.timed { self.at <= now } else { self.date() < now.date() }
    }

    /// "18:30", "Tomorrow 9:00", "Fri 2 Jan".
    pub fn text(self, today: NaiveDate) -> String {
        let days = (self.date() - today).num_days();

        let day = match days {
            0 => String::from(t("Today", "Сегодня")),
            1 => String::from(t("Tomorrow", "Завтра")),
            -1 => String::from(t("Yesterday", "Вчера")),
            _ => super::clock::short(self.date()),
        };

        let time = super::clock::time_text(self.at.hour(), self.at.minute());

        match (self.timed, days) {
            (true, 0) => time,
            (true, _) => format!("{day} {time}"),
            _ => day,
        }
    }
}

pub struct Todo {
    pub tasks: Vec<Task>,
    next: u32,
}

shared!(Todo);

impl Service for Todo {
    fn new() -> Self {
        let text = fs::read_to_string(paths::state("todo.json")).unwrap_or_default();

        let mut tasks: Vec<Task> = serde_json::from_str(&text).unwrap_or_default();

        // older files have no numbers
        for index in 0..tasks.len() {
            if tasks[index].id == 0 {
                tasks[index].id = tasks.iter().map(|task| task.id).max().unwrap_or(0) + 1;
            }
        }

        let next = tasks.iter().map(|task| task.id).max().unwrap_or(0) + 1;

        Self { tasks, next }
    }

    fn listen() {
        loop {
            Self::remind();

            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

impl Todo {
    fn change(edit: impl FnOnce(&mut Self)) {
        let mut todo = Self::write();

        edit(&mut todo);

        let text = serde_json::to_string_pretty(&todo.tasks).expect("tasks are plain data");

        if let Err(error) = write_atomically(&paths::state("todo.json"), &text) {
            eprintln!("amend4: could not save the to-do list: {error}");
        }
    }

    fn task(id: u32, edit: impl FnOnce(&mut Task)) {
        Self::change(|todo| {
            if let Some(task) = todo.tasks.iter_mut().find(|task| task.id == id) {
                edit(task);
            }
        });
    }

    /// Adds what was typed. A time or a day in it becomes when it is due.
    pub fn add(typed: &str) {
        let (text, due) = parse(typed, Local::now().naive_local());

        if !text.is_empty() {
            Self::change(|todo| {
                todo.tasks.push(Task { id: todo.next, text, due, ..Default::default() });

                todo.next += 1;
            });
        }
    }

    /// Changes a task to what was typed. It keeps its time when there is none in that.
    pub fn edit(id: u32, typed: &str) {
        let (text, due) = parse(typed, Local::now().naive_local());

        if text.is_empty() {
            return Self::remove(id);
        }

        Self::task(id, |task| {
            task.text = text;

            if due.is_some() {
                (task.due, task.told) = (due, false);
            }
        });
    }

    pub fn toggle(id: u32) {
        Self::task(id, |task| task.done = !task.done);
    }

    pub fn undated(id: u32) {
        Self::task(id, |task| task.due = None);
    }

    pub fn remove(id: u32) {
        Self::change(|todo| todo.tasks.retain(|task| task.id != id));
    }

    pub fn clear_done() {
        Self::change(|todo| todo.tasks.retain(|task| !task.done));
    }

    fn later(id: u32, minutes: i64) {
        let at = Local::now().naive_local() + TimeDelta::minutes(minutes);

        Self::task(id, |task| (task.due, task.told) = (Some(Due { at, timed: true }), false));
    }

    /// How many are still to be done, and whether one of them is late.
    pub fn open(&self) -> (usize, bool) {
        let now = Local::now().naive_local();

        let open = self.tasks.iter().filter(|task| !task.done);

        (open.clone().count(), open.clone().any(|task| task.due.is_some_and(|due| due.is_past(now))))
    }

    /// The open ones by when they are due, then the ones without a time, then what is done.
    pub fn sorted(&self) -> Vec<&Task> {
        let mut tasks: Vec<&Task> = self.tasks.iter().collect();

        tasks.sort_by_key(|task| (task.done, task.due.is_none(), task.due));

        tasks
    }

    /// Shows a notification for everything that has just become due.
    fn remind() {
        let now = Local::now().naive_local();

        let is_due = |task: &Task| !task.done && !task.told && task.due.is_some_and(|due| due.at <= now);

        let due: Vec<Task> = Self::read().tasks.iter().filter(|task| is_due(task)).cloned().collect();

        if due.is_empty() {
            return;
        }

        Self::change(|todo| {
            for task in todo.tasks.iter_mut().filter(|task| is_due(task)) {
                task.told = true;
            }
        });

        for task in due {
            let when = task.due.map(|due| due.text(now.date())).unwrap_or_default();

            let id = task.id;

            Note::new(&task.text, &when)
                .from(t("To-do", "Дела"))
                .symbol(icons::CHECKLIST)
                .aloud()
                .action("done", t("Done", "Готово"), move || Self::task(id, |task| task.done = true))
                .action("later", t("In 10 min", "Через 10 мин"), move || Self::later(id, 10))
                .send();
        }
    }
}

/// Finds a day or a time in what was typed, in English or in Russian, and takes it out.
pub fn parse(typed: &str, now: NaiveDateTime) -> (String, Option<Due>) {
    let words: Vec<&str> = typed.split_whitespace().collect();
    let small: Vec<String> = words.iter().map(|word| word.trim_matches([',', '.', ';']).to_lowercase()).collect();

    let mut used = vec![false; words.len()];

    let mut day: Option<NaiveDate> = None;
    let mut time: Option<NaiveTime> = None;
    let mut exact: Option<NaiveDateTime> = None;

    let mut at = 0;

    while at < small.len() {
        let word = small[at].as_str();
        let next = small.get(at + 1).map_or("", String::as_str);

        // "in 20 minutes", "через 2 часа", "через час"
        if exact.is_none() && matches!(word, "in" | "через") {
            let (count, unit, length) = match next.parse::<i64>() {
                Ok(count) => (count, small.get(at + 2).map_or("", String::as_str), 3),
                Err(_) => (1, next, 2),
            };

            if let Some(minutes) = minutes(unit).filter(|_| (1..=100_000).contains(&count)) {
                exact = Some(now + TimeDelta::minutes(minutes * count));

                used[at..at + length].fill(true);

                at += length;

                continue;
            }
        }

        let joins = matches!(word, "at" | "on" | "в" | "во" | "к" | "до" | "by" | "till" | "until");

        // the word before a day or a time goes with it
        let (tested, length) = if joins && at + 1 < small.len() { (next, 2) } else { (word, 1) };

        if day.is_none()
            && let Some(found) = day_of(tested, now.date())
        {
            day = Some(found);
        } else if time.is_none()
            && let Some((found, extra)) = time_of(tested, small.get(at + length).map_or("", String::as_str))
        {
            time = Some(found);

            used[at..at + length + extra].fill(true);

            at += length + extra;

            continue;
        } else {
            at += 1;

            continue;
        }

        used[at..at + length].fill(true);

        at += length;
    }

    let due = match (exact, day, time) {
        (Some(at), ..) => Some(Due { at, timed: true }),
        (None, Some(day), Some(time)) => Some(Due { at: day.and_time(time), timed: true }),
        (None, Some(day), None) => Some(Due::day(day)),
        // a time that is over for today is meant for tomorrow
        (None, None, Some(time)) => {
            let day = if time > now.time() { now.date() } else { now.date() + Days::new(1) };

            Some(Due { at: day.and_time(time), timed: true })
        }
        _ => None,
    };

    let rest: Vec<&str> = words.iter().zip(&used).filter(|(_, used)| !**used).map(|(word, _)| *word).collect();

    // nothing but a time is no task, so then the words stay
    if rest.is_empty() { (words.join(" "), None) } else { (rest.join(" "), due) }
}

fn minutes(unit: &str) -> Option<i64> {
    match unit {
        "min" | "mins" | "minute" | "minutes" | "m" | "мин" | "минуту" | "минуты" | "минут" | "м" => Some(1),
        "h" | "hour" | "hours" | "ч" | "час" | "часа" | "часов" => Some(60),
        "day" | "days" | "день" | "дня" | "дней" => Some(60 * 24),
        "week" | "weeks" | "неделю" | "недели" | "недель" => Some(60 * 24 * 7),
        _ => None,
    }
}

fn day_of(word: &str, today: NaiveDate) -> Option<NaiveDate> {
    const DAYS: [(&[&str], Weekday); 7] = [
        (&["mon", "monday", "пн", "понедельник"], Weekday::Mon),
        (&["tue", "tuesday", "вт", "вторник"], Weekday::Tue),
        (&["wed", "wednesday", "ср", "среда", "среду"], Weekday::Wed),
        (&["thu", "thursday", "чт", "четверг"], Weekday::Thu),
        (&["fri", "friday", "пт", "пятница", "пятницу"], Weekday::Fri),
        (&["sat", "saturday", "сб", "суббота", "субботу"], Weekday::Sat),
        (&["sun", "sunday", "вс", "воскресенье"], Weekday::Sun),
    ];

    match word {
        "today" | "сегодня" => return Some(today),
        "tomorrow" | "завтра" => return Some(today + Days::new(1)),
        "послезавтра" => return Some(today + Days::new(2)),
        _ => {}
    }

    if let Some((_, wanted)) = DAYS.iter().find(|(names, _)| names.contains(&word)) {
        let ahead = (wanted.num_days_from_monday() + 7 - today.weekday().num_days_from_monday()) % 7;

        // the same day of the week is meant for the next one
        return Some(today + Days::new(u64::from(if ahead == 0 { 7 } else { ahead })));
    }

    // "31.12" and "31.12.2027"
    let mut parts = word.split('.');

    let (day, month) = (parts.next()?.parse().ok()?, parts.next().filter(|month| month.len() == 2)?.parse().ok()?);

    match parts.next() {
        Some(year) => NaiveDate::from_ymd_opt(year.parse().ok().filter(|year| *year > 2000)?, month, day),
        None => NaiveDate::from_ymd_opt(today.year(), month, day)
            .filter(|date| *date >= today)
            .or_else(|| NaiveDate::from_ymd_opt(today.year() + 1, month, day)),
    }
}

/// Reads "18:30", "9am" and "9 pm". Says how many words after it belong to it.
fn time_of(word: &str, next: &str) -> Option<(NaiveTime, usize)> {
    let (digits, half, extra) = if let Some(digits) = word.strip_suffix("am") {
        (digits, Some(0), 0)
    } else if let Some(digits) = word.strip_suffix("pm") {
        (digits, Some(12), 0)
    } else {
        match next {
            "am" => (word, Some(0), 1),
            "pm" => (word, Some(12), 1),
            _ => (word, None, 0),
        }
    };

    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) => (hour, minute.parse().ok().filter(|_| minute.len() == 2)?),
        // a bare number is a number
        None if half.is_some() => (digits, 0),
        None => return None,
    };

    let hour: u32 = hour.parse().ok()?;

    let hour = match half {
        Some(half) => (1..=12).contains(&hour).then_some(hour % 12 + half)?,
        None => hour,
    };

    Some((NaiveTime::from_hms_opt(hour, minute, 0)?, extra))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Monday.
    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 28).unwrap().and_hms_opt(12, 0, 0).unwrap()
    }

    fn read(typed: &str) -> (String, String) {
        let (text, due) = parse(typed, now());

        (text, due.map_or_else(String::new, |due| due.at.format(if due.timed { "%m-%d %H:%M" } else { "%m-%d" }).to_string()))
    }

    #[test]
    fn times_and_days_are_taken_out_of_the_text() {
        let is = |typed: &str, text: &str, due: &str| assert_eq!(read(typed), (String::from(text), String::from(due)), "{typed}");

        is("buy milk", "buy milk", "");
        is("call mum at 18:30", "call mum", "12-28 18:30");
        is("call mum 9:00", "call mum", "12-29 09:00");
        is("tomorrow send the letter", "send the letter", "12-29");
        is("tea in 5 min", "tea", "12-28 12:05");
        is("report on friday at 5 pm", "report", "01-01 17:00");
        is("run 7am", "run", "12-29 07:00");
        is("забрать посылку завтра в 14:15", "забрать посылку", "12-29 14:15");
        is("в среду к врачу 10:00", "к врачу", "12-30 10:00");
        is("через час выключить духовку", "выключить духовку", "12-28 13:00");
        is("отчёт до 31.12", "отчёт", "12-31");
        is("подарок 07.01", "подарок", "01-07");
    }

    #[test]
    fn numbers_and_words_stay_what_they_are() {
        let is = |typed: &str| assert_eq!(read(typed), (String::from(typed), String::new()));

        is("buy 2 lamps");
        is("read chapter 3.14");
        is("18:30");
        is("log in");
        is("25:00 is no time");
        is("в магазин");
    }

    #[test]
    fn what_is_due_first_stands_first() {
        let task = |id, due: Option<(u32, u32)>, done| Task {
            id,
            done,
            due: due.map(|(day, hour)| Due {
                at: NaiveDate::from_ymd_opt(2027, 1, day).unwrap().and_hms_opt(hour, 0, 0).unwrap(),
                timed: true,
            }),
            ..Default::default()
        };

        let tasks = vec![task(1, None, false), task(2, Some((2, 9)), true), task(3, Some((3, 9)), false), task(4, Some((2, 18)), false)];

        let todo = Todo { tasks, next: 5 };

        assert_eq!(todo.sorted().iter().map(|task| task.id).collect::<Vec<_>>(), [4, 3, 1, 2]);
    }

    #[test]
    fn older_lists_are_still_read() {
        let tasks: Vec<Task> = serde_json::from_str(r#"[{"text":"milk","done":true}]"#).unwrap();

        assert_eq!((tasks[0].text.as_str(), tasks[0].done, tasks[0].due), ("milk", true, None));
    }
}
