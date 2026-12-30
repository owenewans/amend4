use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use amane::{Animation, Service};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use super::held::shared;
use super::notify::Note;
use super::processes::program_of;
use super::session::compositor_process;
use super::stats::size_text;
use crate::config::{Settings, WhenFull, write_privately};
use crate::i18n::{plural, russian, t};
use crate::ui::{icons, motion};
use crate::{paths, restart};

const REPORT: &str = "memory/report.json";
const LAST: &str = "memory/last.json";

const MEGABYTE: u64 = 1 << 20;
const GIGABYTE: u64 = 1 << 30;

const CALM: Duration = Duration::from_secs(2);
const TIGHT: Duration = Duration::from_millis(500);
const EACH: i64 = 10;
const KEPT: i64 = 15 * 60;
const WRITTEN: Duration = Duration::from_secs(5);
const AGAIN: i64 = 120;
const TOLD: i64 = 5 * 60;
const GOES: Duration = Duration::from_secs(3);
const SETTLES: Duration = Duration::from_millis(700);
const APPEARS: Duration = Duration::from_secs(3);

const SEEN: u64 = 50 * MEGABYTE;
const SHOWN: usize = 8;
const LINES: usize = 40;
const LONGEST: usize = 240;

const SPARED: [&str; 33] = [
    "systemd",
    "(sd-pam)",
    "dbus-daemon",
    "dbus-broker",
    "dbus-broker-launch",
    "pipewire",
    "pipewire-pulse",
    "wireplumber",
    "pulseaudio",
    "Xwayland",
    "xwayland-satellite",
    "gnome-keyring-daemon",
    "kwalletd5",
    "kwalletd6",
    "ssh-agent",
    "gpg-agent",
    "fcitx5",
    "ibus-daemon",
    "start-hyprland",
    "Hyprland",
    "niri",
    "sway",
    "mango",
    "jay",
    "uwsm",
    "greetd",
    "login",
    "seatd",
    "elogind",
    "turnstiled",
    "runit",
    "s6-svscan",
    "dinit",
];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Level {
    total: u64,
    available: u64,
    swap_total: u64,
    swap_free: u64,
    shared: u64,
    pressure: f32,
}

impl Level {
    fn now() -> Self {
        let text = |path: &str| fs::read_to_string(path).unwrap_or_default();

        Self { pressure: pressure(&text("/proc/pressure/memory")), ..Self::parse(&text("/proc/meminfo")) }
    }

    fn parse(text: &str) -> Self {
        let bytes = |name: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok())
                .unwrap_or(0)
                * 1024
        };

        Self {
            total: bytes("MemTotal"),
            available: bytes("MemAvailable"),
            swap_total: bytes("SwapTotal"),
            swap_free: bytes("SwapFree"),
            shared: bytes("Shmem"),
            pressure: 0.0,
        }
    }

    fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    fn share(&self) -> f32 {
        self.available as f32 / self.total.max(1) as f32
    }

    fn is_full(&self) -> bool {
        if self.total == 0 {
            return false;
        }

        let little = (self.total / 16).min(GIGABYTE);
        let nothing = (self.total / 32).min(GIGABYTE / 2);

        let no_swap = self.swap_free * 10 <= self.swap_total;

        (self.available < little && (no_swap || self.pressure > 25.0)) || (self.available < nothing && self.pressure > 10.0)
    }
}

