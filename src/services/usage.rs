use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::CStr;
use std::fs;
use std::mem;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use amane::{Apps, Lock, Service};
use chrono::{Days, Local, NaiveDate, Timelike};
use serde::{Deserialize, Serialize};

use super::held::shared;
use super::processes::{parse_stat, program_of};
use super::windows::Windows;
use super::{idle, menu_icon, same_app, stats};
use crate::i18n::{russian, t};
use crate::config::{Settings, write_privately};
use crate::paths;

const FILE: &str = "usage.json";
const STEP: Duration = Duration::from_secs(5);
const SAVED: Duration = Duration::from_secs(60);
const AWAY: Duration = Duration::from_secs(180);
const KEPT: u64 = 60;

const PROXIES: [&str; 12] =
    ["throne", "thronecore", "nekoray", "nekobox_core", "sing-box", "xray", "v2ray", "mihomo", "clash", "hysteria", "tor", "privoxy"];

const SHELLS: [&str; 9] = ["sh", "bash", "dash", "fish", "zsh", "env", "sudo", "su", "systemd"];

const PORTS: [u16; 7] = [2080, 10808, 10809, 7890, 7891, 9050, 1080];

pub const REST: &str = "";

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spent {
    pub seconds: f32,
    pub received: u64,
    pub sent: u64,
    pub energy: f32,
}

impl Spent {
    pub fn add(&mut self, other: &Self) {
        self.seconds += other.seconds;
        self.received += other.received;
        self.sent += other.sent;
        self.energy += other.energy;
    }

    pub fn traffic(&self) -> u64 {
        self.received + self.sent
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub programs: BTreeMap<String, Spent>,
    pub hours: BTreeMap<u32, Spent>,
}

impl Day {
    fn add(&mut self, program: &str, hour: u32, spent: &Spent) {
        self.programs.entry(String::from(program)).or_default().add(spent);
        self.hours.entry(hour).or_default().add(spent);
    }

    pub fn whole(&self) -> Spent {
        self.hours.values().fold(Spent::default(), |mut sum, spent| {
            sum.add(spent);

            sum
        })
    }
}

#[derive(Default)]
pub struct Usage {
    pub days: BTreeMap<NaiveDate, Day>,
    pub battery: bool,
    pub capacity: f32,
    pub round: u64,
}

shared!(Usage);

impl Service for Usage {
    fn new() -> Self {
        let known = fs::read_to_string(paths::state(FILE)).ok().and_then(|text| serde_json::from_str(&text).ok());

        Self { days: known.unwrap_or_default(), battery: !batteries(Path::new(SUPPLIES)).is_empty(), capacity: capacity(Path::new(SUPPLIES)), round: 0 }
    }

    fn listen() {}
}

impl Usage {
    pub fn last(&self, days: u64) -> Vec<(NaiveDate, Day)> {
        self.until(Local::now().date_naive(), days)
    }

