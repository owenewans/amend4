//! Running programs, for the task manager. Only read while its window is open.

use std::collections::HashMap;
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use amane::Service;

#[derive(Clone, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    pub command: String,
    /// Share of one core, so it can pass 1.
    pub cpu: f32,
    pub memory: u64,
}

#[derive(Default)]
pub struct Processes {
    pub list: Vec<Process>,
}

static WATCHED: AtomicBool = AtomicBool::new(false);

/// The task manager's view calls this; when it stops being drawn, reading stops too.
pub fn keep_watching() {
    WATCHED.store(true, Ordering::Relaxed);
}

// the kernel counts processor time in hundredths of a second on every architecture Linux runs a desktop on
const TICKS: f32 = 100.0;

impl Service for Processes {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let mut before: HashMap<u32, u64> = HashMap::new();
        let mut at = Instant::now();
        let mut idle = 0;

        loop {
            if WATCHED.swap(false, Ordering::Relaxed) {
                idle = 0;
            } else {
                idle += 1;
            }

            if idle < 3 {
                let seconds = at.elapsed().as_secs_f32().max(0.1);

                at = Instant::now();

                let (list, ticks) = read_all(&before, seconds);

                before = ticks;

                Self::write().list = list;
            }

            std::thread::sleep(Duration::from_millis(1500));
        }
    }
}

fn read_all(before: &HashMap<u32, u64>, seconds: f32) -> (Vec<Process>, HashMap<u32, u64>) {
    let mut list = Vec::new();
    let mut ticks = HashMap::new();

    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };

        let Some((name, used, pages)) =
            fs::read_to_string(entry.path().join("stat")).ok().and_then(|stat| parse_stat(&stat))
        else {
            continue;
        };

        // kernel threads have no memory and nothing to end
        if pages == 0 {
            continue;
        }

        let command = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let command = String::from_utf8_lossy(&command).replace('\0', " ").trim().to_string();

        let cpu = before.get(&pid).map_or(0.0, |old| used.saturating_sub(*old) as f32 / TICKS / seconds);

        ticks.insert(pid, used);

        list.push(Process { pid, name, command, cpu, memory: pages * 4096 });
    }

    (list, ticks)
}

/// The name, processor ticks and pages in memory. The name can hold spaces and brackets.
fn parse_stat(stat: &str) -> Option<(String, u64, u64)> {
    let (start, end) = (stat.find('(')?, stat.rfind(')')?);

    let rest: Vec<&str> = stat[end + 1..].split_whitespace().collect();

    let number = |index: usize| rest.get(index)?.parse::<u64>().ok();

    Some((String::from(&stat[start + 1..end]), number(11)? + number(12)?, number(21)?))
}

/// Asks a program to close, or ends it without asking.
pub fn end(pid: u32, force: bool) {
    let signal = if force { "-KILL" } else { "-TERM" };

    let _ = Command::new("kill").args([signal, &pid.to_string()]).spawn().map(|mut child| child.wait());
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_with_brackets_are_read_whole() {
        let stat = "42 (Web (Content) x) S 1 1 1 0 -1 4 0 0 0 0 30 12 0 0 20 0 9 0 100 5000 77 18446";

        assert_eq!(super::parse_stat(stat), Some((String::from("Web (Content) x"), 42, 77)));
    }
}
