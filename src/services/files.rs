//! File search for the launcher, with `fd` when it is installed.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use amane::Service;

use crate::paths;
use crate::services::held::shared;

#[derive(Default)]
pub struct Files {
    pub query: String,
    pub found: Vec<PathBuf>,
}

shared!(Files);

impl Service for Files {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// One letter would find almost everything.
pub const SHORTEST: usize = 2;

pub fn is_there() -> bool {
    super::has("fd") || super::has("fdfind")
}

static WANTED: Mutex<String> = Mutex::new(String::new());

/// Looks for files whose name holds the query, once typing has paused.
pub fn search(query: &str) {
    let query = String::from(query.trim());

    if let Ok(mut wanted) = WANTED.lock() {
        wanted.clone_from(&query);
    }

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));

        let current = |query: &str| WANTED.lock().is_ok_and(|wanted| *wanted == query);

        if query.len() < SHORTEST || !current(&query) {
            return;
        }

        let program = if super::has("fd") { "fd" } else { "fdfind" };

        let answer = Command::new(program)
            .args(["--max-results", "30", "--fixed-strings", "--ignore-case", "--absolute-path", "--", &query])
            .arg(paths::home())
            .stderr(Stdio::null())
            .output();

        let Ok(answer) = answer else {
            return;
        };

        if !current(&query) {
            return;
        }

        let found = String::from_utf8_lossy(&answer.stdout).lines().map(PathBuf::from).collect();

        *Files::write() = Files { query, found };
    });
}
