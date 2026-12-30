//! What the lock screen knows besides Amane's [`Lock`]: what stands for the letters that were typed,
//! the picture of the screen it closes over, and when it is only shown to try it out.

use std::any::TypeId;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use amane::{Image, Lock, Service, Watch};

use crate::config::{LockBack, LockMove, Settings};
use crate::paths;
use crate::picture::Picture;
use crate::services::held::shared;
use crate::state::Panels;
use crate::ui::motion;

use super::{has, snapshots};

/// Milliseconds for the lock to open after the right password, before anything else moves.
pub const OPENS: f32 = 340.0;

/// Milliseconds for the way to the desktop after that.
pub fn takes(movement: LockMove) -> f32 {
    match movement {
        LockMove::Bloom => 1050.0,
        LockMove::Curtain => 720.0,
        LockMove::Doors => 820.0,
        LockMove::Fade => 480.0,
        LockMove::None => 0.0,
    }
}

/// The same for the way back, which nobody wants to wait for.
pub fn closes(movement: LockMove) -> f32 {
    takes(movement) * 0.8
}

/// A letter of the password, of which only the time is known.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sign {
    /// Tells it apart from all others, and makes it look different.
    pub serial: u32,
    pub came: Instant,
    pub went: Option<Instant>,
}

/// The lock screen without a lock, to see what it looks like.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Trial {
    pub since: Instant,
    /// When it was asked to go.
    pub ends: Option<Instant>,
}

#[derive(Default)]
pub struct Locking {
    pub signs: Vec<Sign>,
    /// How often something was typed, which turns the shape under the lock.
    pub presses: u32,
    /// Something was typed since it was locked.
    pub touched: bool,
    pub caps: bool,
    /// What each monitor showed before it was locked.
    pub stills: HashMap<String, PathBuf>,
    pub trial: Option<Trial>,
    /// The time of day it was locked at.
    pub since: Option<SystemTime>,
    /// How bright the picture is that only the lock has, part by part.
    pub brightness: Vec<f32>,
}

static SERIAL: AtomicU32 = AtomicU32::new(0);

shared!(Locking);

impl Service for Locking {
    fn new() -> Self {
        // what a shell that crashed has left behind
        let _ = std::fs::remove_dir_all(folder());

        Self::default()
    }

    fn listen() {}
}

fn folder() -> PathBuf {
    paths::runtime("lock")
}

impl Locking {
    /// How long a sign is still there after it was erased.
    pub const LEAVES: f32 = 160.0;

    /// The password is this long now.
    pub fn typed(length: usize) {
        let mut locking = Self::write();

        let gone = |sign: &Sign| sign.went.is_some_and(|at| at.elapsed().as_secs_f32() * 1000.0 > motion::length(Self::LEAVES));

        locking.signs.retain(|sign| !gone(sign));

        follow(&mut locking.signs, length);

        locking.presses = locking.presses.wrapping_add(1);
        locking.touched = true;
    }

    pub fn note_caps(caps: bool) {
        if Self::read().caps != caps {
            Self::write().caps = caps;
        }
    }

    /// Without anything from the last time, but with what is still so.
    fn renewed(&mut self) -> Self {
        Self { caps: self.caps, brightness: std::mem::take(&mut self.brightness), ..Self::default() }
    }

    /// A new lock begins, over these pictures of the monitors.
    fn begin(stills: HashMap<String, PathBuf>) {
        /// By then it has closed over them, on the slowest machine as well.
        const CLOSED: Duration = Duration::from_secs(4);

        let files: Vec<PathBuf> = stills.values().cloned().collect();

        let mut locking = Self::write();

        *locking = Self { stills, since: Some(SystemTime::now()), ..locking.renewed() };

        drop(locking);

        if files.is_empty() {
            return;
        }

        std::thread::spawn(move || {
            std::thread::sleep(CLOSED);

            for file in &files {
                let _ = std::fs::remove_file(file);
            }

            if Self::read().stills.values().any(|still| files.contains(still)) {
                Self::write().stills.clear();
            }
        });
    }

