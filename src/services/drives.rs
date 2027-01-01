//! Tells when a USB stick or drive was plugged in or pulled out. The kernel announces that, and a name
//! for it comes from udev if it runs.

use std::fs;
use std::io;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::config::{Settings, Sound};
use crate::i18n::t;
use crate::ui::icons;

use super::notify::Note;
use super::sound;
use super::stats::size_text;

const SYSTEM: &str = "/sys";
const LABELS: &str = "/run/udev/data";

/// One stick makes many events, for itself and every part of it.
const SETTLES: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq)]
struct Drive {
    path: PathBuf,
    size: u64,
    stick: bool,
    model: String,
    label: String,
}

pub fn serve() {
    thread::spawn(|| {
        let Ok(events) = Events::new() else {
            return;
        };

        let (system, labels) = (Path::new(SYSTEM), Path::new(LABELS));

        let mut known = plugged(system);

        for drive in &mut known {
            drive.label = label(&drive.path, labels).unwrap_or_default();
        }

        while events.wait().is_ok() {
            thread::sleep(SETTLES);

            events.skip();

            let now = plugged(system);

            let (gone, stay): (Vec<Drive>, Vec<Drive>) =
                known.into_iter().partition(|old| !now.iter().any(|new| new.path == old.path && new.size == old.size));

            known = stay;

            for drive in gone {
                tell(&drive, false);
            }

            for mut drive in now {
                if known.iter().any(|old| old.path == drive.path) {
                    continue;
                }

                drive.label = patient_label(&drive.path, labels);

                tell(&drive, true);

                known.push(drive);
            }
        }
    });
}

fn tell(drive: &Drive, here: bool) {
    let settings = Settings::read().config.notifications.clone();

    if !settings.drives {
        return;
    }

    let title = match (drive.stick, here) {
        (true, true) => t("USB stick plugged in", "Флешка подключена"),
        (true, false) => t("USB stick unplugged", "Флешка отключена"),
        (false, true) => t("USB drive plugged in", "USB-диск подключён"),
        (false, false) => t("USB drive unplugged", "USB-диск отключён"),
    };

    let (symbol, ring) = if here { (icons::USB, Sound::Plug) } else { (icons::USB_OFF, Sound::Unplug) };

    Note::new(title, &about(drive)).symbol(symbol).send();

    if settings.sound != Sound::Off && !settings.quiet {
        sound::play(ring);
    }
}

fn about(drive: &Drive) -> String {
    let name = if drive.label.is_empty() { &drive.model } else { &drive.label };

    let parts = [name.clone(), size_text(drive.size as f64)];

    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")
}

/// The USB drives that are there, with something in them.
fn plugged(system: &Path) -> Vec<Drive> {
    let folders = fs::read_dir(system.join("block")).into_iter().flatten().flatten();

    let mut drives: Vec<Drive> = folders
        .filter_map(|entry| {
            let path = fs::canonicalize(entry.path()).ok()?;

            if !is_usb(&path) {
                return None;
            }

            let size = size(&path).filter(|size| *size > 0)?;

            let model = ["device/vendor", "device/model"].map(|name| read(&path.join(name))).join(" ");

            Some(Drive {
                size,
                stick: read(&path.join("removable")) == "1",
                model: String::from(model.trim()),
                label: String::new(),
                path,
            })
        })
        .collect();

    drives.sort_by(|one, other| one.path.cmp(&other.path));

    drives
}

fn is_usb(path: &Path) -> bool {
    path.components().any(|part| {
        let number = part.as_os_str().to_str().and_then(|name| name.strip_prefix("usb"));

        number.is_some_and(|number| !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit()))
    })
}

fn read(file: &Path) -> String {
    fs::read_to_string(file).map(|text| String::from(text.trim())).unwrap_or_default()
}

fn size(folder: &Path) -> Option<u64> {
    const SECTOR: u64 = 512;

    Some(read(&folder.join("size")).parse::<u64>().ok()? * SECTOR)
}

/// udev reads the label a moment after the drive has come up.
fn patient_label(drive: &Path, labels: &Path) -> String {
    const TIMES: u32 = 12;

    if !labels.is_dir() {
        return String::new();
    }

    for _ in 0..TIMES {
        if let Some(label) = label(drive, labels) {
            return label;
        }

        thread::sleep(SETTLES);
    }

    String::new()
}

fn label(drive: &Path, labels: &Path) -> Option<String> {
    let parts = fs::read_dir(drive).into_iter().flatten().flatten().map(|entry| entry.path());

    let mut volumes: Vec<(u64, PathBuf)> =
        parts.filter(|part| part.join("partition").is_file()).filter_map(|part| Some((size(&part)?, part))).collect();

    volumes.sort_by_key(|(size, _)| std::cmp::Reverse(*size));

    if volumes.is_empty() {
        volumes.push((0, drive.to_path_buf()));
    }

    let mut found = String::new();

    for (_, volume) in volumes {
        let text = fs::read_to_string(labels.join(format!("b{}", read(&volume.join("dev"))))).ok()?;

        if found.is_empty() && let Some(label) = text.lines().find_map(|line| line.strip_prefix("E:ID_FS_LABEL_ENC=")) {
            found = plain(label);
        }
    }

    Some(found)
}