    pub fn until(&self, last: NaiveDate, days: u64) -> Vec<(NaiveDate, Day)> {
        (0..days).rev().filter_map(|back| last.checked_sub_days(Days::new(back))).map(|date| (date, self.days.get(&date).cloned().unwrap_or_default())).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Measure {
    Time,
    Traffic,
    Energy,
}

impl Measure {
    pub fn of(self, spent: &Spent) -> f32 {
        match self {
            Self::Time => spent.seconds,
            Self::Traffic => spent.traffic() as f32,
            Self::Energy => spent.energy,
        }
    }

    pub fn is_seen(self, spent: &Spent) -> bool {
        match self {
            Self::Time => spent.seconds >= 30.0,
            Self::Traffic => spent.traffic() >= 64 * 1024,
            Self::Energy => spent.energy >= 0.01,
        }
    }

    pub fn text(self, value: f32, capacity: f32) -> String {
        match self {
            Self::Time => time_text(value),
            Self::Traffic => traffic_text(value as u64),
            Self::Energy => energy_text(value, capacity),
        }
    }

    pub fn top(self, most: f32, capacity: f32) -> f32 {
        const MINUTES: [f32; 9] = [20.0, 60.0, 120.0, 240.0, 360.0, 480.0, 720.0, 960.0, 1440.0];
        const STEPS: [f32; 9] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];

        match self {
            Self::Time => MINUTES.iter().map(|minutes| minutes * 60.0).find(|top| *top >= most).unwrap_or(most),
            Self::Traffic => (2..5).flat_map(|power| STEPS.map(|step| step * 1024_f32.powi(power))).find(|top| *top >= most).unwrap_or(most),
            Self::Energy => {
                let part = if capacity > 0.0 { capacity / 100.0 } else { 1.0 };

                STEPS[1..].iter().map(|step| step * part).find(|top| *top >= most).unwrap_or(most)
            }
        }
    }
}

pub fn time_text(seconds: f32) -> String {
    let minutes = (seconds / 60.0) as u64;

    let (hour, minute) = (t("h", "ч"), t("min", "мин"));

    match (minutes / 60, minutes % 60) {
        (0, 0) if seconds < 1.0 => String::from("–"),
        (0, 0) => format!("< 1 {minute}"),
        (0, minutes) => format!("{minutes} {minute}"),
        (hours, 0) => format!("{hours} {hour}"),
        (hours, minutes) => format!("{hours} {hour} {minutes} {minute}"),
    }
}

pub fn traffic_text(bytes: u64) -> String {
    if bytes == 0 { String::from("–") } else { stats::size_text(bytes as f64) }
}

pub fn energy_text(energy: f32, capacity: f32) -> String {
    let text = match () {
        () if energy <= 0.0 => return String::from("–"),
        () if capacity > 0.0 && energy / capacity < 0.01 => return String::from("< 1%"),
        () if capacity > 0.0 => return format!("{:.0}%", energy / capacity * 100.0),
        () => format!("{energy:.1} {}", t("Wh", "Вт·ч")),
    };

    if russian() { text.replace('.', ",") } else { text }
}

pub fn programs(days: &[(NaiveDate, Day)]) -> Vec<(String, Spent)> {
    let mut found: Vec<(String, Spent)> = Vec::new();

    for (name, spent) in days.iter().flat_map(|(_, day)| &day.programs) {
        match found.iter_mut().find(|(known, _)| same_app(known, name)) {
            Some((known, sum)) => {
                sum.add(spent);

                if name.len() > known.len() {
                    known.clone_from(name);
                }
            }
            None => found.push((name.clone(), *spent)),
        }
    }

    found
}

pub fn forget() {
    let mut usage = Usage::write();

    usage.days.clear();
    usage.round += 1;

    drop(usage);

    let _ = fs::remove_file(paths::state(FILE));
}

pub fn serve() {
    static AWAY_NOW: AtomicBool = AtomicBool::new(false);

    thread::spawn(|| {
        drop(Usage::read());

        idle::follow(AWAY, &AWAY_NOW);

        let mut sockets = Sockets::default();
        let mut ticks = HashMap::new();
        let mut saved = Instant::now();
        let mut at = Instant::now();

        loop {
            thread::sleep(STEP);

            let passed = at.elapsed().min(STEP * 2).as_secs_f32();

            at = Instant::now();

            if !Settings::read().config.count_usage {
                (sockets, ticks) = (Sockets::default(), HashMap::new());

                continue;
            }

            let mut found: HashMap<String, Spent> = HashMap::new();

            if !AWAY_NOW.load(Ordering::Relaxed) && !Lock::active() {
                let front = Windows::read().focused().map(|window| window.app.clone()).filter(|app| !app.is_empty());

                if let Some(app) = front {
                    found.entry(app).or_default().seconds += passed;
                }
            }

            for (program, (received, sent)) in sockets.moved() {
                let spent = found.entry(program).or_default();

                spent.received += received;
                spent.sent += sent;
            }

            let power = drawn(Path::new(SUPPLIES));

            if power > 0.0 {
                for (program, share) in busy(&mut ticks) {
                    found.entry(program).or_default().energy += share * power * passed / 3600.0;
                }
            } else {
                ticks.clear();
            }

            note(&found);

            if saved.elapsed() >= SAVED {
                saved = Instant::now();

                save();
            }
        }
    });
}

fn note(found: &HashMap<String, Spent>) {
    if found.values().all(|spent| *spent == Spent::default()) {
        return;
    }

    let now = Local::now();
    let today = now.date_naive();

    let mut usage = Usage::write();

    let day = usage.days.entry(today).or_default();

    for (program, spent) in found {
        day.add(program, now.hour(), spent);
    }

    if let Some(oldest) = today.checked_sub_days(Days::new(KEPT)) {
        usage.days.retain(|date, _| *date > oldest);
    }

    usage.round += 1;
}

pub fn save() {
    let text = {
        let usage = Usage::read();

        if usage.round == 0 {
            return;
        }

        serde_json::to_string(&usage.days).unwrap_or_default()
    };

    let file = paths::state(FILE);

    if let Err(error) = write_privately(&file, &text) {
        eprintln!("amend4: could not write {}: {error}", file.display());
    }
}

const SUPPLIES: &str = "/sys/class/power_supply";

fn batteries(folder: &Path) -> Vec<std::path::PathBuf> {
    let said = |path: &Path, name: &str| fs::read_to_string(path.join(name)).map(|text| String::from(text.trim())).unwrap_or_default();

    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| said(path, "type") == "Battery" && said(path, "scope") != "Device" && said(path, "present") != "0")
        .collect()
}

fn drawn(folder: &Path) -> f32 {
    let number = |path: &Path, name: &str| fs::read_to_string(path.join(name)).ok()?.trim().parse::<f32>().ok().map(f32::abs);

    batteries(folder)
        .iter()
        .filter(|path| fs::read_to_string(path.join("status")).is_ok_and(|status| status.trim() == "Discharging"))
        .filter_map(|path| {
            let measured = number(path, "power_now").map(|power| power / 1e6);

            measured.or_else(|| Some(number(path, "current_now")? / 1e6 * number(path, "voltage_now")? / 1e6))
        })
        .sum()
}

fn capacity(folder: &Path) -> f32 {
    let number = |path: &Path, name: &str| fs::read_to_string(path.join(name)).ok()?.trim().parse::<f32>().ok();

    batteries(folder)
        .iter()
        .filter_map(|path| {
            let known = number(path, "energy_full").map(|energy| energy / 1e6);

            known.or_else(|| Some(number(path, "charge_full")? / 1e6 * number(path, "voltage_min_design").or_else(|| number(path, "voltage_now"))? / 1e6))
        })
        .sum()
}

struct Known {
    parent: u32,
    program: String,
    ticks: u64,
}

fn processes() -> HashMap<u32, Known> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse::<u32>().ok()?;
            let stat = fs::read_to_string(entry.path().join("stat")).ok()?;