fn pressure(text: &str) -> f32 {
    text.lines()
        .find_map(|line| line.strip_prefix("full ")?.split_whitespace().next()?.strip_prefix("avg10=")?.parse().ok())
        .unwrap_or(0.0)
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Closed,
    Told,
    Froze,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Share {
    pub name: String,
    pub bytes: u64,
    pub grown: u64,
    pub command: String,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Happened {
    Started(String),
    Grew { name: String, by: u64, to: u64, seconds: i64 },
    Full { used: u64, swap: u64 },
    Closed { count: usize, freed: u64 },
    Stopped,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Event {
    pub at: i64,
    pub what: Happened,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Report {
    pub kind: Kind,
    pub at: i64,
    pub boot: String,
    pub total: u64,
    pub available: u64,
    pub swap: (u64, u64),
    pub after: u64,
    pub programs: Vec<Share>,
    pub shared: u64,
    pub compressed: u64,
    pub rest: u64,
    pub history: Vec<(i64, f32)>,
    pub events: Vec<Event>,
    pub closed: Vec<String>,
    pub journal: Vec<String>,
    pub seen: bool,
}

pub fn clock(at: i64) -> String {
    local(at).format("%H:%M:%S").to_string()
}

pub fn day(at: i64) -> String {
    local(at).format("%d.%m.%Y %H:%M").to_string()
}

fn local(at: i64) -> DateTime<Local> {
    DateTime::from_timestamp(at, 0).unwrap_or_default().with_timezone(&Local)
}

pub fn size(bytes: u64) -> String {
    size_text(bytes as f64).replace(' ', "\u{a0}")
}

impl Report {
    pub fn largest(&self) -> Option<&Share> {
        self.programs.first()
    }

    pub fn grown(&self) -> Option<&Share> {
        self.programs.iter().max_by_key(|share| share.grown).filter(|share| share.grown >= 300 * MEGABYTE)
    }

    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::Closed => t("The memory was full", "Закончилась оперативная память"),
            Kind::Told => t("The memory is almost full", "Памяти почти не осталось"),
            Kind::Froze => t("The computer went off with full memory", "Компьютер выключился с полной памятью"),
        }
    }

    pub fn about(&self) -> String {
        let mut said = Vec::new();

        if self.kind == Kind::Closed {
            let count = self.closed.len();

            let programs = t(
                if count == 1 { "program was closed" } else { "programs were closed" },
                plural(count as u64, "программа", "программы", "программ"),
            );

            said.push(match russian() {
                true => format!("Закрыто: {count} {programs}, свободно стало {}.", size(self.after)),
                false => format!("{count} {programs}, {} are free now.", size(self.after)),
            });
        }

        if let Some(share) = self.largest() {
            said.push(format!("{} {}: {}.", t("The most was taken by", "Больше всего занимала программа"), share.name, size(share.bytes)));
        }

        said.join(" ")
    }

    pub fn why(&self) -> String {
        let Some(share) = self.grown() else {
            let first = self.largest().map_or(0, |share| share.bytes);

            return String::from(match () {
                () if self.shared > first && self.shared > self.total / 5 => t(
                    "Most of it is shared memory: files in /tmp and /dev/shm, or pictures programs share",
                    "Больше всего ушло на общую память: файлы в /tmp и /dev/shm или картинки, общие для программ",
                ),
                () if self.rest > first && self.rest > self.total / 4 => t(
                    "Most of it belongs to no program: the kernel or a driver, often that of the graphics card",
                    "Больше всего заняла не программа, а ядро или драйвер, часто это драйвер видеокарты",
                ),
                () => t("No program grew quickly, they took it together", "Резко никто не вырос, память заняли все вместе"),
            });
        };

        format!("{} {}: +{}", t("The one that grew most is", "Сильнее всех выросла"), share.name, size(share.grown))
    }

    pub fn said(event: &Event) -> String {
        match &event.what {
            Happened::Started(name) => format!("{} {name}", t("Started:", "Запущена:")),
            Happened::Grew { name, by, to, seconds } => {
                let long = if *seconds >= 90 { format!("{} {}", (seconds + 30) / 60, t("min", "мин")) } else { format!("{seconds} {}", t("s", "с")) };

                match russian() {
                    true => format!("{name}: +{} за {long}, стало {}", size(*by), size(*to)),
                    false => format!("{name}: +{} in {long}, now {}", size(*by), size(*to)),
                }
            }
            Happened::Full { used, swap } => format!(
                "{} {}, {} {}",
                t("The memory is full:", "Память заполнена:"),
                size(*used),
                t("swap", "подкачка"),
                size(*swap)
            ),
            Happened::Closed { count, freed } => format!(
                "{} {count}, {} {}",
                t("Programs closed:", "Закрыто программ:"),
                t("freed", "освобождено"),
                size(*freed)
            ),
            Happened::Stopped => String::from(t("The last record before the computer went off", "Последняя запись перед выключением")),
        }
    }

    pub fn text(&self) -> String {
        let mut lines = vec![format!("{}, {}", self.title(), day(self.at)), self.about(), self.why(), String::new()];

        let free = t("free", "свободно");
        let swap = t("swap", "подкачка");

        lines.push(format!("{free} {} / {}, {swap} {} / {}", size(self.available), size(self.total), size(self.swap.0), size(self.swap.1)));
        lines.push(String::new());

        for share in &self.programs {
            let grown = if share.grown > 0 { format!("+{}", size(share.grown)) } else { String::new() };

            lines.push(format!("{:>10}  {grown:<10}  {}  {}", size(share.bytes), share.name, share.command));
        }

        for (bytes, name) in self.others() {
            lines.push(format!("{:>10}  {name}", size(bytes)));
        }

        lines.push(String::new());
        lines.extend(self.events.iter().map(|event| format!("{}  {}", clock(event.at), Self::said(event))));

        if !self.closed.is_empty() {
            lines.push(String::new());
            lines.push(format!("{} {}", t("Closed:", "Закрыты:"), self.closed.join(", ")));
        }

        if !self.journal.is_empty() {
            lines.push(String::new());
            lines.extend(self.journal.iter().cloned());
        }

        lines.join("\n")
    }

    pub fn others(&self) -> Vec<(u64, &'static str)> {
        [
            (self.shared, t("Shared memory, /tmp and /dev/shm", "Общая память, /tmp и /dev/shm")),
            (self.compressed, t("Compressed swap", "Сжатая подкачка (zram)")),
            (self.rest, t("Kernel and drivers", "Ядро и драйверы")),
        ]
        .into_iter()
        .filter(|(bytes, _)| *bytes >= 100 * MEGABYTE)
        .collect()
    }

    fn keep(&self, name: &str) {
        let file = paths::state(name);

        let written = serde_json::to_string(self).map_err(std::io::Error::other).and_then(|text| write_privately(&file, &text));

        if let Err(error) = written {
            eprintln!("amend4: could not write {}: {error}", file.display());
        }
    }

    fn kept(name: &str) -> Option<Self> {
        serde_json::from_str(&fs::read_to_string(paths::state(name)).ok()?).ok()
    }
}

pub struct Memory {
    pub report: Option<Report>,
    shown: Animation,
}

shared!(Memory);

impl Service for Memory {
    fn new() -> Self {
        Self { report: Report::kept(REPORT), shown: motion::animation(300) }
    }

    fn listen() {}
}

impl Memory {
    pub fn progress(&self) -> f32 {
        self.shown.value()
    }

    pub fn close() {
        let mut memory = Self::write();

        memory.shown.to(0.0);

        let Some(report) = &mut memory.report else {
            return;
        };

        report.seen = true;

        let report = report.clone();

        drop(memory);

        report.keep(REPORT);
    }

    fn show(report: Report) {
        let mut memory = Self::write();

        memory.report = Some(report);
        memory.shown.to(1.0);
    }
}

#[derive(Clone, PartialEq, Debug)]
struct Running {
    pid: i32,
    program: String,
    command: String,
    owner: u32,
    resident: u64,
    swapped: u64,
}

impl Running {
    fn bytes(&self) -> u64 {
        self.resident + self.swapped
    }
}

fn running() -> Vec<Running> {
    let mut list = Vec::new();

    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<i32>().ok()) else {
            continue;
        };

        let Some((name, owner, resident, swapped)) = fs::read_to_string(entry.path().join("status")).ok().and_then(|text| status(&text)) else {
            continue;
        };

        let command = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let command = String::from_utf8_lossy(&command).replace('\0', " ").trim().to_string();

        let program = fs::read_link(entry.path().join("exe")).ok().map(|path| path.to_string_lossy().into_owned());
        let program = program_of(&program.unwrap_or_else(|| command.clone()), &name);

        list.push(Running { pid, program, command: command.chars().take(LONGEST).collect(), owner, resident, swapped });
    }

    list
}

