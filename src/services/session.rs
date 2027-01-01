//! Ending the session, or putting the machine to sleep.
//!
//! logind and elogind let whoever sits at the machine do that, and are asked directly. Without either
//! of them the commands of the system do it, which need root.

use std::ffi::OsString;
use std::io::Write;
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use amane::{Argument, Bus};

use super::notify::Note;
use super::root;
use crate::i18n::t;
use crate::ui::icons;

const NAME: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Power {
    Sleep,
    Restart,
    Off,
}

impl Power {
    /// What logind calls it.
    fn name(self) -> &'static str {
        match self {
            Self::Sleep => "Suspend",
            Self::Restart => "Reboot",
            Self::Off => "PowerOff",
        }
    }

    /// The commands that do the same, any of them.
    fn commands(self) -> &'static [&'static str] {
        match self {
            Self::Sleep => &["zzz", "pm-suspend"],
            Self::Restart => &["reboot"],
            Self::Off => &["poweroff"],
        }
    }
}

/// Does it from a thread of its own, or says that it cannot.
pub fn power(power: Power) {
    std::thread::spawn(move || {
        if by_logind(power, "yes") || by_command(power) || by_logind(power, "challenge") {
            return;
        }

        let title = match power {
            Power::Sleep => t("Sleep did not work", "Не удалось уснуть"),
            Power::Restart => t("The restart did not work", "Не удалось перезапустить"),
            Power::Off => t("The shutdown did not work", "Не удалось выключить"),
        };

        let commands = power.commands().join(", ");

        let body = match crate::i18n::russian() {
            true => format!("Нужен elogind, либо doas или sudo должны запускать {commands} без пароля"),
            false => format!("It takes elogind, or doas or sudo that may run {commands} without a password"),
        };

        Note::new(title, &body).symbol(icons::POWER_SETTINGS_NEW).send();
    });
}

/// Asks logind, if that is its answer to whether it would. "challenge" is a yes that needs a password.
fn by_logind(power: Power, answer: &str) -> bool {
    let bus = Bus::system();

    if would(&bus, power) != answer {
        return false;
    }

    bus.call(NAME, PATH, MANAGER, power.name(), &[Argument::from(answer == "challenge")]);

    true
}

fn would(bus: &Bus, power: Power) -> String {
    bus.call(NAME, PATH, MANAGER, &format!("Can{}", power.name()), &[]).text().to_string()
}

/// Whether logind lets this user do it without a question.
pub fn can(power: Power) -> bool {
    would(&Bus::system(), power) == "yes"
}

fn by_command(power: Power) -> bool {
    // some let the user do this without root
    if power == Power::Sleep && std::fs::write("/sys/power/state", "mem").is_ok() {
        return true;
    }

    power.commands().iter().any(|command| root::run(&[command]))
}

/// Ends the compositor when there is no better way to tell it.
pub fn end_compositor() {
    match compositor_process() {
        // SAFETY: a signal to a process that was just asked for
        Some(process) => drop(unsafe { libc::kill(process, libc::SIGTERM) }),
        None => {
            let title = t("Logging out did not work", "Не удалось выйти");

            Note::new(title, t("End the session in the compositor", "Завершите сеанс в композиторе")).symbol(icons::LOGOUT).send();
        }
    }
}

/// Where the compositor listens.
fn socket() -> PathBuf {
    let set = |name: &str, usual: &str| std::env::var_os(name).unwrap_or_else(|| OsString::from(usual));

    // a full path takes the place of the folder
    PathBuf::from(set("XDG_RUNTIME_DIR", "/run")).join(set("WAYLAND_DISPLAY", "wayland-0"))
}

fn compositor_process() -> Option<i32> {
    let stream = UnixStream::connect(socket()).ok()?;

    let mut other = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;

    // SAFETY: the socket is open, and both live as long as the call and have the size it is told
    let known = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut other).cast(), &raw mut size)
    };

    // SAFETY: only asks for a number
    let ours = other.uid == unsafe { libc::getuid() };

    // a socket that something else has opened for it, like the first process, is no way to find it
    (known == 0 && ours && other.pid > 1).then_some(other.pid)
}

/// Asks Mango to end. Whether it was told.
pub fn end_mango() -> bool {
    let Some(path) = std::env::var_os("MANGO_INSTANCE_SIGNATURE") else {
        return false;
    };

    UnixStream::connect(path).and_then(|mut stream| stream.write_all(b"dispatch quit\n")).is_ok()
}
