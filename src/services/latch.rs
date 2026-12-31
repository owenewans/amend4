use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use amane::{Lock, Service, Watch};
use serde::{Deserialize, Serialize};

use super::keyring::{self, Keeper, Keyring};
use super::keepass::Standing;
use super::notify::Note;
use super::{find, greet, keepass};
use crate::config::write_privately;
use crate::i18n::t;
use crate::paths;
use crate::ui::icons;

const SEALER: &str = "systemd-creds";
const NAME: &str = "--name=amend4-keepassxc";

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Latch {
    #[default]
    Off,
    Asks,
    Checks,
    Wrong,
    Stale,
    Unsealed,
    On,
}

impl Latch {
    pub fn is_on(self) -> bool {
        self != Self::Off
    }

    pub fn asks(self) -> bool {
        matches!(self, Self::Asks | Self::Checks | Self::Wrong | Self::Stale | Self::Unsealed)
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Off | Self::Asks => t("After the login and after the lock screen, the password is typed once", "После входа и после блокировки экрана, пароль вводится один раз"),
            Self::Checks => t("Checking", "Проверяю"),
            Self::Wrong => t("Wrong password, or the database needs a key file too", "Пароль не подошёл, или базе нужен ещё файл-ключ"),
            Self::Stale => t("The password no longer fits, type it again", "Пароль больше не подходит, введите его ещё раз"),
            Self::Unsealed => t("It takes systemd 256 or newer", "Нужен systemd 256 или новее"),
            Self::On => t("On, the password is sealed for you on this computer", "Включено, пароль заперт для вас на этом компьютере"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Kept {
    base: PathBuf,
    password: String,
}

static NEWS: Mutex<Option<Sender<()>>> = Mutex::new(None);

fn file() -> PathBuf {
    paths::state("keepassxc.sealed")
}

pub fn now() -> Latch {
    if file().is_file() { Latch::On } else { Latch::Off }
}

fn show(latch: Latch) {
    if Keyring::read().latch != latch {
        Keyring::write().latch = latch;
    }
}

fn nudge() {
    if let Some(news) = &*NEWS.lock().unwrap_or_else(PoisonError::into_inner) {
        let _ = news.send(());
    }
}

pub fn set(on: bool) {
    if on {
        show(Latch::Asks);
    } else {
        forget();
    }
}

pub fn forget() {
    let _ = fs::remove_file(file());

    show(Latch::Off);
}

pub fn keep(password: String) {
    if password.is_empty() || Keyring::read().latch == Latch::Checks {
        return;
    }

    show(Latch::Checks);

    thread::spawn(move || {
        let Some(base) = keyring::led_base() else {
            return show(Latch::Wrong);
        };

        if !fits(&base, &password) {
            return show(Latch::Wrong);
        }

        let sealed = serde_json::to_string(&Kept { base, password }).ok().and_then(|text| seal(&text));

        let is_kept = sealed.is_some_and(|sealed| write_privately(&file(), &sealed).is_ok());

        show(if is_kept { Latch::On } else { Latch::Unsealed });

        nudge();
    });
}

fn told(command: &mut Command, words: &str) -> io::Result<Option<String>> {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;

    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(words.as_bytes());
    }

    let output = child.wait_with_output()?;

    Ok(output.status.success().then(|| String::from_utf8(output.stdout).ok()).flatten())
}

fn fits(base: &Path, password: &str) -> bool {
    let Some(program) = find("keepassxc-cli") else {
        return false;
    };

    matches!(told(Command::new(program).args(["db-info", "-q"]).arg(base), &format!("{password}\n")), Ok(Some(_)))
}

fn seal(text: &str) -> Option<String> {
    told(Command::new(SEALER).args(["encrypt", "--user", NAME, "-", "-"]), text).ok().flatten().filter(|sealed| !sealed.trim().is_empty())
}

fn unseal(sealed: &str) -> Option<Kept> {
    let text = told(Command::new(SEALER).args(["decrypt", "--user", NAME, "-", "-"]), sealed).ok().flatten()?;

    serde_json::from_str(&text).ok()
}

pub fn serve() {
    if greet::active() {
        return;
    }

    let (tell, news) = channel();

    *NEWS.lock().unwrap_or_else(PoisonError::into_inner) = Some(tell);

    thread::spawn(|| {
        let locks = Watch::new([std::any::TypeId::of::<Lock>()]);

        loop {
            locks.wait(None);
            nudge();
        }
    });

    thread::spawn(|| keepass::follow_window(nudge));

    thread::spawn(move || {
        tend(&news);
    });
}

fn tend(news: &Receiver<()>) {
    const AGAIN: Duration = Duration::from_secs(3);
    const APART: Duration = Duration::from_secs(20);

    let mut opened: Option<String> = None;
    let mut woken: Option<Instant> = None;

    loop {
        let base = keyring::led_base().filter(|_| now() == Latch::On);
        let is_there = base.as_ref().is_some_and(|base| base.is_file());

        let window = keepass::window();

        if !is_there || Lock::active() || window != opened {
            opened = None;
        }

        let may_wake = is_there && window.is_none() && !Lock::active() && Keyring::read().keeper == Keeper::Keepass;

        if may_wake && woken.is_none_or(|then| then.elapsed() > APART) {
            woken = Some(Instant::now());

            keyring::wake();

            continue;
        }

        if let Some(base) = base.as_ref().filter(|_| is_there && opened.is_none() && window.is_some() && !Lock::active()) {
            open(base);

            opened = window;
        }

        let waits = base.is_some() && !is_there;

        let is_over = if waits { news.recv_timeout(AGAIN).is_err_and(|error| error == std::sync::mpsc::RecvTimeoutError::Disconnected) } else { news.recv().is_err() };

        if is_over {
            break;
        }

        while news.try_recv().is_ok() {}
    }
}

fn open(base: &Path) {
    let kept = fs::read_to_string(file()).ok().and_then(|sealed| unseal(&sealed));

    let Some(kept) = kept.filter(|kept| kept.base == base && (is_older(base, &file()) || fits(base, &kept.password))) else {
        return show(Latch::Stale);
    };

    keepass::open_base(base, &kept.password);

    match settled() {
        Standing::Locked if !fits(base, &kept.password) => return show(Latch::Stale),
        Standing::Empty => advise(),
        _ => {}
    }

    if let Ok(sealed) = fs::File::open(file()) {
        let _ = sealed.set_modified(SystemTime::now());
    }

    show(Latch::On);

    keyring::refresh();
}

fn is_older(one: &Path, other: &Path) -> bool {
    let changed = |path: &Path| fs::metadata(path).and_then(|data| data.modified()).ok();

    changed(one).zip(changed(other)).is_some_and(|(one, other)| one < other)
}

fn settled() -> Standing {
    const TRIES: u32 = 20;
    const STEP: Duration = Duration::from_millis(250);

    for _ in 0..TRIES {
        thread::sleep(STEP);

        let standing = keepass::standing();

        if standing != Standing::Locked {
            return standing;
        }
    }

    Standing::Locked
}

fn advise() {
    static TOLD: AtomicBool = AtomicBool::new(false);

    if TOLD.swap(true, Ordering::Relaxed) {
        return;
    }

    let title = t("KeePassXC will ask again", "KeePassXC спросит пароль ещё раз");

    let body = t(
        "The database is open, but no group in it is meant for programs. Choose one: Database, Database settings, Secret Service Integration",
        "База открыта, но в ней не выбрана группа для программ. Выберите её: База данных, Параметры базы данных, Интеграция Secret Service",
    );

    Note::new(title, body).symbol(icons::KEY).action("show", t("Open KeePassXC", "Открыть KeePassXC"), keyring::show).send();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_asks_until_a_password_is_kept() {
        assert!(!Latch::Off.is_on() && !Latch::Off.asks());
        assert!(Latch::On.is_on() && !Latch::On.asks());
        assert!([Latch::Asks, Latch::Checks, Latch::Wrong, Latch::Stale, Latch::Unsealed].iter().all(|latch| latch.is_on() && latch.asks()));
    }

    #[test]
    fn a_base_that_did_not_change_is_not_tried_again() {
        let folder = std::env::temp_dir().join(format!("amend4-latch-{}", std::process::id()));

        fs::create_dir_all(&folder).unwrap();

        let (base, sealed) = (folder.join("base"), folder.join("sealed"));

        fs::write(&base, "").unwrap();
        assert!(!is_older(&base, &sealed));

        fs::write(&sealed, "").unwrap();

        let set = |path: &Path, seconds: u64| fs::File::options().append(true).open(path).unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();

        set(&base, 100);
        set(&sealed, 200);
        assert!(is_older(&base, &sealed));

        set(&base, 300);
        assert!(!is_older(&base, &sealed));

        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[ignore = "seals with the keys of this computer"]
    fn what_is_sealed_comes_back() {
        let text = serde_json::to_string(&Kept { base: PathBuf::from("/a/моя база.kdbx"), password: String::from("se\"same\\ я") }).unwrap();

        let sealed = seal(&text).unwrap();

        assert!(!sealed.contains("same"));

        let kept = unseal(&sealed).unwrap();

        assert_eq!((kept.base.as_path(), kept.password.as_str()), (Path::new("/a/моя база.kdbx"), "se\"same\\ я"));
        assert!(unseal("nothing").is_none());
    }
}