fn status(text: &str) -> Option<(String, u32, u64, u64)> {
    let value = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':')).map(str::trim);

    let bytes = |name: &str| value(name)?.split_whitespace().next()?.parse::<u64>().ok().map(|number| number * 1024);

    Some((String::from(value("Name")?), value("Uid")?.split_whitespace().next()?.parse().ok()?, bytes("RssAnon")?, bytes("VmSwap").unwrap_or(0)))
}

fn sums(list: &[Running]) -> HashMap<String, u64> {
    let mut sums: HashMap<String, u64> = HashMap::new();

    for process in list {
        *sums.entry(process.program.clone()).or_default() += process.bytes();
    }

    sums.retain(|_, bytes| *bytes >= SEEN);

    sums
}

struct Moment {
    at: i64,
    free: f32,
    sums: HashMap<String, u64>,
}

#[derive(Default)]
struct Recorder {
    moments: VecDeque<Moment>,
}

impl Recorder {
    fn add(&mut self, at: i64, level: &Level, sums: HashMap<String, u64>) {
        self.moments.push_back(Moment { at, free: level.share(), sums });

        while self.moments.front().is_some_and(|moment| at - moment.at > KEPT) {
            self.moments.pop_front();
        }
    }

    fn is_due(&self, at: i64, each: i64) -> bool {
        self.moments.back().is_none_or(|moment| at - moment.at >= each)
    }