    /// Shows the lock screen for a moment without locking anything.
    pub fn try_out() {
        if Lock::active() {
            return;
        }

        Panels::clear();

        /// Long enough to look at all of it, when nobody ends it before that.
        const LOOKS: Duration = Duration::from_millis(2600);

        let since = Instant::now();

        let mut locking = Self::write();

        *locking = Self { trial: Some(Trial { since, ends: None }), ..locking.renewed() };

        drop(locking);

        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(motion::length(OPENS + closes(movement())) as u64) + LOOKS);

            if Self::read().trial.is_some_and(|trial| trial.since == since) {
                Self::enough();
            }
        });
    }

    /// Ends what [`Locking::try_out`] began.
    pub fn enough() {
        let known = Self::read().trial;

        if known.is_some_and(|trial| trial.ends.is_none()) {
            Self::write().trial = known.map(|trial| Trial { ends: Some(Instant::now()), ..trial });
        }
    }
}

/// Lets as many signs come or go as it takes.
fn follow(signs: &mut Vec<Sign>, length: usize) {
    let here = signs.iter().filter(|sign| sign.went.is_none()).count();

    let now = Instant::now();

    for sign in signs.iter_mut().rev().filter(|sign| sign.went.is_none()).take(here.saturating_sub(length)) {
        sign.went = Some(now);
    }

    for _ in here..length {
        signs.push(Sign { serial: SERIAL.fetch_add(1, Ordering::Relaxed), came: now, went: None });
    }
}

/// The shape that opens, as a program for the graphics card.
const BLOOM: &str = include_str!("../../assets/bloom.wgsl");

/// Where amane reads it from, if it could be written there.
pub fn bloom() -> Option<PathBuf> {
    let path = folder().join("bloom.wgsl");

    path.is_file().then_some(path)
}

/// Writes down what the lock screen needs, long before it does.
pub fn prepare() {
    drop(Locking::read());

    if let Err(error) = crate::config::write_atomically(&folder().join("bloom.wgsl"), BLOOM) {
        eprintln!("amend4: the lock screen will only fade: {error}");
    }
}

/// How the lock screen moves, with the settings there are.
pub fn movement() -> LockMove {
    if motion::still() { LockMove::None } else { Settings::read().config.lock.movement }
}

/// Takes pictures of the monitors to close over, and has them ready to be drawn. None of them come
/// when the lock screen is there at once.
pub fn take_stills() -> Receiver<HashMap<String, PathBuf>> {
    let (sender, receiver) = channel();

    if movement() == LockMove::None || !has("grim") {
        return receiver;
    }

    std::thread::spawn(move || {
        const STEP: Duration = Duration::from_millis(4);

        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);

        let stills: HashMap<String, PathBuf> = std::thread::scope(|scope| {
            let threads: Vec<_> = snapshots::grab()
                .into_iter()
                .map(|(output, frame, _)| {
                    scope.spawn(move || {
                        let path = folder().join(format!("{serial}-{output}.png"));

                        frame.save(&path, true).ok()?;

                        Some((output, path))
                    })
                })
                .collect();

            threads.into_iter().filter_map(|thread| thread.join().ok().flatten()).collect()
        });

        // asking for them is what gets them decoded
        while stills.values().filter(|path| !Image::loaded(path)).count() > 0 {
            std::thread::sleep(STEP);
        }

        if let Err(late) = sender.send(stills) {
            for file in late.0.into_values() {
                let _ = std::fs::remove_file(file);
            }
        }
    });

    receiver
}

