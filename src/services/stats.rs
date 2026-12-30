//! Load, memory, disk, network and battery-powered peripherals.

use std::collections::VecDeque;
use std::fs;
use std::mem::MaybeUninit;
use std::path::Path;
use std::time::{Duration, Instant};

use amane::{Bluetooth, Service};

use crate::config::write_atomically;
use crate::paths;
use crate::services::held::{held, shared};

pub(super) const HISTORY: usize = 60;

const KEPT: &str = "load.json";

const FRESH: Duration = Duration::from_secs(30);

#[derive(Default, Clone, PartialEq)]
pub struct Peripheral {
    pub name: String,
    pub percent: u8,
    pub charging: bool,
}

#[derive(Default)]
pub struct Stats {
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub temperature: Option<f32>,
    /// The fastest core right now, in GHz.
    pub clock: Option<f32>,
    pub memory_used: u64,
    pub memory_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
    /// Bytes a second.
    pub received: f32,
    pub sent: f32,
    pub cpu_history: VecDeque<f32>,
    pub memory_history: VecDeque<f32>,
    pub received_history: VecDeque<f32>,
    pub sent_history: VecDeque<f32>,
    pub peripherals: Vec<Peripheral>,

    ticks: Vec<(u64, u64)>,
    traffic: Option<(u64, u64, Instant)>,
}

shared!(Stats);

impl Service for Stats {
    fn new() -> Self {
        let mut stats = Self::default();

        stats.apply(&Sample::take(true));

        stats.set_histories(recalled(&paths::runtime(KEPT)).unwrap_or_default());

        stats
    }

    // disks and D-Bus can be slow, so everything is read before the lock is taken
    fn listen() {
        for round in 1_u32.. {
            std::thread::sleep(Duration::from_secs(2));

            let sample = Sample::take(round % 15 == 0);

            let histories = {
                let mut stats = Self::write();

                stats.apply(&sample);

                stats.histories()
            };

            let _ = write_atomically(&paths::runtime(KEPT), &serde_json::to_string(&histories).unwrap_or_default());
        }
    }
}

impl Stats {
    fn histories(&self) -> [VecDeque<f32>; 4] {
        [&self.cpu_history, &self.memory_history, &self.received_history, &self.sent_history].map(Clone::clone)
    }

    fn set_histories(&mut self, histories: [VecDeque<f32>; 4]) {
        [self.cpu_history, self.memory_history, self.received_history, self.sent_history] = histories;
    }

    pub fn memory(&self) -> f32 {
        share(self.memory_used, self.memory_total)
    }

    pub fn disk(&self) -> f32 {
        share(self.disk_used, self.disk_total)
    }

    fn apply(&mut self, sample: &Sample) {
        let loads: Vec<f32> = sample
            .ticks
            .iter()
            .enumerate()
            .map(|(index, &(busy, total))| {
                let (old_busy, old_total) = self.ticks.get(index).copied().unwrap_or_default();

                let total = total.saturating_sub(old_total);

                share(busy.saturating_sub(old_busy), total)
            })
            .collect();

        if let Some((all, cores)) = loads.split_first() {
            self.cpu = *all;
            self.cores = cores.to_vec();
        }

        self.ticks = sample.ticks.clone();
        self.temperature = sample.temperature;
        self.clock = sample.clock;

        (self.memory_used, self.memory_total) = sample.memory;
        (self.swap_used, self.swap_total) = sample.swap;

        if let Some(disk) = sample.disk {
            (self.disk_used, self.disk_total) = disk;
        }

        if let Some(peripherals) = &sample.peripherals {
            self.peripherals.clone_from(peripherals);
        }

        let now = Instant::now();
        let (received, sent) = sample.traffic;

        if let Some((old_received, old_sent, at)) = self.traffic {
            let seconds = now.duration_since(at).as_secs_f32().max(0.1);

            self.received = received.saturating_sub(old_received) as f32 / seconds;
            self.sent = sent.saturating_sub(old_sent) as f32 / seconds;
        }

        self.traffic = Some((received, sent, now));

        let memory = self.memory();

        remember(&mut self.cpu_history, self.cpu);
        remember(&mut self.memory_history, memory);
        remember(&mut self.received_history, self.received);
        remember(&mut self.sent_history, self.sent);
    }
}

fn recalled(file: &Path) -> Option<[VecDeque<f32>; 4]> {
    let age = fs::metadata(file).ok()?.modified().ok()?.elapsed().unwrap_or_default();

    if age > FRESH {
        return None;
    }

    let mut histories: [VecDeque<f32>; 4] = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;

    for history in &mut histories {
        history.drain(..history.len().saturating_sub(HISTORY));
    }

    Some(histories)
}