    fn line(&self, name: &str) -> Vec<(i64, u64)> {
        self.moments.iter().map(|moment| (moment.at, moment.sums.get(name).copied().unwrap_or(0))).collect()
    }

    fn report(&self, kind: Kind, at: i64, level: &Level, list: &[Running]) -> Report {
        let now = sums(list);

        let mut programs: Vec<Share> = now
            .iter()
            .map(|(name, &bytes)| {
                let line = self.line(name);

                let least = line.iter().map(|(_, bytes)| *bytes).min().unwrap_or(bytes);

                let command = list.iter().filter(|process| process.program == *name).max_by_key(|process| process.bytes());

                Share {
                    name: name.clone(),
                    bytes,
                    grown: Some(bytes.saturating_sub(least)).filter(|grown| *grown >= SEEN).unwrap_or(0),
                    command: command.map_or_else(String::new, |process| process.command.clone()),
                }
            })
            .collect();

        programs.sort_by(|one, other| other.bytes.cmp(&one.bytes).then_with(|| one.name.cmp(&other.name)));
        programs.truncate(SHOWN);

        let compressed = compressed();
        let resident: u64 = list.iter().map(|process| process.resident).sum();

        let mut events: Vec<Event> = programs.iter().flat_map(|share| grew(&share.name, &self.line(&share.name))).collect();

        let swap = (level.swap_total.saturating_sub(level.swap_free), level.swap_total);

        events.push(Event { at, what: Happened::Full { used: level.used(), swap: swap.0 } });
        events.sort_by_key(|event| event.at);

        Report {
            kind,
            at,
            boot: boot(),
            total: level.total,
            available: level.available,
            swap,
            after: level.available,
            programs,
            shared: level.shared,
            compressed,
            rest: level.used().saturating_sub(resident + level.shared + compressed),
            history: self.moments.iter().map(|moment| (moment.at, 1.0 - moment.free)).chain([(at, 1.0 - level.share())]).collect(),
            events,
            closed: Vec::new(),
            journal: Vec::new(),
            seen: false,
        }
    }
}

fn grew(name: &str, line: &[(i64, u64)]) -> Vec<Event> {
    const STEP: u64 = 80 * MEGABYTE;
    const MUCH: u64 = 400 * MEGABYTE;

    let mut events = Vec::new();

    if let Some(place) = line.iter().position(|(_, bytes)| *bytes > 0).filter(|place| *place > 0) {
        events.push(Event { at: line[place].0, what: Happened::Started(String::from(name)) });
    }

    let mut from: Option<(i64, u64)> = None;

    let mut end = |from: Option<(i64, u64)>, to: (i64, u64)| {
        if let Some((since, before)) = from.filter(|(_, before)| to.1.saturating_sub(*before) >= MUCH) {
            events.push(Event { at: to.0, what: Happened::Grew { name: String::from(name), by: to.1 - before, to: to.1, seconds: to.0 - since } });
        }
    };

    for pair in line.windows(2) {
        let (before, after) = (pair[0], pair[1]);

        if after.1 >= before.1 + STEP {
            from.get_or_insert(before);
        } else {
            end(from.take(), before);
        }
    }

    if let Some(last) = line.last() {
        end(from, *last);
    }

    events
}