fn plain(label: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = label.as_bytes();

    while let Some((first, others)) = rest.split_first() {
        let code = rest.strip_prefix(b"\\x").and_then(|code| code.get(..2)).and_then(|code| std::str::from_utf8(code).ok());

        if let Some(byte) = code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            bytes.push(byte);
            rest = &rest[4..];
        } else {
            bytes.push(*first);
            rest = others;
        }
    }

    let text: String = String::from_utf8_lossy(&bytes).chars().filter(|letter| !letter.is_control()).collect();

    String::from(text.trim())
}

/// Tells from the kernel that something was plugged in or out.
struct Events(OwnedFd);

impl Events {
    fn new() -> io::Result<Self> {
        let socket = unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_KOBJECT_UEVENT) };

        if socket < 0 {
            return Err(io::Error::last_os_error());
        }

        let socket = unsafe { OwnedFd::from_raw_fd(socket) };

        let mut address: libc::sockaddr_nl = unsafe { mem::zeroed() };

        address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        address.nl_groups = 1;

        let length = mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t;

        if unsafe { libc::bind(socket.as_raw_fd(), (&raw const address).cast(), length) } < 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(Self(socket))
    }

    fn wait(&self) -> io::Result<()> {
        loop {
            match self.next(0) {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.raw_os_error() == Some(libc::ENOBUFS) => return Ok(()),
                Err(error) => return Err(error),
            }
        }
    }

    fn skip(&self) {
        while self.next(libc::MSG_DONTWAIT).is_ok() {}
    }

    fn next(&self, flags: libc::c_int) -> io::Result<bool> {
        let mut buffer = [0_u8; 8192];

        let read = unsafe { libc::recv(self.0.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), flags) };

        if read < 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(is_about_a_drive(&buffer[..read as usize]))
    }
}

fn is_about_a_drive(message: &[u8]) -> bool {
    message.split(|byte| *byte == 0).any(|line| line == b"SUBSYSTEM=block")
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn write(file: PathBuf, text: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn only_usb_drives_with_something_in_them_count() {
        let base = std::env::temp_dir().join(format!("amend4-drives-{}", std::process::id()));

        let drive = |name: &str, bus: &str, size: &str, removable: &str| {
            let folder = base.join("devices").join(bus).join("block").join(name);

            write(folder.join("size"), size);
            write(folder.join("removable"), removable);
            write(folder.join("device/vendor"), "Kingston \n");
            write(folder.join("device/model"), "DataTraveler 3.0\n");

            fs::create_dir_all(base.join("block")).unwrap();
            symlink(&folder, base.join("block").join(name)).unwrap();

            folder
        };

        drive("sda", "pci0/ata7", "1000", "0\n");
        drive("sdd", "pci0/usb2/2-1/host9", "0\n", "1\n");

        let stick = drive("sdc", "pci0/usb1/1-9/host8", "120164352\n", "1\n");
        let labels = base.join("labels");

        for (part, size, number) in [("sdc1", "120000000", "8:33"), ("sdc2", "65536", "8:34")] {
            write(stick.join(part).join("partition"), "1");
            write(stick.join(part).join("size"), size);
            write(stick.join(part).join("dev"), number);
        }

        write(labels.join("b8:34"), "E:ID_FS_LABEL_ENC=VTOYEFI\n");

        let early = label(&stick, &labels);

        write(labels.join("b8:33"), "E:ID_FS_LABEL=My_photos\nE:ID_FS_LABEL_ENC=My\\x20photos\n");

        let mut found = plugged(&base);
        let late = label(&found[0].path, &labels);

        fs::remove_dir_all(&base).unwrap();

        assert_eq!(found.len(), 1);
        assert!(found[0].stick);
        assert_eq!((early, late.as_deref()), (None, Some("My photos")));
        assert!(about(&found[0]).starts_with("Kingston DataTraveler 3.0, 57"));

        found[0].label = late.unwrap();

        assert!(about(&found[0]).starts_with("My photos, 57"));
    }

    #[test]
    fn labels_are_written_out() {
        assert_eq!(plain("Ventoy"), "Ventoy");
        assert_eq!(plain("\\xd0\\x94\\xd0\\xb8\\xd1\\x81\\xd0\\xba\\x20C"), "Диск C");
        assert_eq!(plain("a\\x"), "a\\x");
    }

    #[test]
    fn other_devices_do_not_matter() {
        assert!(is_about_a_drive(b"add@/devices/x/block/sdc\0ACTION=add\0SUBSYSTEM=block\0DEVTYPE=disk\0"));
        assert!(!is_about_a_drive(b"add@/devices/x/usb1/1-9\0ACTION=add\0SUBSYSTEM=usb\0"));
    }
}
