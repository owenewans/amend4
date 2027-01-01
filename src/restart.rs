//! Starting the shell again in the place of the one that runs.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use amane::Lock;

use crate::config::Settings;
use crate::services::greet;
use crate::services::windows::{Compositor, compositor};

/// Tells the next one when the last ones broke down.
const BROKE: &str = "AMEND4_BROKE";
/// Tells the next one to lock the screen again.
const LOCKED: &str = "AMEND4_LOCKED";

const LET_BACK: &str = "[ \"$(hyprctl keyword misc:allow_session_lock_restore true)\" = ok ] || hyprctl eval 'hl.config({ misc = { allow_session_lock_restore = true } })'";

/// A shell that breaks down more often than this, within so many seconds, stays down.
const TIMES: usize = 3;
const WITHIN: u64 = 60;

static OWES_LOCK: AtomicBool = AtomicBool::new(false);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

static STARTED: OnceLock<PathBuf> = OnceLock::new();

pub fn remember() {
    let _ = STARTED.set(running());
}

/// The program as it is on the disk now, which after an update is a newer one.
pub fn program() -> PathBuf {
    STARTED.get().filter(|path| path.is_file()).cloned().unwrap_or_else(running)
}

fn running() -> PathBuf {
    let path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("amend4"));

    let name = path.to_string_lossy();

    name.strip_suffix(" (deleted)").map(PathBuf::from).unwrap_or(path)
}

fn replace(broke: &[u64]) -> std::io::Error {
    let mut command = Command::new(program());

    command.env_remove(BROKE).env_remove(LOCKED);

    if greet::active() {
        command.arg("greet");
    }

    if !broke.is_empty() {
        let times: Vec<String> = broke.iter().map(u64::to_string).collect();

        command.env(BROKE, times.join(","));
    }

    // nobody but the one that has locked the session can unlock it, and its end does not
    if Lock::active() || OWES_LOCK.load(Ordering::Relaxed) {
        command.env(LOCKED, "1");
    }

    command.exec()
}

/// On purpose. What was asked for has to be answered first, so this takes a moment.
pub fn again() {
    std::thread::spawn(|| {
        Settings::save();
        crate::services::usage::save();

        std::thread::sleep(Duration::from_millis(150));

        while Lock::active() {
            std::thread::sleep(Duration::from_millis(300));
        }

        std::thread::sleep(Duration::from_millis(150));

        eprintln!("amend4: could not start again: {}", replace(&[]));
    });
}

/// Ends the shell at once. The usual way takes the graphics driver apart while the windows are still
/// being drawn, and that crashes.
pub fn end() -> ! {
    // SAFETY: ends the process and touches nothing in it
    unsafe { libc::_exit(0) }
}

/// Whether one more start makes sense, and the times to remember for it.
fn recent(before: &str, now: u64) -> Option<Vec<u64>> {
    let mut times: Vec<u64> =
        before.split(',').filter_map(|time| time.parse().ok()).filter(|time| now.saturating_sub(*time) < WITHIN).collect();

    times.push(now);

    (times.len() <= TIMES).then_some(times)
}

/*
 * when the thread that draws breaks down, everything is gone with it, the bar as well as the
 * lock screen. so it starts again instead of leaving an empty screen behind
 */
pub fn on_break_down() {
    let before = std::env::var(BROKE).unwrap_or_default();

    let usual = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info| {
        usual(info);

        if std::thread::current().name() != Some("main") {
            return;
        }

        match recent(&before, now()) {
            Some(times) => eprintln!("amend4: could not start again: {}", replace(&times)),
            None => eprintln!("amend4: this happened {TIMES} times within a minute, giving up"),
        }
    }));
}

/// Whether the one before ended behind the lock screen.
fn was_locked() -> bool {
    std::env::var_os(LOCKED).is_some()
}

pub fn lock_again() {
    const TRIES: usize = 20;

    if !was_locked() {
        return;
    }

    OWES_LOCK.store(true, Ordering::Relaxed);

    if compositor() == Compositor::Hyprland {
        amane::output(LET_BACK);
    }

    crate::services::locking::start(None);

    std::thread::spawn(|| {
        for _ in 0..TRIES {
            std::thread::sleep(Duration::from_millis(500));

            if Lock::active() {
                OWES_LOCK.store(false, Ordering::Relaxed);
            }

            if Lock::take_refusal() {
                Lock::start();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::recent;

    #[test]
    fn a_shell_that_keeps_breaking_stays_down() {
        assert_eq!(recent("", 100), Some(vec![100]));
        assert_eq!(recent("100", 110), Some(vec![100, 110]));
        assert_eq!(recent("100,110,115", 120), None);

        // long ago does not count
        assert_eq!(recent("10,20,115", 120), Some(vec![115, 120]));
    }
}