fn compressed() -> u64 {
    fs::read_dir("/sys/block")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("zram"))
        .filter_map(|entry| fs::read_to_string(entry.path().join("mm_stat")).ok()?.split_whitespace().nth(2)?.parse::<u64>().ok())
        .sum()
}

fn boot() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().replace('-', "")
}

fn now() -> i64 {
    Local::now().timestamp()
}

fn journal(words: &[&str]) -> Vec<String> {
    let output = Command::new("timeout")
        .args(["5", "journalctl", "-q", "--no-pager", "-o", "short", "-p", "warning", "-n", "400"])
        .args(words)
        .stdin(Stdio::null())
        .output();

    output.map_or_else(|_| Vec::new(), |output| folded(&String::from_utf8_lossy(&output.stdout)))
}

fn folded(text: &str) -> Vec<String> {
    let essence = |line: &str| {
        let words = line.split_whitespace().skip(4).collect::<Vec<_>>().join(" ");

        let mut plain = String::new();

        for word in words.split(' ') {
            let is_number = word.chars().any(|sign| sign.is_ascii_digit());

            plain.push_str(if is_number { "0" } else { word });
            plain.push(' ');
        }

        plain
    };

    let mut lines: Vec<(String, String, usize)> = Vec::new();

    for line in text.lines().filter(|line| !line.trim().is_empty() && !line.starts_with("-- ")) {
        let plain = essence(line);

        match lines.iter_mut().rev().take(6).find(|(_, known, _)| *known == plain) {
            Some((_, _, count)) => *count += 1,
            None => lines.push((line.chars().take(LONGEST).collect(), plain, 1)),
        }
    }

    let extra = lines.len().saturating_sub(LINES);

    lines.into_iter().skip(extra).map(|(line, _, count)| if count > 1 { format!("{line}  ×{count}") } else { line }).collect()
}

fn group(pid: i32) -> String {
    fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default().lines().last().unwrap_or("").to_string()
}

fn scope(group: &str) -> Option<&str> {
    group.split('/').find(|part| part.starts_with("session-") && part.ends_with(".scope"))
}

fn is_ours(group: &str, own: &str) -> bool {
    match (scope(group), scope(own)) {
        (Some(one), Some(other)) => one == other,
        (Some(_), None) => !own.contains("/user@"),
        (None, _) => !group.contains("/system.slice/"),
    }
}

fn is_kept_running(group: &str) -> bool {
    let last = group.rsplit('/').next().unwrap_or("");

    group.contains("/user@") && last.ends_with(".service") && !last.starts_with("app-")
}

fn is_spared(process: &Running, group: &str, total: u64) -> bool {
    let name = process.program.as_str();

    SPARED.contains(&name)
        || name.starts_with("xdg-desktop-portal")
        || name.starts_with("xdg-document-portal")
        || name.starts_with("xdg-permission-store")
        || name.starts_with("at-spi")
        || (is_kept_running(group) && process.bytes() < total / 10)
}

fn parents(pid: i32) -> HashSet<i32> {
    let mut found = HashSet::new();
    let mut pid = pid;

    while pid > 1 && found.insert(pid) {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();

        pid = status.lines().find_map(|line| line.strip_prefix("PPid:")?.trim().parse().ok()).unwrap_or(0);
    }

    found
}

fn closable(list: &[Running], total: u64) -> Vec<Running> {
    let own = std::process::id() as i32;
    let owner = unsafe { libc::getuid() };
    let place = group(own);

    let mut spared = parents(own);

    spared.extend(compositor_process().into_iter().flat_map(parents));

    list.iter()
        .filter(|process| process.owner == owner && process.pid > 1 && !spared.contains(&process.pid))
        .filter(|process| {
            let group = group(process.pid);

            is_ours(&group, &place) && !is_spared(process, &group, total)
        })
        .cloned()
        .collect()
}