/// Locks the session. The pictures get this long to arrive, since it was asked for.
pub fn start(stills: Option<(Receiver<HashMap<String, PathBuf>>, Instant)>) {
    /// Any longer and it would seem as if nothing had happened.
    const PATIENCE: Duration = Duration::from_millis(450);

    /// If the desktop is not ready to take over by then, it is shown as it is.
    const LATE: f32 = 900.0;

    let stills = stills
        .and_then(|(stills, since)| stills.recv_timeout(PATIENCE.saturating_sub(since.elapsed())).ok())
        .unwrap_or_default();

    let lingers = if movement() == LockMove::None { 0.0 } else { motion::length(OPENS) + LATE };

    Locking::begin(stills);

    Lock::linger(Duration::from_millis(lingers as u64));
    Lock::start();
}

/// The monitors whose window is ready to go on once the session is unlocked.
static READY: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn note_ready(output: &str) {
    READY.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(String::from(output));
}

/// Ends the lock as soon as it has opened on the screen, and the windows that take over are there.
/// It is accepted already, and Amane ends it by itself if this takes too long.
pub fn leave_soon(accepted: Instant) {
    static LEFT: Mutex<Option<Instant>> = Mutex::new(None);

    if LEFT.lock().unwrap_or_else(PoisonError::into_inner).replace(accepted) == Some(accepted) {
        return;
    }

    std::thread::spawn(move || {
        const STEP: Duration = Duration::from_millis(8);
        /// For a frame that was just drawn to be on the screen.
        const FRAME: Duration = Duration::from_millis(34);

        let opens = Duration::from_millis(motion::length(OPENS) as u64);

        std::thread::sleep(opens.saturating_sub(accepted.elapsed()));

        let count = crate::shell::monitors().len();

        while READY.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(0, HashSet::len) < count && Lock::active() {
            std::thread::sleep(STEP);
        }

        std::thread::sleep(FRAME);

        *READY.lock().unwrap_or_else(PoisonError::into_inner) = None;

        Lock::leave();
    });
}

/// Seconds the machine itself has slept since it was started.
pub fn slept() -> f64 {
    let read = |clock: libc::clockid_t| {
        // SAFETY: it is made of numbers, and on some systems of spaces between them
        let mut time: libc::timespec = unsafe { std::mem::zeroed() };

        // SAFETY: it only writes the time to where it is told
        unsafe { libc::clock_gettime(clock, &raw mut time) };

        time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
    };

    read(libc::CLOCK_BOOTTIME) - read(libc::CLOCK_MONOTONIC)
}

/// Locks the session by itself once nobody has touched anything for as long as the settings say, and
/// looks at the picture for the lock.
pub fn watch() {
    std::thread::spawn(|| {
        let news = Watch::new([TypeId::of::<Settings>()]);

        let mut idle = super::idle::Idle::new();
        let mut set = 0;

        let mut known = String::new();

        loop {
            let lock = Settings::read().config.lock.clone();

            if lock.after != set {
                // most people have something else for this, and then nothing is started at all
                idle.after((lock.after > 0).then(|| Duration::from_secs(u64::from(lock.after) * 60)), super::password::lock);

                set = lock.after;
            }

            // the theme only knows the wallpaper
            let picture = if lock.back == LockBack::Picture { lock.picture } else { String::new() };

            if picture != known {
                let brightness = if picture.trim().is_empty() { Vec::new() } else { Picture::open(&picture).brightness };

                Locking::write().brightness = brightness;

                known = picture;
            }

            news.wait(None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_as_many_signs_as_letters() {
        let count = |signs: &[Sign]| signs.iter().filter(|sign| sign.went.is_none()).count();

        let mut signs = Vec::new();

        follow(&mut signs, 3);

        assert_eq!(count(&signs), 3);

        let first = signs[0].serial;

        follow(&mut signs, 1);

        // the ones that go do so from the end, and are still seen for a moment
        assert_eq!((count(&signs), signs.len()), (1, 3));
        assert_eq!((signs[0].serial, signs[0].went), (first, None));

        follow(&mut signs, 2);

        assert_eq!((count(&signs), signs.len()), (2, 4));
        assert!(signs[3].serial > signs[2].serial);
    }

    #[test]
    fn a_running_machine_has_not_slept_in_between() {
        assert!((slept() - slept()).abs() < 0.1);
    }
}