            let (name, ticks) = parse_stat(&stat)?;
            let parent = stat.rsplit(')').next()?.split_whitespace().nth(1)?.parse().ok()?;

            let path = fs::read_link(entry.path().join("exe")).map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();

            Some((pid, Known { parent, program: program_of(&path, &name), ticks }))
        })
        .collect()
}

struct Owners {
    known: HashMap<u32, Known>,
    found: HashMap<u32, String>,
}

impl Owners {
    fn now() -> Self {
        Self { known: processes(), found: HashMap::new() }
    }

    fn of(&mut self, pid: u32) -> String {
        if let Some(program) = self.found.get(&pid) {
            return program.clone();
        }

        let apps = super::held::held::<Apps>();
        let windows = Windows::read();

        let is_app = |program: &str| !SHELLS.contains(&program) && (windows.list.iter().any(|window| same_app(&window.app, program)) || menu_icon(&apps, program).is_some());

        let mut line = Vec::new();
        let mut at = pid;

        while let Some(process) = self.known.get(&at).filter(|process| !matches!(process.program.as_str(), "systemd" | "amend4") && line.len() < 16) {
            line.push(process.program.as_str());

            at = process.parent;
        }

        let program = line.iter().find(|program| is_app(program)).or_else(|| line.first()).map_or_else(
            || self.known.get(&pid).map_or_else(String::new, |process| process.program.clone()),
            |program| String::from(*program),
        );

        let program = windows.list.iter().find(|window| same_app(&window.app, &program)).map_or(program, |window| window.app.clone());

        self.found.insert(pid, program.clone());

        program
    }
}