fn remember(history: &mut VecDeque<f32>, value: f32) {
    if history.len() >= HISTORY {
        history.pop_front();
    }

    history.push_back(value);
}

fn share(part: u64, whole: u64) -> f32 {
    if whole == 0 { 0.0 } else { part as f32 / whole as f32 }
}

struct Sample {
    /// Busy and total ticks, for all cores together and then for each.
    ticks: Vec<(u64, u64)>,
    temperature: Option<f32>,
    clock: Option<f32>,
    memory: (u64, u64),
    swap: (u64, u64),
    disk: Option<(u64, u64)>,
    traffic: (u64, u64),
    peripherals: Option<Vec<Peripheral>>,
}

impl Sample {
    fn take(with_slow: bool) -> Self {
        let memory = fs::read_to_string("/proc/meminfo").unwrap_or_default();

        let (memory, swap) = parse_memory(&memory);

        Self {
            ticks: parse_ticks(&fs::read_to_string("/proc/stat").unwrap_or_default()),
            temperature: temperature(),
            clock: parse_clock(&fs::read_to_string("/proc/cpuinfo").unwrap_or_default()),
            memory,
            swap,
            disk: with_slow.then(disk).flatten(),
            traffic: traffic(),
            peripherals: with_slow.then(peripherals),
        }
    }
}

fn parse_ticks(text: &str) -> Vec<(u64, u64)> {
    text.lines()
        .take_while(|line| line.starts_with("cpu"))
        .map(|line| {
            let numbers: Vec<u64> = line.split_whitespace().skip(1).take(8).filter_map(|n| n.parse().ok()).collect();

            let total: u64 = numbers.iter().sum();
            let idle: u64 = numbers.iter().skip(3).take(2).sum();

            (total - idle, total)
        })
        .collect()
}

fn parse_clock(text: &str) -> Option<f32> {
    text.lines()
        .filter_map(|line| line.strip_prefix("cpu MHz")?.split_once(':')?.1.trim().parse::<f32>().ok())
        .reduce(f32::max)
        .map(|megahertz| megahertz / 1000.0)
}

fn parse_memory(text: &str) -> ((u64, u64), (u64, u64)) {
    let bytes = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };

    let (total, swap) = (bytes("MemTotal"), bytes("SwapTotal"));

    ((total.saturating_sub(bytes("MemAvailable")), total), (swap.saturating_sub(bytes("SwapFree")), swap))
}

// bridges and tunnels repeat traffic a real interface already counted
pub(super) fn traffic() -> (u64, u64) {
    parse_traffic(&fs::read_to_string("/proc/net/dev").unwrap_or_default())
}

fn parse_traffic(text: &str) -> (u64, u64) {
    let mut sum = (0, 0);

    for line in text.lines().skip(2) {
        let Some((name, numbers)) = line.split_once(':') else {
            continue;
        };

        if ["lo", "veth", "docker", "br-", "virbr", "tun", "wg"].iter().any(|skip| name.trim().starts_with(skip)) {
            continue;
        }

        let numbers: Vec<u64> = numbers.split_whitespace().filter_map(|number| number.parse().ok()).collect();

        sum.0 += numbers.first().copied().unwrap_or(0);
        sum.1 += numbers.get(8).copied().unwrap_or(0);
    }

    sum
}

fn temperature() -> Option<f32> {
    for monitor in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let folder = monitor.path();

        let name = fs::read_to_string(folder.join("name")).unwrap_or_default();

        if !matches!(name.trim(), "coretemp" | "k10temp" | "zenpower" | "cpu_thermal") {
            continue;
        }

        let reading = fs::read_to_string(folder.join("temp1_input")).ok()?;

        return reading.trim().parse::<f32>().ok().map(|thousandths| thousandths / 1000.0);
    }

    None
}

fn disk() -> Option<(u64, u64)> {
    let mut about = MaybeUninit::<libc::statvfs>::uninit();

    // SAFETY: the kernel fills all of it, unless it says that it could not
    let about = unsafe {
        if libc::statvfs(c"/".as_ptr(), about.as_mut_ptr()) != 0 {
            return None;
        }

        about.assume_init()
    };

    let size = about.f_frsize;

    Some(((about.f_blocks - about.f_bfree) * size, about.f_blocks * size))
}

/// Mice, keyboards and gamepads tell the kernel, headphones tell BlueZ.
fn peripherals() -> Vec<Peripheral> {
    let mut found = by_kernel(Path::new("/sys/class/power_supply"));

    for device in held::<Bluetooth>().devices().iter().filter(|device| device.connected()) {
        // some are known to both
        if let Some(percent) = device.battery()
            && !found.iter().any(|known| known.name == device.name())
        {
            found.push(Peripheral { name: String::from(device.name()), percent, charging: false });
        }
    }

    found
}

