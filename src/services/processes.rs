//! Running programs, for the task manager. Only read while its window is open.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use amane::Service;

use super::stats::HISTORY;
use crate::services::held::shared;

#[derive(Clone, PartialEq)]
pub struct Process {
    pub pid: u32,
    /// What it is called, which the kernel cuts off after 15 letters.
    pub name: String,
    /// The program it is a part of. The processes of a browser have names of their own, but one program.
    pub program: String,
    pub command: String,
    /// Share of one core, so it can pass 1.
    pub cpu: f32,
    /// What it has for itself, without what it shares with others.
    pub memory: u64,
}

/// The graphics card.
#[derive(Clone, PartialEq, Default)]
pub struct Card {
    pub load: f32,
    pub memory: (u64, u64),
    pub temperature: Option<f32>,
}

#[derive(Default)]
pub struct Processes {
    pub list: Vec<Process>,
    /// Which reading this is, so what is worked out from the list is only worked out once.
    pub round: u64,
    pub card: Option<Card>,
    pub card_history: VecDeque<f32>,
}

static WATCHED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn watched() -> MutexGuard<'static, bool> {
    WATCHED.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The task manager's view calls this; when it stops being drawn, reading stops too.
pub fn keep_watching() {
    *watched() = true;

    WATCHED.1.notify_all();
}

// the kernel counts processor time in hundredths of a second on every architecture Linux runs a desktop on
const TICKS: f32 = 100.0;

const PAGE: u64 = 4096;

shared!(Processes);

impl Service for Processes {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let mut before: HashMap<u32, u64> = HashMap::new();
        let mut at = Instant::now();
        let mut idle = 0;

        loop {
            idle = if std::mem::take(&mut *watched()) { 0 } else { idle + 1 };

            if idle == 3 {
                drop(WATCHED.1.wait_while(watched(), |watched| !*watched));

                continue;
            }

            let seconds = at.elapsed().as_secs_f32().max(0.1);

            at = Instant::now();

            let (list, ticks) = read_all(&before, seconds);
            let card = card();

            before = ticks;

            let mut processes = Self::write();

            if let Some(card) = &card {
                if processes.card_history.len() >= HISTORY {
                    processes.card_history.pop_front();
                }

                processes.card_history.push_back(card.load);
            }

            (processes.list, processes.card) = (list, card);

            processes.round += 1;

            // the window waits for as long as somebody writes
            drop(processes);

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

        let Some((name, used)) = fs::read_to_string(entry.path().join("stat")).ok().and_then(|stat| parse_stat(&stat)) else {
            continue;
        };

        let pages = fs::read_to_string(entry.path().join("statm")).ok().and_then(|text| own_pages(&text)).unwrap_or(0);

        // kernel threads have no memory and nothing to end
        if pages == 0 {
            continue;
        }

        let command = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let command = String::from_utf8_lossy(&command).replace('\0', " ").trim().to_string();

        let cpu = before.get(&pid).map_or(0.0, |old| used.saturating_sub(*old) as f32 / TICKS / seconds);

        ticks.insert(pid, used);

        // only the owner may read the link, for all others the command has to do
        let program = fs::read_link(entry.path().join("exe")).ok().map(|path| path.to_string_lossy().into_owned());
        let program = program_of(&program.unwrap_or_else(|| command.clone()), &name);

        list.push(Process { pid, name, program, command, cpu, memory: pages * PAGE });
    }

    (list, ticks)
}

/// The name and the processor ticks. The name can hold spaces and brackets.
pub(super) fn parse_stat(stat: &str) -> Option<(String, u64)> {
    let (start, end) = (stat.find('(')?, stat.rfind(')')?);

    let rest: Vec<&str> = stat[end + 1..].split_whitespace().collect();

    let number = |index: usize| rest.get(index)?.parse::<u64>().ok();

    Some((String::from(&stat[start + 1..end]), number(11)? + number(12)?))
}

/// Pages in memory that belong to nobody else.
fn own_pages(statm: &str) -> Option<u64> {
    let numbers: Vec<u64> = statm.split_whitespace().filter_map(|number| number.parse().ok()).collect();

    // something that shares all it has is still there
    Some(numbers.get(1)?.saturating_sub(*numbers.get(2)?).max(numbers[1].min(1)))
}