fn busy(before: &mut HashMap<u32, u64>) -> HashMap<String, f32> {
    let mut owners = Owners::now();

    let now: HashMap<u32, u64> = owners.known.iter().map(|(pid, process)| (*pid, process.ticks)).collect();

    let old = mem::replace(before, now.clone());

    let used: Vec<(u32, u64)> = now.into_iter().filter_map(|(pid, ticks)| Some((pid, ticks.saturating_sub(*old.get(&pid)?)))).filter(|(_, ticks)| *ticks > 0).collect();

    let whole = used.iter().map(|(_, ticks)| ticks).sum::<u64>().max(1) as f32;

    let mut shares: HashMap<String, f32> = HashMap::new();

    for (pid, ticks) in used {
        *shares.entry(owners.of(pid)).or_default() += ticks as f32 / whole;
    }

    shares
}

#[derive(Clone, Debug, PartialEq)]
struct Socket {
    inode: u32,
    from: IpAddr,
    to: IpAddr,
    own: u16,
    port: u16,
    received: u64,
    sent: u64,
}

#[derive(Default)]
struct Sockets {
    counted: HashMap<u32, (u64, u64)>,
    owners: HashMap<u32, String>,
    whole: Option<(u64, u64)>,
    last: HashMap<String, (u64, u64)>,
}

impl Sockets {
    fn moved(&mut self) -> HashMap<String, (u64, u64)> {
        let whole = stats::traffic();
        let before = self.whole.replace(whole);

        let tcp = sockets(libc::IPPROTO_TCP);
        let udp = sockets(libc::IPPROTO_UDP);

        let here: HashSet<u32> = tcp.iter().map(|socket| socket.inode).collect();
        let ended: Vec<String> = self.counted.keys().filter(|inode| !here.contains(inode)).filter_map(|inode| self.owners.get(inode).cloned()).collect();

        self.learn(tcp.iter().chain(&udp).map(|socket| socket.inode));

        let first = before.is_none();

        let mut moved: HashMap<String, (u64, u64)> = HashMap::new();
        let mut passed_on = (0, 0);

        let tunnels = tunnels();

        let is_proxy = |program: &str| PROXIES.contains(&super::short_id(program).to_lowercase().as_str());

        let ends: HashMap<(u16, u16), u32> = tcp.iter().filter(|socket| socket.to.is_loopback()).map(|socket| ((socket.own, socket.port), socket.inode)).collect();

        let mut counted = HashMap::new();

        for socket in &tcp {
            let (received, sent) = self.counted.get(&socket.inode).copied().unwrap_or(if first { (socket.received, socket.sent) } else { (0, 0) });

            counted.insert(socket.inode, (socket.received, socket.sent));

            let fresh = (socket.received.saturating_sub(received), socket.sent.saturating_sub(sent));

            if fresh == (0, 0) {
                continue;
            }

            let program = self.owners.get(&socket.inode).cloned().unwrap_or_default();

            let other = ends.get(&(socket.port, socket.own)).and_then(|inode| self.owners.get(inode));

            let through = socket.to.is_loopback()
                && !is_proxy(&program)
                && other.filter(|other| !other.is_empty()).map_or_else(|| PORTS.contains(&socket.port), |other| is_proxy(other));

            if socket.to.is_loopback() && !through {
                continue;
            }

            if through || tunnels.contains(&socket.from) && !is_proxy(&program) {
                passed_on.0 += fresh.0;
                passed_on.1 += fresh.1;
            }

            let sum = moved.entry(program).or_default();

            sum.0 += fresh.0;
            sum.1 += fresh.1;
        }

        self.counted = counted;

        for (program, sum) in &mut moved {
            if is_proxy(program) {
                *sum = (sum.0.saturating_sub(passed_on.0), sum.1.saturating_sub(passed_on.1));
            }
        }

        let Some(before) = before else {
            return HashMap::new();
        };

        let talking: HashSet<&str> = udp
            .iter()
            .filter(|socket| !socket.from.is_loopback() && !socket.to.is_loopback())
            .filter_map(|socket| self.owners.get(&socket.inode))
            .map(String::as_str)
            .filter(|program| !program.is_empty() && !is_proxy(program))
            .collect();

        let all = (whole.0.saturating_sub(before.0), whole.1.saturating_sub(before.1));

        let last = mem::replace(&mut self.last, moved.clone());

        for program in ended {
            let (received, sent) = last.get(&program).copied().unwrap_or_default();
            let gone = (left_of(&moved, all.0, |sum| sum.0).min(received), left_of(&moved, all.1, |sum| sum.1).min(sent));

            let known = moved.entry(program).or_default();

            known.0 += gone.0;
            known.1 += gone.1;
        }

        rest(&mut moved, all, passed_on, if talking.len() == 1 { talking.into_iter().next().unwrap_or(REST) } else { REST });

        moved
    }

