//! The reader of fingerprints, which fprintd looks after. A finger opens the lock screen as the
//! password does, and both are waited for at the same time.

use std::any::TypeId;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use amane::{Lock, Service, Watch};
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{MatchRule, Message};

use super::held::shared;
use super::greet;
use crate::config::Settings;
use crate::i18n::t;

const NAME: &str = "net.reactivated.Fprint";
const MANAGER: &str = "net.reactivated.Fprint.Manager";
const DEVICE: &str = "net.reactivated.Fprint.Device";
const ERROR: &str = "net.reactivated.Fprint.Error.";

/// In the order they are added. Nobody has to say which finger it is, as any of them opens the lock.
const FINGERS: [&str; 10] = [
    "right-index-finger",
    "left-index-finger",
    "right-thumb",
    "left-thumb",
    "right-middle-finger",
    "left-middle-finger",
    "right-ring-finger",
    "left-ring-finger",
    "right-little-finger",
    "left-little-finger",
];

/// Wrong fingers until only the password is left.
const TRIES: usize = 5;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum State {
    #[default]
    /// There is no fprintd.
    Missing,
    /// There is no reader.
    Bare,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Adding {
    pub done: usize,
    pub of: usize,
}

#[derive(Default)]
pub struct Finger {
    pub state: State,
    pub reader: String,
    /// The finger goes over it instead of onto it.
    pub swipe: bool,
    pub fingers: Vec<String>,
    pub adding: Option<Adding>,
    pub busy: bool,
    pub told: String,
    pub wrong: bool,
    /// It opens the lock that is there now.
    pub waits: bool,
    pub note: Option<(&'static str, Instant)>,
}

shared!(Finger);

impl Service for Finger {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// Whoever adds a finger has changed their mind.
static LEAVE: AtomicBool = AtomicBool::new(false);

/// The reader, on a connection of its own. fprintd lets go of it when that ends, whatever happens.
struct Reader {
    bus: Connection,
    path: OwnedObjectPath,
}

#[derive(Debug, PartialEq)]
enum Trouble {
    Missing,
    Bare,
    Empty,
    Used,
    Denied,
    Other(String),
}

impl From<zbus::Error> for Trouble {
    fn from(error: zbus::Error) -> Self {
        let zbus::Error::MethodError(name, text, _) = &error else { return Self::Other(error.to_string()) };

        match name.strip_prefix(ERROR) {
            Some("NoSuchDevice") => Self::Bare,
            Some("NoEnrolledPrints") => Self::Empty,
            Some("AlreadyInUse") => Self::Used,
            Some("PermissionDenied") => Self::Denied,
            _ if name.ends_with(".ServiceUnknown") || name.ends_with(".NameHasNoOwner") => Self::Missing,
            _ => Self::Other(text.clone().unwrap_or_else(|| name.to_string())),
        }
    }
}

impl Trouble {
    fn text(&self) -> String {
        String::from(match self {
            Self::Missing => t("It takes the package fprintd", "Нужен пакет fprintd"),
            Self::Bare => t("No reader was found", "Считыватель не найден"),
            Self::Empty => t("No finger was added yet", "Пальцев пока нет"),
            Self::Used => t("The reader is in use by another program", "Считыватель занят другой программой"),
            Self::Denied => t("Not allowed", "Не разрешено"),
            Self::Other(text) => text,
        })
    }
}

impl Reader {
    fn open() -> Result<Self, Trouble> {
        let bus = Connection::system()?;

        let path = bus.call_method(Some(NAME), "/net/reactivated/Fprint/Manager", Some(MANAGER), "GetDefaultDevice", &())?.body().deserialize()?;

        Ok(Self { bus, path })
    }

    fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(&self, member: &str, body: &B) -> Result<Message, Trouble> {
        Ok(self.bus.call_method(Some(NAME), &self.path, Some(DEVICE), member, body)?)
    }

    fn property<T: TryFrom<OwnedValue>>(&self, name: &str) -> Option<T> {
        let answer = self.bus.call_method(Some(NAME), &self.path, Some("org.freedesktop.DBus.Properties"), "Get", &(DEVICE, name)).ok()?;

        T::try_from(answer.body().deserialize::<OwnedValue>().ok()?).ok()
    }

    fn fingers(&self) -> Result<Vec<String>, Trouble> {
        match self.call("ListEnrolledFingers", &"") {
            Ok(answer) => Ok(answer.body().deserialize()?),
            Err(Trouble::Empty) => Ok(Vec::new()),
            Err(trouble) => Err(trouble),
        }
    }

    /// What the reader says about a finger, and whether that was the last of it.
    fn follow(&self, signal: &str) -> Result<Receiver<(String, bool)>, Trouble> {
        let rule = MatchRule::builder().msg_type(Type::Signal).sender(NAME)?.path(&self.path)?.interface(DEVICE)?.member(signal)?.build();

        let signals = MessageIterator::for_match_rule(rule, &self.bus, None)?;

        let (to, from) = channel();

        thread::spawn(move || {
            for signal in signals.flatten() {
                if signal.body().deserialize().is_ok_and(|said| to.send(said).is_err()) {
                    return;
                }
            }
        });

        Ok(from)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.bus.clone().close();
    }
}

/// What to do better, where the reader could not make the finger out.
fn hint(said: &str) -> Option<&'static str> {
    Some(match said.split_once('-')?.1 {
        "swipe-too-short" => t("Too short, once more", "Слишком коротко, ещё раз"),
        "finger-not-centered" => t("Put it in the middle", "Приложите по центру"),
        "remove-and-retry" => t("Lift it and once more", "Уберите и приложите ещё раз"),
        "retry-scan" => t("Once more", "Ещё раз"),
        "too-fast" => t("Too fast, once more", "Слишком быстро, ещё раз"),
        _ => return None,
    })
}

/// Looks for a reader, and for the fingers it knows.
pub fn refresh() {
    thread::spawn(|| {
        let known = Reader::open().and_then(|reader| {
            let fingers = reader.fingers()?;

            Ok((reader.property::<String>("name").unwrap_or_default(), reader.property::<String>("scan-type").is_some_and(|kind| kind == "swipe"), fingers))
        });

        let mut finger = Finger::write();

        match known {
            Ok((reader, swipe, fingers)) => {
                finger.state = State::Ready;
                finger.reader = reader;
                finger.swipe = swipe;
                finger.fingers = fingers;
            }
            Err(trouble) => {
                finger.state = if trouble == Trouble::Missing { State::Missing } else { State::Bare };
                finger.fingers.clear();

                // nothing that could be done about it from here
                if let Trouble::Other(text) = trouble {
                    eprintln!("amend4: no reader of fingers: {text}");
                }
            }
        }
    });
}

/// Whether nothing else is done with the reader right now.
fn begin() -> bool {
    let mut finger = Finger::write();

    if finger.busy {
        return false;
    }

    finger.busy = true;
    finger.wrong = false;
    finger.told.clear();

    LEAVE.store(false, Ordering::Relaxed);

    true
}

fn end(result: Result<String, Trouble>) {
    let mut finger = Finger::write();

    finger.busy = false;
    finger.adding = None;
    finger.wrong = result.is_err();
    finger.told = result.unwrap_or_else(|trouble| trouble.text());

    drop(finger);

    refresh();
}

pub fn add() {
    if begin() {
        thread::spawn(|| end(by_hand(enroll(), "fprintd-enroll")));
    }
}

pub fn stop() {
    LEAVE.store(true, Ordering::Relaxed);
}

/// Without an agent of polkit there is nobody to ask for the password, and the programs of fprintd are
/// left for it.
fn by_hand(result: Result<String, Trouble>, program: &str) -> Result<String, Trouble> {
    if result != Err(Trouble::Denied) {
        return result;
    }

    let way = if super::has("doas") { "doas" } else { "sudo" };
    let user = std::env::var("USER").unwrap_or_default();

    Err(Trouble::Other(format!("{}: {way} {program} {user}", Trouble::Denied.text())))
}

fn enroll() -> Result<String, Trouble> {
    const PATIENCE: Duration = Duration::from_secs(60);

    let reader = Reader::open()?;
    let known = reader.fingers()?;

    let free = FINGERS.iter().find(|name| !known.iter().any(|finger| finger == *name));
    let free = free.ok_or_else(|| Trouble::Other(String::from(t("All ten fingers are there", "Все десять пальцев уже добавлены"))))?;

    reader.call("Claim", &"")?;

    let news = reader.follow("EnrollStatus")?;

    reader.call("EnrollStart", free)?;

    let of = reader.property::<i32>("num-enroll-stages").map_or(0, |count| count.max(0) as usize);

    Finger::write().adding = Some(Adding { done: 0, of });

    let mut last = Instant::now();

    let result = loop {
        let (said, over) = match news.recv_timeout(Duration::from_millis(300)) {
            Ok(said) => said,
            Err(RecvTimeoutError::Timeout) if LEAVE.load(Ordering::Relaxed) => break Ok(String::new()),
            Err(RecvTimeoutError::Timeout) if last.elapsed() < PATIENCE => continue,
            Err(_) => break Err(Trouble::Other(String::from(t("Nobody touched the reader", "К считывателю никто не прикоснулся")))),
        };

        last = Instant::now();

        match said.as_str() {
            "enroll-completed" => break Ok(String::from(t("The finger is added", "Палец добавлен"))),
            "enroll-duplicate" => break Err(Trouble::Other(String::from(t("This finger is there already", "Этот палец уже добавлен")))),
            "enroll-data-full" => break Err(Trouble::Other(String::from(t("The reader has no room for more", "В считывателе больше нет места")))),
            _ if over => break Err(Trouble::Other(String::from(t("It did not work, try again", "Не получилось, попробуйте ещё раз")))),
            _ => {}
        }

        let mut finger = Finger::write();

        finger.told = hint(&said).map(String::from).unwrap_or_default();

        if said == "enroll-stage-passed"
            && let Some(adding) = &mut finger.adding
        {
            adding.done += 1;
        }
    };

    let _ = reader.call("EnrollStop", &());
    let _ = reader.call("Release", &());

    result
}

pub fn forget() {
    if begin() {
        thread::spawn(|| {
            let gone = Reader::open().and_then(|reader| {
                reader.call("Claim", &"")?;

                let gone = reader.call("DeleteEnrolledFingers2", &());

                let _ = reader.call("Release", &());

                gone.map(|_| String::from(t("Nothing is left of them", "Отпечатки удалены")))
            });

            end(by_hand(gone, "fprintd-delete"));
        });
    }
}

/// Waits for a finger whenever the screen is locked.
pub fn serve() {
    if greet::active() {
        return;
    }

    thread::spawn(|| {
        let news = Watch::new([TypeId::of::<Lock>(), TypeId::of::<Settings>()]);

        let mut seen = None;

        loop {
            let since = Lock::read().since();

            if Lock::active() && since.is_some() && since != seen && Settings::read().config.lock.finger {
                seen = since;

                if let Some(since) = since {
                    watch(since);
                }

                let mut finger = Finger::write();

                finger.waits = false;
                finger.note = None;
            }

            news.wait(None);
        }
    });
}

/// Whether the screen is still locked, and by the same lock.
fn is_wanted(since: Instant) -> bool {
    let lock = Lock::read();

    Lock::active() && lock.since() == Some(since) && lock.accepted().is_none() && !lock.unlocked()
}

fn watch(since: Instant) {
    const AGAIN: Duration = Duration::from_secs(2);

    let mut tries = 0;
    let mut worked = false;

    while is_wanted(since) && tries < TRIES {
        match verify(since, &mut tries, &mut worked) {
            Ok(true) => {
                Lock::accept(since);

                return;
            }
            Ok(false) => {}
            Err(Trouble::Missing | Trouble::Empty | Trouble::Denied) => return,
            Err(Trouble::Bare) if !worked => return,
            Err(trouble) => {
                eprintln!("amend4: the reader of fingers: {}", trouble.text());

                Finger::write().waits = false;

                thread::sleep(AGAIN);
            }
        }
    }

    if tries >= TRIES {
        let mut finger = Finger::write();

        finger.waits = false;
        finger.note = Some((t("Now only the password", "Теперь только пароль"), Instant::now()));

        drop(finger);

        thread::sleep(AGAIN);
    }
}

fn verify(since: Instant, tries: &mut usize, worked: &mut bool) -> Result<bool, Trouble> {
    const LOOK: Duration = Duration::from_millis(400);
    const NOTE: Duration = Duration::from_millis(2500);

    let reader = Reader::open()?;

    if reader.fingers()?.is_empty() {
        return Err(Trouble::Empty);
    }

    reader.call("Claim", &"")?;

    let news = reader.follow("VerifyStatus")?;

    reader.call("VerifyStart", &"any")?;

    *worked = true;

    Finger::write().waits = true;

    let right = loop {
        let (said, over) = match news.recv_timeout(LOOK) {
            Ok(said) => said,
            Err(RecvTimeoutError::Timeout) if is_wanted(since) => {
                if Finger::read().note.is_some_and(|(_, at)| at.elapsed() > NOTE) {
                    Finger::write().note = None;
                }

                continue;
            }
            Err(RecvTimeoutError::Timeout) => break false,
            Err(RecvTimeoutError::Disconnected) => return Err(Trouble::Bare),
        };

        match said.as_str() {
            "verify-match" => break true,
            "verify-no-match" => {
                *tries += 1;

                Finger::write().note = Some((t("Not this finger", "Не тот палец"), Instant::now()));
            }
            "verify-disconnected" | "verify-unknown-error" => return Err(Trouble::Other(said)),
            _ => Finger::write().note = hint(&said).map(|text| (text, Instant::now())),
        }

        if over {
            reader.call("VerifyStop", &())?;

            if *tries >= TRIES {
                break false;
            }

            reader.call("VerifyStart", &"any")?;
        }
    };

    let _ = reader.call("VerifyStop", &());
    let _ = reader.call("Release", &());

    Ok(right && is_wanted(since))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_reader_says_is_told() {
        assert!(hint("verify-retry-scan").is_some() && hint("enroll-swipe-too-short").is_some());
        assert_eq!((hint("verify-no-match"), hint("enroll-stage-passed"), hint("")), (None, None, None));
    }
}
