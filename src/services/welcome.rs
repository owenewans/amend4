use std::fs;
use std::thread;
use std::time::Duration;

use amane::{Animation, Service};

use super::held::shared;
use crate::config::write_atomically;
use crate::paths;
use crate::ui::motion;

const FILE: &str = "welcomed";
const NEW: &str = "new";
const NOW: &str = env!("AMEND4_VERSION");
const FIRST: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reason {
    New,
    Updated,
}

pub struct Welcome {
    pub reason: Reason,
    shown: Animation,
}

shared!(Welcome);

impl Service for Welcome {
    fn new() -> Self {
        Self { reason: Reason::New, shown: motion::animation(300) }
    }

    fn listen() {}
}

impl Welcome {
    pub fn progress(&self) -> f32 {
        self.shown.value()
    }
}

pub fn serve() {
    let is_known = paths::config_file().exists() || paths::state("").exists();

    let seen = fs::read_to_string(paths::state(FILE)).unwrap_or_default();

    let Some(reason) = reason(is_known, seen.trim(), NOW) else {
        return;
    };

    if reason == Reason::New {
        keep(NEW);
    }

    thread::spawn(move || {
        thread::sleep(FIRST);

        let mut welcome = Welcome::write();

        welcome.reason = reason;
        welcome.shown.to(1.0);
    });
}

pub fn close() {
    Welcome::write().shown.to(0.0);

    keep(NOW);
}

fn keep(seen: &str) {
    let file = paths::state(FILE);

    if let Err(error) = write_atomically(&file, &format!("{seen}\n")) {
        eprintln!("amend4: could not write {}: {error}", file.display());
    }
}

fn reason(is_known: bool, seen: &str, now: &str) -> Option<Reason> {
    match () {
        () if !is_known || seen == NEW => Some(Reason::New),
        () if parts(now) > parts(seen) => Some(Reason::Updated),
        () => None,
    }
}

fn parts(version: &str) -> Vec<u32> {
    version.split('.').filter_map(|part| part.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greets_once_for_every_version() {
        assert_eq!(reason(false, "", "0.3.0"), Some(Reason::New));
        assert_eq!(reason(true, NEW, "0.3.0"), Some(Reason::New));
        assert_eq!(reason(true, "", "0.3.0"), Some(Reason::Updated));
        assert_eq!(reason(true, "0.2.0", "0.3.0"), Some(Reason::Updated));
        assert_eq!(reason(true, "0.9.0", "0.10.0"), Some(Reason::Updated));

        for seen in ["0.3.0", "0.3.1", "1.0.0"] {
            assert_eq!(reason(true, seen, "0.3.0"), None, "{seen}");
        }
    }
}