/// The file a process runs, unless that only runs a script, which then has a name of its own.
pub(super) fn program_of(path: &str, name: &str) -> String {
    const RUNNERS: [&str; 16] = [
        "python",
        "node",
        "bash",
        "sh",
        "dash",
        "fish",
        "zsh",
        "perl",
        "ruby",
        "java",
        "electron",
        "busybox",
        "wine",
        "wine-preloader",
        "wine64",
        "wine64-preloader",
    ];

    // the kernel marks a program that was replaced while it runs
    let file = path.trim_end_matches(" (deleted)").split(" -").next().unwrap_or("").rsplit('/').next().unwrap_or("").trim_start_matches('.');

    let plain = file.trim_end_matches(|letter: char| letter.is_ascii_digit() || letter == '.');

    if file.is_empty() || file.contains(' ') || RUNNERS.contains(&plain) {
        return String::from(name);
    }

    String::from(file)
}

/// How busy the graphics card is, from the driver of AMD or the tool of NVIDIA.
fn card() -> Option<Card> {
    let number = |path: &Path| fs::read_to_string(path).ok()?.trim().parse::<u64>().ok();

    for card in fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        let device = card.path().join("device");

        let Some(load) = number(&device.join("gpu_busy_percent")) else {
            continue;
        };

        let memory = |name: &str| number(&device.join(name)).unwrap_or(0);

        let sensor = fs::read_dir(device.join("hwmon")).into_iter().flatten().flatten().next();

        return Some(Card {
            load: load as f32 / 100.0,
            memory: (memory("mem_info_vram_used"), memory("mem_info_vram_total")),
            temperature: sensor.and_then(|sensor| number(&sensor.path().join("temp1_input"))).map(|degrees| degrees as f32 / 1000.0),
        });
    }

    static NVIDIA: LazyLock<bool> = LazyLock::new(|| super::has("nvidia-smi"));

    if !*NVIDIA {
        return None;
    }

    let query = "--query-gpu=utilization.gpu,memory.used,memory.total,temperature.gpu";

    let answer = Command::new("nvidia-smi").args([query, "--format=csv,noheader,nounits"]).output().ok()?;

    parse_nvidia(&String::from_utf8_lossy(&answer.stdout))
}

fn parse_nvidia(answer: &str) -> Option<Card> {
    // a value the card does not know is a word in brackets
    let numbers: Vec<Option<f32>> = answer.lines().next()?.split(',').map(|number| number.trim().parse().ok()).collect();

    let megabytes = |index: usize| numbers.get(index).copied().flatten().unwrap_or(0.0) as u64 * 1024 * 1024;

    Some(Card {
        load: numbers.first().copied().flatten()? / 100.0,
        memory: (megabytes(1), megabytes(2)),
        temperature: numbers.get(3).copied().flatten(),
    })
}

/// Asks a program to close, or ends it without asking.
pub fn end(pid: u32, force: bool) {
    let signal = if force { "-KILL" } else { "-TERM" };

    let _ = Command::new("kill").args([signal, &pid.to_string()]).spawn().map(|mut child| child.wait());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_brackets_are_read_whole() {
        let stat = "42 (Web (Content) x) S 1 1 1 0 -1 4 0 0 0 0 30 12 0 0 20 0 9 0 100 5000 77 18446";

        assert_eq!(parse_stat(stat), Some((String::from("Web (Content) x"), 42)));
        assert_eq!(own_pages("900 77 30 5 0 100 0"), Some(47));
    }

    #[test]
    fn a_process_belongs_to_a_program() {
        let programs = [
            ("/usr/lib/firefox/firefox", "Isolated Web Co"),
            ("/usr/bin/python3.13", "backup.py"),
            ("/opt/app/app (deleted)", "app"),
            ("/usr/bin/seatd -g video", "seatd"),
            ("sshd: dev [priv]", "sshd"),
            ("/opt/wine/bin/wine64-preloader", "RobloxStudioBet"),
        ];

        let names = programs.map(|(path, name)| program_of(path, name));

        assert_eq!(names, ["firefox", "backup.py", "app", "seatd", "sshd", "RobloxStudioBet"]);
    }

    #[test]
    fn the_answer_of_nvidia_is_read() {
        let card = parse_nvidia("37, 1024, 8192, 61\n").unwrap();

        assert_eq!((card.load, card.memory, card.temperature), (0.37, (1 << 30, 8 << 30), Some(61.0)));
        assert!(parse_nvidia("NVIDIA-SMI has failed").is_none());
    }
}
