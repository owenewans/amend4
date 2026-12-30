use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use amane::{Animation, Service};
use serde_json::Value;

use super::held::shared;
use super::web;
use crate::config::write_atomically;
use crate::paths;
use crate::ui::motion;

const FILE: &str = "installed";
const ADDRESS: &str = "https://github.com/owenewans/amend4/releases/latest/download/installed";
const RELEASES: &str = "https://api.github.com/repos/owenewans/amend4/releases?per_page=100";

const FIRST: Duration = Duration::from_secs(8);
const EVERY: Duration = Duration::from_secs(60 * 60);
const FRESH: Duration = Duration::from_secs(10 * 60);

const YES: &str = "yes";
const NO: &str = "no";
const COUNTED: &str = "counted";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Answer {
    pub agreed: Option<bool>,
    pub counted: bool,
}

impl Answer {
    fn parse(text: &str) -> Self {
        let has = |word: &str| text.split_whitespace().any(|known| known == word);

        let agreed = match () {
            () if has(NO) => Some(false),
            () if has(YES) => Some(true),
            () => None,
        };

        Self { agreed, counted: has(COUNTED) }
    }

    fn text(self) -> String {
        let agreed = self.agreed.map(|agreed| if agreed { YES } else { NO });

        let words: Vec<&str> = agreed.into_iter().chain(self.counted.then_some(COUNTED)).collect();

        format!("{}\n", words.join(" "))
    }

    fn is_due(self) -> bool {
        self.agreed == Some(true) && !self.counted
    }
}

pub struct Counting {
    pub answer: Answer,
    pub total: Option<u64>,
    looked: Option<Instant>,
    shown: Animation,
}

shared!(Counting);

static BUSY: Mutex<()> = Mutex::new(());

impl Service for Counting {
    fn new() -> Self {
        let known = fs::read_to_string(paths::state(FILE)).unwrap_or_default();

        Self { answer: Answer::parse(&known), total: None, looked: None, shown: motion::animation(260) }
    }

    fn listen() {}
}

impl Counting {
    pub fn progress(&self) -> f32 {
        self.shown.value()
    }
}

pub fn serve() {
    thread::spawn(|| {
        thread::sleep(FIRST);

        if Counting::read().answer.agreed.is_none() {
            Counting::write().shown.to(1.0);
        }

        loop {
            count();

            thread::sleep(EVERY);
        }
    });
}

pub fn answer(agreed: bool) {
    let mut counting = Counting::write();

    counting.answer.agreed = Some(agreed);
    counting.shown.to(0.0);

    keep(&paths::state(FILE), counting.answer);

    drop(counting);

    if agreed {
        thread::spawn(|| {
            count();
            refresh();
        });
    }
}

pub fn refresh() {
    let counting = Counting::read();

    let is_fresh = counting.looked.is_some_and(|looked| looked.elapsed() < FRESH);

    if counting.answer.agreed != Some(true) || is_fresh {
        return;
    }

    drop(counting);

    let Some(total) = web::json(RELEASES).as_ref().and_then(sum) else {
        return;
    };

    let mut counting = Counting::write();

    counting.total = Some(total);
    counting.looked = Some(Instant::now());
}

fn count() {
    let Ok(_busy) = BUSY.try_lock() else {
        return;
    };

    if !Counting::read().answer.is_due() {
        return;
    }

    let file = paths::cache(FILE);

    if !web::download(ADDRESS, &file, web::SHORT) {
        return;
    }

    let _ = fs::remove_file(&file);

    let mut counting = Counting::write();

    counting.answer.counted = true;

    keep(&paths::state(FILE), counting.answer);
}

fn keep(file: &Path, answer: Answer) {
    if let Err(error) = write_atomically(file, &answer.text()) {
        eprintln!("amend4: could not write {}: {error}", file.display());
    }
}

fn sum(releases: &Value) -> Option<u64> {
    let assets = releases.as_array()?.iter().filter_map(|release| release["assets"].as_array()).flatten();

    Some(assets.filter(|asset| asset["name"] == FILE).filter_map(|asset| asset["download_count"].as_u64()).sum())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_are_kept() {
        for agreed in [None, Some(false), Some(true)] {
            for counted in [false, true] {
                let answer = Answer { agreed, counted };

                assert_eq!(Answer::parse(&answer.text()), answer);
            }
        }

        assert_eq!(Answer::parse(""), Answer::default());
    }

    #[test]
    fn only_who_agreed_is_counted_and_only_once() {
        assert!(Answer::parse("yes").is_due());

        for text in ["", "no", "yes counted", "no counted", "yes no"] {
            assert!(!Answer::parse(text).is_due(), "{text}");
        }
    }

    #[test]
    fn every_release_is_added_up() {
        let releases = json!([
            { "assets": [{ "name": "installed", "download_count": 3 }, { "name": "amend4-x86_64", "download_count": 90 }] },
            { "assets": [] },
            { "assets": [{ "name": "installed", "download_count": 4 }] },
        ]);

        assert_eq!(sum(&releases), Some(7));
        assert_eq!(sum(&json!({ "message": "rate limit" })), None);
    }
}