fn signal(process: &Running, signal: libc::c_int) {
    unsafe { libc::kill(process.pid, signal) };
}

fn is_there(process: &Running) -> bool {
    let status = fs::read_to_string(format!("/proc/{}/status", process.pid)).unwrap_or_default();

    !status.is_empty() && !status.lines().any(|line| line.starts_with("State:") && line.contains('Z'))
}

fn close(list: &[Running]) {
    const STEP: Duration = Duration::from_millis(100);

    let since = Instant::now();

    for process in list {
        signal(process, libc::SIGTERM);
    }

    let mut left: Vec<&Running> = list.iter().collect();

    left.sort_by_key(|process| process.bytes());

    while since.elapsed() < GOES && !left.is_empty() {
        thread::sleep(STEP);

        left.retain(|process| is_there(process));

        if since.elapsed() > SETTLES
            && Level::now().is_full()
            && let Some(largest) = left.pop()
        {
            signal(largest, libc::SIGKILL);
        }
    }

    for process in left {
        signal(process, libc::SIGKILL);
    }

    thread::sleep(SETTLES);
}

fn names(list: &[Running]) -> Vec<String> {
    let mut sums: HashMap<&str, u64> = HashMap::new();

    for process in list {
        *sums.entry(&process.program).or_default() += process.bytes();
    }

    let mut names: Vec<(&str, u64)> = sums.into_iter().collect();

    names.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.0.cmp(other.0)));

    names.into_iter().map(|(name, _)| String::from(name)).collect()
}

fn act(recorder: &Recorder, level: &Level, list: &[Running]) {
    let chosen = Settings::read().config.memory.full;

    let at = now();

    let mut report = recorder.report(if chosen == WhenFull::Tell { Kind::Told } else { Kind::Closed }, at, level, list);

    report.keep(REPORT);

    let mut victims = closable(list, level.total);

    if chosen == WhenFull::Largest {
        let largest = names(&victims).into_iter().next().unwrap_or_default();

        victims.retain(|process| process.program == largest);
    }

    let own = std::process::id() as i32;

    let shell = list.iter().filter(|process| process.pid == own && chosen == WhenFull::Everything);

    let is_worth_it = victims.iter().chain(shell).map(Running::bytes).sum::<u64>() >= level.total / 32;

    if chosen == WhenFull::Tell || !is_worth_it {
        report.kind = Kind::Told;
        report.journal = journal(&["--since", "-15min"]);
        report.keep(REPORT);

        Memory::show(report);

        return;
    }

    close(&victims);

    let after = Level::now();

    report.after = after.available;
    report.closed = names(&victims);

    report.events.push(Event {
        at: now(),
        what: Happened::Closed { count: report.closed.len(), freed: after.available.saturating_sub(level.available) },
    });

    report.journal = journal(&["--since", "-15min"]);
    report.keep(REPORT);

    if chosen == WhenFull::Everything {
        restart::again();

        thread::sleep(Duration::from_secs(5));
    }

    Memory::show(report);
}

fn recall() {
    let file = paths::state(LAST);

    let Some(mut last) = Report::kept(LAST) else {
        return;
    };

    let _ = fs::remove_file(&file);

    let is_low = last.available < (last.total / 12).min(3 * GIGABYTE / 2);

    if last.boot == boot() || !is_low {
        return;
    }

    last.kind = Kind::Froze;
    last.events.push(Event { at: last.at, what: Happened::Stopped });
    last.journal = journal(&["-b", &last.boot]);
    last.keep(REPORT);

    Memory::write().report = Some(last);
}

pub fn serve() {
    drop(Memory::read());

    thread::spawn(|| {
        recall();

        thread::sleep(APPEARS);

        let mut memory = Memory::write();

        if memory.report.as_ref().is_some_and(|report| !report.seen) {
            memory.shown.to(1.0);
        }
    });

    thread::Builder::new().name(String::from("memory")).spawn(watch).map_or_else(|error| eprintln!("amend4: nobody watches the memory: {error}"), drop);
}