    fn learn(&mut self, inodes: impl Iterator<Item = u32>) {
        let here: HashSet<u32> = inodes.filter(|inode| *inode != 0).collect();

        self.owners.retain(|inode, _| here.contains(inode));

        let unknown: HashSet<u32> = here.into_iter().filter(|inode| !self.owners.contains_key(inode)).collect();

        if unknown.is_empty() {
            return;
        }

        let mut owners = Owners::now();

        let pids: Vec<u32> = owners.known.keys().copied().collect();

        for pid in pids {
            let held: Vec<u32> = fs::read_dir(format!("/proc/{pid}/fd"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| fs::read_link(entry.path()).ok()?.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok())
                .filter(|inode| unknown.contains(inode))
                .collect();

            if !held.is_empty() {
                let program = owners.of(pid);

                self.owners.extend(held.into_iter().map(|inode| (inode, program.clone())));
            }
        }

        for inode in unknown {
            self.owners.entry(inode).or_default();
        }
    }
}

fn left_of(moved: &HashMap<String, (u64, u64)>, whole: u64, side: fn(&(u64, u64)) -> u64) -> u64 {
    whole.saturating_sub(moved.values().map(side).sum())
}

fn rest(moved: &mut HashMap<String, (u64, u64)>, whole: (u64, u64), passed_on: (u64, u64), to: &str) {
    const NOISE: u64 = 16 * 1024;

    let sum = moved.values().fold((0, 0), |sum, moved| (sum.0 + moved.0, sum.1 + moved.1));

    let left = |whole: u64, sum: u64, passed: u64| {
        let counted = sum.max(passed);
        let left = whole.saturating_sub(counted + counted / 20);

        if left > NOISE { left } else { 0 }
    };

    let left = (left(whole.0, sum.0, passed_on.0), left(whole.1, sum.1, passed_on.1));

    if left != (0, 0) {
        let known = moved.entry(String::from(to)).or_default();

        known.0 += left.0;
        known.1 += left.1;
    }
}

fn tunnels() -> HashSet<IpAddr> {
    let mut found = HashSet::new();
    let mut list: *mut libc::ifaddrs = ptr::null_mut();

    if unsafe { libc::getifaddrs(&raw mut list) } != 0 {
        return found;
    }

    let mut at = list;

    while !at.is_null() {
        let entry = unsafe { &*at };
        let name = unsafe { CStr::from_ptr(entry.ifa_name) }.to_string_lossy();

        if (name.contains("tun") || name.starts_with("wg")) && !entry.ifa_addr.is_null() {
            match i32::from(unsafe { (*entry.ifa_addr).sa_family }) {
                libc::AF_INET => {
                    let address = unsafe { &*entry.ifa_addr.cast::<libc::sockaddr_in>() };

                    found.insert(IpAddr::V4(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr))));
                }
                libc::AF_INET6 => {
                    let address = unsafe { &*entry.ifa_addr.cast::<libc::sockaddr_in6>() };

                    found.insert(IpAddr::V6(Ipv6Addr::from(address.sin6_addr.s6_addr)));
                }
                _ => {}
            }
        }

        at = entry.ifa_next;
    }

    unsafe { libc::freeifaddrs(list) };

    found
}

const SOCK_DIAG_BY_FAMILY: u16 = 20;
const INET_DIAG_INFO: u16 = 2;

fn sockets(protocol: i32) -> Vec<Socket> {
    [libc::AF_INET, libc::AF_INET6].into_iter().flat_map(|family| ask(family, protocol).unwrap_or_default()).collect()
}

