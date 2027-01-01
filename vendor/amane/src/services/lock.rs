use std::any::TypeId;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::pam::{self, Session};
use crate::changes;
use crate::watch;
use crate::{PamConfig, PamError, PamResult, Service};

// set by Lock::start, taken by the event loop when it wakes
static REQUESTED: AtomicBool = AtomicBool::new(false);

// whether the session is locked, or the compositor has been asked to lock it
static ACTIVE: AtomicBool = AtomicBool::new(false);

// the compositor did not lock, or ended the lock itself
static REFUSED: AtomicBool = AtomicBool::new(false);

// how long the lock screen may stay after the right password, in milliseconds
static LINGER: AtomicU64 = AtomicU64::new(0);

// the pam service file in /etc/pam.d that checks the password
const PAM_SERVICE: &str = "login";

// what the lock screen shows while App::lock holds the session
#[derive(Default)]
pub struct Lock {
    checking: bool,

    // the last authentication attempt was rejected or failed
    failed: bool,

    // when the session was locked, which tells one lock from the next
    since: Option<Instant>,

    // pam took the password, only pam sets it
    accepted: Option<Instant>,

    // the backend ends the lock once this is set, which takes an accepted password
    unlocked: bool,
    attempt: Option<Arc<Session>>,
}

// changes through authentication attempts rather than polling
impl Service for Lock {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

impl Lock {
    // an authentication attempt is in progress
    pub fn checking(&self) -> bool {
        self.checking
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    // the password was the right one, while the lock screen lingers and after it is gone
    pub fn accepted(&self) -> Option<Instant> {
        self.accepted
    }

    // the lock screen is gone, or goes right now
    pub fn unlocked(&self) -> bool {
        self.unlocked
    }

    pub fn since(&self) -> Option<Instant> {
        self.since
    }

    // the session is locked, or about to be
    pub fn active() -> bool {
        ACTIVE.load(Ordering::Relaxed)
    }

    pub(crate) fn set_active(active: bool) {
        if ACTIVE.swap(active, Ordering::SeqCst) != active {
            watch::tell(TypeId::of::<Self>());
        }
    }

    /*
     * keeps the lock screen for a moment after the right password, for the view to
     * show it leaving; it goes with leave(), and after this long in any case
     */
    pub fn linger(most: Duration) {
        LINGER.store(most.as_millis() as u64, Ordering::Relaxed);
    }

    // ends a lock whose password was accepted, and does nothing to any other
    pub fn leave() {
        let mut lock = Self::write();

        if lock.accepted.is_some() && !lock.unlocked {
            lock.unlocked = true;
        } else {
            lock.quiet();
        }
    }

    /*
     * locks the session with the view given to App::lock, from a button,
     * an ipc call or a thread; does nothing while already locked
     */
    pub fn start() {
        REQUESTED.store(true, Ordering::Relaxed);

        changes::mark_all();
    }

    // whether the lock was refused since this was last asked
    pub fn take_refusal() -> bool {
        REFUSED.swap(false, Ordering::Relaxed)
    }

    pub(crate) fn refuse() {
        Self::set_active(false);
        REFUSED.store(true, Ordering::Relaxed);
    }

    pub(crate) fn take_request() -> bool {
        REQUESTED.swap(false, Ordering::Relaxed)
    }

    // a new lock starts clean, not with the last one's unlocked or failed state
    pub(crate) fn reset() {
        let attempt = {
            let mut lock = Self::write();
            let attempt = lock.attempt.take();
            if let Some(attempt) = &attempt {
                attempt.abort();
            }
            *lock = Self {
                since: Some(Instant::now()),
                ..Self::default()
            };
            attempt
        };
        if let Some(attempt) = attempt {
            pam::abort_session(&attempt);
        }
    }

    /*
     * pam can take seconds to answer, so it runs on its own thread
     * and the screen unlocks only if it accepts the password
     */
    pub fn unlock(password: &str) {
        let _ = Self::begin(PamConfig::new(PAM_SERVICE), Some(String::from(password)));
    }

    /// Starts interactive unlocking for the current user. Use `Pam` to read and answer prompts.
    pub fn authenticate(config: PamConfig) -> Result<(), PamError> {
        Self::begin(config, None)
    }

    /// Cancels this lock's authentication attempt and keeps the session locked.
    pub fn abort() {
        let attempt = {
            let mut lock = Self::write();
            let attempt = lock.attempt.take();
            if let Some(attempt) = &attempt {
                attempt.abort();
            }
            lock.checking = false;
            lock.failed = false;
            lock.accepted = None;
            lock.unlocked = false;
            attempt
        };
        if let Some(attempt) = attempt {
            pam::abort_session(&attempt);
        }
    }

    fn begin(config: PamConfig, password: Option<String>) -> Result<(), PamError> {
        let config = config.for_lock()?;
        let attempt = Arc::new(Session::default());
        {
            let mut lock = Self::write();
            // one that is on its way out needs no other password
            if lock.checking || (lock.accepted.is_some() && !lock.unlocked) {
                lock.quiet();
                return Err(PamError::Busy);
            }
            lock.checking = true;
            lock.failed = false;
            lock.accepted = None;
            lock.unlocked = false;
            lock.attempt = Some(attempt.clone());
        }
        // Views can read both services in either order, so their write guards must never overlap.
        let result = pam::start(config, password, attempt.clone(), Some(Self::finished));
        if result.is_err() {
            let mut lock = Self::write();
            if attempt.is_current(&lock.attempt) {
                lock.attempt = None;
                lock.checking = false;
                lock.failed = true;
            } else {
                lock.quiet();
            }
        }
        result
    }

    /*
     * lets the user in without a password, for a fingerprint; `since` is the lock it was given
     * for, so that one that comes late does not open the next
     */
    pub fn accept(since: Instant) -> bool {
        let attempt = {
            let mut lock = Self::write();
            if !Self::active()
                || lock.since != Some(since)
                || lock.accepted.is_some()
                || lock.unlocked
            {
                lock.quiet();
                return false;
            }
            let attempt = lock.attempt.take();
            if let Some(attempt) = &attempt {
                attempt.abort();
            }
            lock.let_out();
            attempt
        };
        if let Some(attempt) = attempt {
            pam::abort_session(&attempt);
        }
        true
    }

    fn finished(attempt: &Arc<Session>, result: &PamResult) {
        let mut lock = Self::write();
        if !attempt.is_current(&lock.attempt) {
            lock.quiet();
            return;
        }
        lock.attempt = None;
        lock.checking = false;
        lock.failed = matches!(result, PamResult::Rejected(_) | PamResult::Error(_));

        if attempt.aborted() || *result != PamResult::Success {
            return;
        }

        lock.let_out();
    }

    fn let_out(&mut self) {
        self.checking = false;
        self.failed = false;
        self.accepted = Some(Instant::now());

        let most = Duration::from_millis(LINGER.load(Ordering::Relaxed));

        // nothing the view does or fails to do may keep the session locked
        let waits = !most.is_zero()
            && thread::Builder::new()
                .spawn(move || {
                    thread::sleep(most);

                    Self::leave();
                })
                .is_ok();

        self.unlocked = !waits;
    }
}