fn watch() {
    let mut recorder = Recorder::default();
    let mut written: Option<Instant> = None;
    let mut full = 0;

    let mut acted = Report::kept(REPORT).filter(|report| report.kind != Kind::Froze).map_or(0, |report| report.at + AGAIN);

    loop {
        let level = Level::now();
        let at = now();

        let is_tight = level.share() < 0.2;

        full = if level.is_full() { full + 1 } else { 0 };

        if full >= 2 && at >= acted {
            let list = running();

            recorder.add(at, &level, sums(&list));

            act(&recorder, &level, &list);

            let _ = fs::remove_file(last());

            let is_told = Memory::read().report.as_ref().is_some_and(|report| report.kind == Kind::Told);

            acted = now() + if is_told { TOLD } else { AGAIN };
            full = 0;
            written = None;

            continue;
        }

        if recorder.is_due(at, if is_tight { 2 } else { EACH }) {
            let list = running();

            recorder.add(at, &level, sums(&list));

            if level.share() < 0.12 && written.is_none_or(|written| written.elapsed() >= WRITTEN) {
                recorder.report(Kind::Froze, at, &level, &list).keep(LAST);

                written = Some(Instant::now());
            }
        }

        if written.is_some() && !is_tight {
            let _ = fs::remove_file(last());

            written = None;
        }

        thread::sleep(if is_tight { TIGHT } else { CALM });
    }
}

fn last() -> PathBuf {
    paths::state(LAST)
}

