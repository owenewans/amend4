use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;

use super::held::shared;
use super::{find, ini, keepass, quote};
use crate::config::{write_atomically, write_privately};
use crate::i18n::t;
use crate::paths;

const SERVICE: &str = "dbus-1/services/org.freedesktop.secrets.service";
const MARK: &str = "# written by amend4";

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum State {
    #[default]
    Nobody,
    Missing,
    Other,
    Sleeping,
    Hidden,
    Locked,
    Open,
}

#[derive(Default)]
pub struct Keyring {
    pub state: State,
    pub on: bool,
    pub busy: bool,
    pub told: String,
}

shared!(Keyring);

impl Service for Keyring {
    fn new() -> Self {
        Self { on: is_on(), ..Self::default() }
    }

    fn listen() {
        refresh();
    }
}

impl Keyring {
    pub fn about(&self) -> &str {
        match () {
            () if self.busy => t("One moment", "Секунду"),
            () if !self.told.is_empty() => &self.told,
            () => match self.state {
                State::Nobody => t("Programs have nowhere to keep passwords now", "Сейчас программам негде хранить пароли"),
                State::Missing => t("It takes the package keepassxc", "Нужен пакет keepassxc"),
                State::Other => t("Another keyring is running, KeePassXC cannot take its place", "Уже работает другое хранилище, KeePassXC его не заменит"),
                State::Sleeping => t("KeePassXC starts when a password is needed", "KeePassXC запустится, когда понадобится пароль"),
                State::Hidden => t("Choose in KeePassXC what programs may see", "Выберите в KeePassXC, что видно программам"),
                State::Locked => t("Works, the database is locked", "Работает, база заблокирована"),
                State::Open => t("Works, the database is open", "Работает, база открыта"),
            },
        }
    }
}

fn service() -> PathBuf {
    paths::data(SERVICE)
}

fn is_on() -> bool {
    fs::read_to_string(service()).is_ok_and(|text| text.starts_with(MARK))
}

fn state() -> State {
    match keepass::standing() {
        keepass::Standing::Nobody if find("keepassxc").is_none() => State::Missing,
        keepass::Standing::Nobody if is_on() => State::Sleeping,
        keepass::Standing::Nobody => State::Nobody,
        keepass::Standing::Other => State::Other,
        keepass::Standing::Empty => State::Hidden,
        keepass::Standing::Locked => State::Locked,
        keepass::Standing::Open => State::Open,
    }
}

pub fn refresh() {
    thread::spawn(|| {
        let (state, on) = (state(), is_on());

        let mut keyring = Keyring::write();

        (keyring.state, keyring.on) = (state, on);
    });
}

fn watch() {
    const STEP: Duration = Duration::from_secs(2);
    const LONG: Duration = Duration::from_secs(300);

    let begun = Instant::now();

    while begun.elapsed() < LONG {
        thread::sleep(STEP);

        let state = state();

        Keyring::write().state = state;

        if state == State::Open {
            break;
        }
    }
}

pub fn set(on: bool) {
    thread::spawn(move || {
        {
            let mut keyring = Keyring::write();

            if std::mem::replace(&mut keyring.busy, true) {
                return;
            }

            keyring.told.clear();
        }

        let done = if on { turn_on() } else { turn_off() };

        let (state, is_on) = (state(), is_on());

        {
            let mut keyring = Keyring::write();

            keyring.busy = false;
            keyring.told = done.err().unwrap_or_default();
            (keyring.state, keyring.on) = (state, is_on);
        }

        if on {
            watch();
        }
    });
}

pub fn show() {
    thread::spawn(|| {
        let base = database().map_or_else(String::new, |file| quote(&file.to_string_lossy()));

        super::start(&format!("keepassxc {base}"));

        watch();
    });
}

fn turn_on() -> Result<(), String> {
    let program = find("keepassxc").ok_or_else(|| String::from(t("It takes the package keepassxc", "Нужен пакет keepassxc")))?;

    if keepass::standing() == keepass::Standing::Other {
        return Err(String::new());
    }

    let say = |error: io::Error| error.to_string();

    let file = paths::settings("keepassxc/keepassxc.ini");
    let known = fs::read_to_string(&file).unwrap_or_default();

    let was_on = ini::get(&known, "FdoSecrets", "Enabled").as_deref() == Some("true");

    write_privately(&file, &enabled(&known)).map_err(say)?;
    write_atomically(&service(), &unit(&program, database().as_deref())).map_err(say)?;

    let _ = Command::new("busctl")
        .args(["--user", "call", "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ReloadConfig"])
        .stdout(Stdio::null())
        .status();

    if !was_on && keepass::is_running() {
        return Err(String::from(t("Restart KeePassXC for it", "Перезапустите KeePassXC, чтобы заработало")));
    }

    keepass::wake();

    Ok(())
}

fn turn_off() -> Result<(), String> {
    if is_on() {
        fs::remove_file(service()).map_err(|error| error.to_string())?;
    }

    let file = paths::settings("keepassxc/keepassxc.ini");
    let known = fs::read_to_string(&file).unwrap_or_default();

    if ini::get(&known, "FdoSecrets", "Enabled").as_deref() == Some("true") {
        write_privately(&file, &ini::with(&known, "FdoSecrets", "Enabled", Some("false"))).map_err(|error| error.to_string())?;
    }

    Ok(())
}

fn enabled(text: &str) -> String {
    let text = ini::with(text, "FdoSecrets", "Enabled", Some("true"));

    if ini::get(&text, "GUI", "ShowTrayIcon").is_some() { text } else { ini::with(&text, "GUI", "ShowTrayIcon", Some("true")) }
}

fn unit(program: &Path, database: Option<&Path>) -> String {
    let database = database.map_or_else(String::new, |file| format!(" {}", quote(&file.to_string_lossy())));

    format!("{MARK}\n[D-BUS Service]\nName=org.freedesktop.secrets\nExec=/usr/bin/env QT_QPA_PLATFORMTHEME=gtk3 {} --minimized{database}\n", program.display())
}

fn database() -> Option<PathBuf> {
    let known = fs::read_to_string(paths::cache("").parent()?.join("keepassxc/keepassxc.ini")).unwrap_or_default();

    let last = ["LastActiveDatabase", "LastOpenedDatabases", "LastDatabases"]
        .iter()
        .filter_map(|key| ini::get(&known, "General", key))
        .find_map(|value| value.split(", ").map(|path| PathBuf::from(path.trim_matches('"'))).find(|path| path.is_file()));

    last.or_else(|| {
        let mut found = bases(&[paths::home(), paths::home().join("Documents")]);

        if found.len() == 1 { found.pop() } else { None }
    })
}

fn bases(folders: &[PathBuf]) -> Vec<PathBuf> {
    folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("kdbx")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bus_can_start_it() {
        let unit = unit(Path::new("/usr/bin/keepassxc"), Some(Path::new("/home/me/My passwords.kdbx")));

        assert!(unit.starts_with(MARK));
        assert!(unit.ends_with("gtk3 /usr/bin/keepassxc --minimized '/home/me/My passwords.kdbx'\n"));
    }

    #[test]
    fn the_settings_of_keepassxc_stay() {
        let text = enabled("[General]\nConfigVersion=2\n\n[GUI]\nCompactMode=true\n");

        assert_eq!(text, "[General]\nConfigVersion=2\n\n[GUI]\nCompactMode=true\nShowTrayIcon=true\n\n[FdoSecrets]\nEnabled=true\n");
        assert_eq!(enabled(&text), text);
        assert!(enabled("[GUI]\nShowTrayIcon=false\n").contains("ShowTrayIcon=false"));
    }
}
