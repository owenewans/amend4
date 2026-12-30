use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;
use serde_json::Value;

use super::held::shared;
use super::{updates, web};
use crate::config::write_atomically;
use crate::paths;

const FILE: &str = "installed";
const DOWNLOADS: &str = "https://github.com/owenewans/amend4/releases/download/";
const RELEASES: &str = "https://api.github.com/repos/owenewans/amend4/releases?per_page=100";

const FIRST: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(60 * 60);
const FRESH: Duration = Duration::from_secs(10 * 60);

const YES: &str = "yes";
const NO: &str = "no";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub agreed: Option<bool>,
    counted: Vec<String>,
}

impl Answer {
    fn parse(text: &str) -> Self {
        let mut words = text.split_whitespace();

        let agreed = match words.next() {
            Some(YES) => Some(true),
            Some(NO) => Some(false),
            _ => return Self::default(),
        };

        Self { agreed, counted: words.map(String::from).collect() }
    }

    fn text(&self) -> String {
        let agreed = self.agreed.map(|agreed| if agreed { YES } else { NO });

        let words: Vec<&str> = agreed.into_iter().chain(self.counted.iter().map(String::as_str)).collect();

        format!("{}\n", words.join(" "))
    }

    pub fn is_counted(&self, branch: &str) -> bool {
        self.counted.iter().any(|known| known == branch)
    }

    fn is_due(&self, branch: &str) -> bool {
        self.agreed == Some(true) && !self.is_counted(branch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Total {
    pub branch: u64,
    pub all: u64,
}

pub struct Counting {
    pub answer: Answer,
    pub total: Option<Total>,
    looked: Option<Instant>,
}

shared!(Counting);

static BUSY: Mutex<()> = Mutex::new(());

impl Service for Counting {
    fn new() -> Self {
        let known = fs::read_to_string(paths::state(FILE)).unwrap_or_default();

        Self { answer: Answer::parse(&known), total: None, looked: None }
    }

    fn listen() {}
}

pub fn serve() {
    thread::spawn(|| {
        thread::sleep(FIRST);

        loop {
            count();

            thread::sleep(EVERY);
        }
    });
}

pub fn answer(agreed: bool) {
    let mut counting = Counting::write();

    counting.answer.agreed = Some(agreed);

    keep(&paths::state(FILE), &counting.answer);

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

    let Some(total) = web::json(RELEASES).as_ref().and_then(|releases| sum(releases, updates::own_branch())) else {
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

    let branch = updates::own_branch();

    if !Counting::read().answer.is_due(branch) {
        return;
    }

    let Some(address) = web::json(RELEASES).as_ref().and_then(|releases| address(releases, branch)) else {
        return;
    };

    let file = paths::cache(FILE);

    if !web::download(&address, &file, web::SHORT) {
        return;
    }

    let _ = fs::remove_file(&file);

    let mut counting = Counting::write();

    counting.answer.counted.push(String::from(branch));

    keep(&paths::state(FILE), &counting.answer);
}

fn keep(file: &Path, answer: &Answer) {
    if let Err(error) = write_atomically(file, &answer.text()) {
        eprintln!("amend4: could not write {}: {error}", file.display());
    }
}

fn name(branch: &str) -> String {
    let branch: String = branch.chars().map(|known| if known.is_ascii_alphanumeric() || "._-".contains(known) { known } else { '.' }).collect();

    format!("{FILE}-{branch}")
}

fn files(releases: &Value) -> Option<impl Iterator<Item = (&str, &Value)>> {
    let files = releases.as_array()?.iter().filter_map(|release| release["assets"].as_array()).flatten();

    Some(files.filter_map(|file| Some((file["name"].as_str()?, file))))
}

fn address(releases: &Value, branch: &str) -> Option<String> {
    let wanted = name(branch);

    let (_, file) = files(releases)?.find(|(name, _)| *name == wanted)?;

    file["browser_download_url"].as_str().filter(|address| address.starts_with(DOWNLOADS)).map(String::from)
}

fn sum(releases: &Value, branch: &str) -> Option<Total> {
    let wanted = name(branch);
    let start = name("");

    let mut total = Total { branch: 0, all: 0 };

    for (name, file) in files(releases)?.filter(|(name, _)| name.starts_with(&start)) {
        let count = file["download_count"].as_u64().unwrap_or(0);

        total.all += count;

        if name == wanted {
            total.branch += count;
        }
    }

    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_are_kept() {
        for text in ["no", "yes", "yes main", "no main tv.gif"] {
            assert_eq!(Answer::parse(text).text(), format!("{text}\n"));
        }

        assert_eq!(Answer::parse(""), Answer::default());
    }

    #[test]
    fn only_who_agreed_is_counted_and_once_for_every_branch() {
        for text in ["yes", "yes main"] {
            assert!(Answer::parse(text).is_due("tv.gif"), "{text}");
        }

        for text in ["", "no", "yes tv.gif", "yes main tv.gif", "no main"] {
            assert!(!Answer::parse(text).is_due("tv.gif"), "{text}");
        }
    }

    fn releases() -> Value {
        let file = |release: &str, name: &str, count: u64| {
            json!({ "name": name, "download_count": count, "browser_download_url": format!("{DOWNLOADS}{release}/{name}") })
        };

        json!([
            { "assets": [file("c", "installed-main", 2), file("c", "amend4-x86_64", 90)] },
            { "assets": [] },
            { "assets": [file("b", "installed-main", 3), file("b", "installed-tv.gif", 4)] },
            { "assets": [file("a", "installed-tv.gif", 5)] },
        ])
    }

    #[test]
    fn every_branch_is_added_up() {
        assert_eq!(sum(&releases(), "tv.gif"), Some(Total { branch: 9, all: 14 }));
        assert_eq!(sum(&releases(), "main"), Some(Total { branch: 5, all: 14 }));
        assert_eq!(sum(&releases(), "tv"), Some(Total { branch: 0, all: 14 }));
        assert_eq!(sum(&json!({ "message": "rate limit" }), "main"), None);
    }

    #[test]
    fn the_newest_file_of_the_branch_is_taken() {
        assert_eq!(address(&releases(), "tv.gif"), Some(format!("{DOWNLOADS}b/installed-tv.gif")));
        assert_eq!(address(&releases(), "main"), Some(format!("{DOWNLOADS}c/installed-main")));
        assert_eq!(address(&releases(), "other"), None);

        let foreign = json!([{ "assets": [{ "name": "installed-main", "browser_download_url": "https://example.org/installed-main" }] }]);

        assert_eq!(address(&foreign, "main"), None);
        assert_eq!(name("fix/a b"), "installed-fix.a.b");
    }
}