pub fn tell_nothing() {
    Note::new(t("There is no report yet", "Отчёта ещё нет"), t("The memory has never been full", "Память ещё ни разу не заканчивалась"))
        .symbol(icons::MEMORY_ALT)
        .send();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(available: u64, swap_free: u64, pressure: f32) -> Level {
        Level { total: 16 * GIGABYTE, available: available * MEGABYTE, swap_total: 4 * GIGABYTE, swap_free: swap_free * MEGABYTE, shared: 0, pressure }
    }

    #[test]
    fn the_memory_is_full_only_when_nothing_is_left() {
        assert!(!level(8000, 4096, 0.0).is_full());
        assert!(!level(800, 4096, 0.0).is_full());
        assert!(!level(1500, 0, 80.0).is_full());
        assert!(level(800, 100, 0.0).is_full());
        assert!(level(800, 4096, 40.0).is_full());
        assert!(level(300, 4096, 12.0).is_full());
        assert!(!Level::default().is_full());

        let large = Level { total: 128 * GIGABYTE, available: 5 * GIGABYTE, ..Level::default() };

        assert!(!large.is_full());
        assert!(Level { available: GIGABYTE / 2, ..large }.is_full());
    }

    #[test]
    fn what_the_kernel_says_is_read() {
        let level = Level::parse("MemTotal: 100 kB\nMemAvailable: 60 kB\nShmem: 5 kB\nSwapTotal: 10 kB\nSwapFree: 4 kB\n");

        assert_eq!((level.used(), level.shared, level.swap_free), (40 * 1024, 5 * 1024, 4 * 1024));
        assert!((pressure("some avg10=9.00 avg60=1.00\nfull avg10=3.50 avg60=1.00 avg300=0 total=1") - 3.5).abs() < 0.01);
        assert!(pressure("").abs() < 0.01);

        let known = "Name:\tWeb Content\nUid:\t1000\t1000\t1000\t1000\nRssAnon:\t 20 kB\nVmSwap:\t 3 kB\n";

        assert_eq!(status(known), Some((String::from("Web Content"), 1000, 20 * 1024, 3 * 1024)));
        assert_eq!(status("Name:\tkthreadd\nUid:\t0\t0\t0\t0\n"), None);
    }

    #[test]
    fn it_is_told_who_grew() {
        let line: Vec<(i64, u64)> =
            [0, 0, 300, 310, 900, 2000, 4100, 4110].iter().enumerate().map(|(place, &size)| (place as i64 * 10, size * MEGABYTE)).collect();

        let events = grew("blender", &line);

        assert_eq!(events[0], Event { at: 20, what: Happened::Started(String::from("blender")) });

        let grown = Happened::Grew { name: String::from("blender"), by: 3790 * MEGABYTE, to: 4100 * MEGABYTE, seconds: 30 };

        assert_eq!(events[1], Event { at: 60, what: grown });
        assert_eq!(events.len(), 2);
        assert!(grew("steady", &[(0, GIGABYTE), (10, GIGABYTE), (20, GIGABYTE + MEGABYTE)]).is_empty());
    }

    fn process(pid: i32, program: &str, megabytes: u64) -> Running {
        Running { pid, program: String::from(program), command: format!("/usr/bin/{program}"), owner: 1000, resident: megabytes * MEGABYTE, swapped: 0 }
    }

    #[test]
    fn the_report_begins_with_the_largest() {
        let mut recorder = Recorder::default();

        let level = level(300, 0, 50.0);

        recorder.add(0, &level, sums(&[process(2, "firefox", 900), process(3, "blender", 200)]));
        recorder.add(20 * 60, &level, sums(&[process(2, "firefox", 950), process(3, "blender", 200)]));

        assert_eq!(recorder.moments.len(), 1);

        let list = [process(2, "firefox", 1000), process(3, "blender", 4000), process(4, "blender", 2000), process(5, "sh", 1)];

        recorder.add(20 * 60 + 10, &level, sums(&list));

        let report = recorder.report(Kind::Closed, 20 * 60 + 10, &level, &list);

        assert_eq!(report.programs.iter().map(|share| share.name.as_str()).collect::<Vec<_>>(), ["blender", "firefox"]);
        assert_eq!(report.programs[0].bytes, 6000 * MEGABYTE);
        assert_eq!(report.grown().unwrap().grown, 5800 * MEGABYTE);
        assert!(report.text().contains("/usr/bin/blender"));

        let back: Report = serde_json::from_str(&serde_json::to_string(&report).unwrap()).unwrap();

        assert_eq!(back.programs, report.programs);
        assert_eq!(back.events, report.events);
    }

    #[test]
    fn what_the_session_needs_goes_on() {
        let total = 16 * GIGABYTE;

        let session = "0::/user.slice/user-1000.slice/session-3.scope";
        let app = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox.scope";
        let service = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/dconf.service";

        for name in ["Hyprland", "pipewire", "xdg-desktop-portal-hyprland", "systemd"] {
            assert!(is_spared(&process(9, name, 20), session, total), "{name}");
        }

        assert!(!is_spared(&process(9, "firefox", 20), app, total));
        assert!(is_spared(&process(9, "dconf-service", 20), service, total));
        assert!(!is_spared(&process(9, "tracker", 3000), service, total));

        assert!(is_ours(session, session) && is_ours(app, session));
        assert!(!is_ours("0::/user.slice/user-1000.slice/session-7.scope", session));
        assert!(!is_ours(session, app));
        assert!(is_ours("0::/", "0::/"));
        assert!(!is_ours("0::/system.slice/syncthing@me.service", session));
    }

    #[test]
    fn repeated_lines_are_counted() {
        let text = "Dec 30 21:27:58 host kernel: NVRM: failed for range 0xDF7B\nDec 30 21:27:58 host kernel: NVRM: failed for range 0xDF6F\nDec 30 21:27:59 host app[12]: other\n";

        assert_eq!(folded(text), ["Dec 30 21:27:58 host kernel: NVRM: failed for range 0xDF7B  ×2", "Dec 30 21:27:59 host app[12]: other"]);
    }

    #[test]
    fn only_what_was_asked_is_closed() {
        let mut stubborn = Command::new("bash").args(["-c", "trap '' TERM; while :; do read -rt 1 <> <(:); done"]).spawn().unwrap();
        let mut polite = Command::new("sleep").arg("60").spawn().unwrap();
        let mut other = Command::new("sleep").arg("60").spawn().unwrap();

        thread::sleep(Duration::from_millis(200));

        close(&[process(stubborn.id() as i32, "bash", 1), process(polite.id() as i32, "sleep", 1)]);

        assert!(stubborn.try_wait().unwrap().is_some());
        assert!(polite.try_wait().unwrap().is_some());
        assert!(other.try_wait().unwrap().is_none());

        other.kill().unwrap();
        other.wait().unwrap();
    }
}