fn ask(family: i32, protocol: i32) -> Option<Vec<Socket>> {
    const LENGTH: u32 = 16 + 56;
    const EVERY_STATE: u32 = !(1 << 10);

    let socket = unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_SOCK_DIAG) };

    if socket < 0 {
        return None;
    }

    let wait = libc::timeval { tv_sec: 1, tv_usec: 0 };

    unsafe { libc::setsockopt(socket, libc::SOL_SOCKET, libc::SO_RCVTIMEO, (&raw const wait).cast(), mem::size_of_val(&wait) as u32) };

    let mut request = Vec::with_capacity(LENGTH as usize);

    request.extend(LENGTH.to_ne_bytes());
    request.extend(SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    request.extend(((libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16).to_ne_bytes());
    request.extend([0; 8]);
    request.extend([family as u8, protocol as u8, 1 << (INET_DIAG_INFO - 1), 0]);
    request.extend(EVERY_STATE.to_ne_bytes());
    request.resize(LENGTH as usize, 0);

    let sent = unsafe { libc::send(socket, request.as_ptr().cast(), request.len(), 0) };

    let mut found = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut goes_on = sent >= 0;

    while goes_on {
        let length = unsafe { libc::recv(socket, buffer.as_mut_ptr().cast(), buffer.len(), 0) };

        goes_on = usize::try_from(length).is_ok_and(|length| length > 0 && messages(&buffer[..length], &mut found));
    }

    unsafe { libc::close(socket) };

    Some(found)
}

fn messages(mut bytes: &[u8], found: &mut Vec<Socket>) -> bool {
    while bytes.len() >= 16 {
        let length = number(bytes, 0) as usize;
        let kind = u16::from_ne_bytes([bytes[4], bytes[5]]);

        if kind != SOCK_DIAG_BY_FAMILY || length < 16 || length > bytes.len() {
            return false;
        }

        found.extend(parse_socket(&bytes[16..length]));

        bytes = &bytes[length.next_multiple_of(4).min(bytes.len())..];
    }

    true
}

fn number(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).map_or(0, |bytes| u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn parse_socket(bytes: &[u8]) -> Option<Socket> {
    const MESSAGE: usize = 72;
    const ACKED: usize = 120;
    const RECEIVED: usize = 128;

    let family = i32::from(*bytes.first()?);

    let address = |at: usize| {
        let bytes: [u8; 16] = bytes.get(at..at + 16)?.try_into().ok()?;

        Some(if family == libc::AF_INET { IpAddr::from([bytes[0], bytes[1], bytes[2], bytes[3]]) } else { IpAddr::from(bytes).to_canonical() })
    };

    let mut socket = Socket {
        own: u16::from_be_bytes([*bytes.get(4)?, *bytes.get(5)?]),
        port: u16::from_be_bytes([*bytes.get(6)?, *bytes.get(7)?]),
        from: address(8)?,
        to: address(24)?,
        inode: number(bytes.get(..MESSAGE)?, 68),
        received: 0,
        sent: 0,
    };

    let mut rest = &bytes[MESSAGE..];

    while rest.len() >= 4 {
        let length = usize::from(u16::from_ne_bytes([rest[0], rest[1]]));

        if length < 4 || length > rest.len() {
            break;
        }

        if u16::from_ne_bytes([rest[2], rest[3]]) == INET_DIAG_INFO {
            let info = &rest[4..length];

            let long = |at: usize| info.get(at..at + 8).and_then(|bytes| bytes.try_into().ok()).map_or(0, u64::from_ne_bytes);

            (socket.sent, socket.received) = (long(ACKED), long(RECEIVED));
        }

        rest = &rest[length.next_multiple_of(4).min(rest.len())..];
    }

    Some(socket)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    use super::*;

    #[test]
    fn times_are_short() {
        assert_eq!(time_text(0.0), "–");
        assert!(time_text(40.0).starts_with("< 1 "));
        assert!(time_text(3600.0).starts_with("1 ") && !time_text(3600.0).contains("0 "));
        assert_eq!(time_text(3720.0).matches(' ').count(), 3);
    }

    #[test]
    fn energy_is_a_part_of_the_battery() {
        assert_eq!((energy_text(25.0, 50.0), energy_text(0.1, 50.0)), (String::from("50%"), String::from("< 1%")));
        assert!(energy_text(2.5, 0.0).starts_with('2'));
    }

    #[test]
    fn a_graph_ends_at_a_round_number() {
        assert_eq!((Measure::Time.top(0.0, 0.0), Measure::Time.top(5000.0, 0.0)), (1200.0, 7200.0));
        assert_eq!(Measure::Traffic.top(3.0 * 1024_f32.powi(3), 0.0), 5.0 * 1024_f32.powi(3));
        assert_eq!((Measure::Energy.top(30.0, 50.0), Measure::Energy.top(3.0, 0.0)), (50.0, 5.0));
        assert_eq!(Measure::Time.top(90_000.0, 0.0), 90_000.0);
    }

    #[test]
    fn the_kernel_tells_what_a_connection_moved() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let mut one = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut other, _) = listener.accept().unwrap();

        one.write_all(&[7; 5000]).unwrap();
        other.read_exact(&mut [0; 5000]).unwrap();
        other.write_all(&[7; 300]).unwrap();
        one.read_exact(&mut [0; 300]).unwrap();

        thread::sleep(Duration::from_millis(50));

        let found = sockets(libc::IPPROTO_TCP).into_iter().find(|socket| socket.port == port && socket.to.is_loopback() && socket.received == 300).unwrap();

        assert!((5000..5010).contains(&found.sent), "{found:?}");

        let mut sockets = Sockets::default();

        sockets.learn([found.inode].into_iter());

        assert!(!sockets.owners[&found.inode].is_empty());
    }

    #[test]
    fn what_nobody_claims_is_the_rest() {
        let mut moved = HashMap::from([(String::from("web"), (1_000_000, 1000))]);

        rest(&mut moved, (1_040_000, 2000), (0, 0), REST);

        assert_eq!(moved.len(), 1);

        rest(&mut moved, (3_050_000, 2000), (0, 0), REST);

        assert_eq!(moved[REST], (2_000_000, 0));

        rest(&mut moved, (9_000_000, 2000), (0, 0), "web");

        assert!(moved["web"].0 > 5_000_000);
    }

    #[test]
    fn names_of_one_program_come_together() {
        let today = Local::now().date_naive();

        let mut day = Day::default();

        day.add("org.telegram.Telegram", 3, &Spent { seconds: 60.0, ..Spent::default() });
        day.add("Telegram", 4, &Spent { received: 10, sent: 5, ..Spent::default() });
        day.add("web", 4, &Spent { energy: 1.5, ..Spent::default() });

        let found = programs(&[(today, day.clone())]);

        assert_eq!(found.len(), 2);
        assert_eq!((found[0].1.seconds, found[0].1.traffic()), (60.0, 15));
        assert_eq!(day.whole(), Spent { seconds: 60.0, received: 10, sent: 5, energy: 1.5 });

        let days = BTreeMap::from([(today, day)]);
        let text = serde_json::to_string(&days).unwrap();

        assert_eq!(serde_json::from_str::<BTreeMap<NaiveDate, Day>>(&text).unwrap(), days);
    }

    #[test]
    fn only_a_battery_that_empties_counts() {
        let folder = std::env::temp_dir().join(format!("amend4-batteries-{}", std::process::id()));

        let write = |name: &str, files: &[(&str, &str)]| {
            fs::create_dir_all(folder.join(name)).unwrap();

            for (file, text) in files {
                fs::write(folder.join(name).join(file), format!("{text}\n")).unwrap();
            }
        };

        write("BAT0", &[("type", "Battery"), ("status", "Discharging"), ("power_now", "8000000")]);
        write("BAT1", &[("type", "Battery"), ("status", "Discharging"), ("current_now", "1000000"), ("voltage_now", "12000000")]);
        write("mouse", &[("type", "Battery"), ("scope", "Device"), ("status", "Discharging"), ("power_now", "9000000")]);
        write("AC", &[("type", "Mains")]);

        assert_eq!((batteries(&folder).len(), drawn(&folder)), (2, 20.0));

        write("BAT0", &[("status", "Charging")]);

        assert_eq!(drawn(&folder), 12.0);

        fs::remove_dir_all(folder).unwrap();
    }
}