fn by_kernel(folder: &Path) -> Vec<Peripheral> {
    let mut found = Vec::new();

    for supply in fs::read_dir(folder).into_iter().flatten().flatten() {
        let read = |name: &str| {
            let text = fs::read_to_string(supply.path().join(name)).unwrap_or_default();

            String::from(text.trim())
        };

        // the battery of a laptop and its charger power the machine, not a device
        if read("scope") != "Device" || read("type") != "Battery" || read("present") == "0" {
            continue;
        }

        let Some(percent) = read("capacity").parse().ok().or_else(|| level(&read("capacity_level"))) else {
            continue;
        };

        found.push(Peripheral { name: read("model_name"), percent, charging: read("status") == "Charging" });
    }

    found.sort_by(|first, second| first.name.cmp(&second.name));

    found
}

/// Some devices only tell about how much is left.
fn level(name: &str) -> Option<u8> {
    match name {
        "Critical" => Some(5),
        "Low" => Some(20),
        "Normal" => Some(55),
        "High" => Some(80),
        "Full" => Some(100),
        _ => None,
    }
}

/// "5.7 GB", with one decimal while it still says something.
pub fn size_text(bytes: f64) -> String {
    let units = if crate::i18n::russian() { ["Б", "КБ", "МБ", "ГБ", "ТБ"] } else { ["B", "KB", "MB", "GB", "TB"] };

    let mut size = bytes;
    let mut unit = 0;

    while size >= 1000.0 && unit < units.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }

    let number = if unit > 0 && size < 100.0 { format!("{size:.1}") } else { format!("{size:.0}") };

    let number = if crate::i18n::russian() { number.replace('.', ",") } else { number };

    format!("{number} {}", units[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_and_waiting_are_not_load() {
        assert_eq!(parse_ticks("cpu  10 0 10 70 10 0 0 0 0 0\ncpu0 1 0 1 8 0 0 0 0\nintr 5"), [(20, 100), (2, 10)]);
    }

    #[test]
    fn the_history_survives_a_quick_restart_only() {
        let file = std::env::temp_dir().join(format!("amend4-load-{}.json", std::process::id()));

        assert!(recalled(&file).is_none());

        let long: VecDeque<f32> = (0..HISTORY + 5).map(|value| value as f32).collect();

        fs::write(&file, serde_json::to_string(&[long, VecDeque::from([0.5]), VecDeque::new(), VecDeque::new()]).unwrap()).unwrap();

        let back = recalled(&file).unwrap();

        assert_eq!((back[0].len(), back[0][0], back[1][0]), (HISTORY, 5.0, 0.5));

        let old = std::time::SystemTime::now() - FRESH * 2;

        fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();

        assert!(recalled(&file).is_none());

        fs::write(&file, "nonsense").unwrap();

        assert!(recalled(&file).is_none());

        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn memory_counts_what_is_not_available() {
        let text = "MemTotal: 100 kB\nMemFree: 1 kB\nMemAvailable: 60 kB\nSwapTotal: 10 kB\nSwapFree: 4 kB";

        assert_eq!(parse_memory(text), ((40 * 1024, 100 * 1024), (6 * 1024, 10 * 1024)));
    }

    #[test]
    fn traffic_skips_virtual_interfaces() {
        let text = "a\nb\n lo: 5 0 0 0 0 0 0 0 5 0\n eth0: 7 0 0 0 0 0 0 0 9 0\n wg0: 7 0 0 0 0 0 0 0 9 0";

        assert_eq!(parse_traffic(text), (7, 9));
    }
    #[test]
    fn only_devices_count_as_peripherals() {
        let folder = std::env::temp_dir().join(format!("amend4-supplies-{}", std::process::id()));

        let supplies: [(&str, &[(&str, &str)]); 4] = [
            ("BAT0", &[("type", "Battery"), ("capacity", "50"), ("model_name", "Laptop")]),
            ("AC", &[("type", "Mains")]),
            ("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity_level", "Normal"), ("status", "Discharging"), ("model_name", "Mouse")]),
            ("pad", &[("type", "Battery"), ("scope", "Device"), ("capacity", "90"), ("status", "Charging"), ("model_name", "Gamepad")]),
        ];

        for (name, files) in supplies {
            fs::create_dir_all(folder.join(name)).unwrap();

            for (file, text) in files {
                fs::write(folder.join(name).join(file), format!("{text}\n")).unwrap();
            }
        }

        let found = by_kernel(&folder);

        fs::remove_dir_all(&folder).unwrap();

        let mouse = Peripheral { name: String::from("Mouse"), percent: 55, charging: false };
        let pad = Peripheral { name: String::from("Gamepad"), percent: 90, charging: true };

        assert!(found == [pad, mouse]);
    }
}
