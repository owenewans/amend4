use std::any::TypeId;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use amane::{Lock, Service, Watch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::account::Account;
use super::held::shared;
use super::{find, locking, quote, scenery};
use crate::config::{Config, LockBack, Settings, UpdateSettings, write_atomically};
use crate::i18n::t;
use crate::paths;

pub const FOLDER: &str = "/var/lib/amend4-greeter";
pub const PROGRAMS: &str = "/usr/local/lib/amend4";
pub const UNIT: &str = "amend4-greeter.service";
pub const LINK: &str = "/etc/systemd/system/display-manager.service";

const PROFILE: &str = "profile";
const PERSON: &str = "person.json";
const FACE: &str = "face.png";
const SESSIONS: &str = "/usr/share/wayland-sessions";
const VERSION: &str = "version";

pub const SHOWN: &str = "shown";
pub const DONE: &str = "done";

static ACTIVE: OnceLock<PathBuf> = OnceLock::new();
static STREAM: Mutex<Option<UnixStream>> = Mutex::new(None);

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub login: String,
    pub name: String,
    pub session: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Session {
    pub id: String,
    pub name: String,
    command: Vec<String>,
    desktops: String,
}

#[derive(Default)]
pub struct Greeting {
    pub people: Vec<Person>,
    pub chosen: usize,
    pub session: String,
}

shared!(Greeting);

impl Service for Greeting {
    fn new() -> Self {
        let Some(folder) = ACTIVE.get() else {
            return Self::default();
        };

        let first: Person = fs::read_to_string(folder.join(PERSON)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();

        let known = people(&fs::read_to_string("/etc/passwd").unwrap_or_default(), &fs::read_to_string("/etc/shells").unwrap_or_default());

        let session = first.session.clone();

        let others = known.into_iter().filter(|person| person.login != first.login);

        let people = Some(first.clone()).filter(|first| !first.login.is_empty()).into_iter().chain(others).collect();

        Self { people, chosen: 0, session }
    }

    fn listen() {}
}

impl Greeting {
    pub fn person(&self) -> Option<&Person> {
        self.people.get(self.chosen)
    }

    pub fn next() {
        let mut greeting = Self::write();

        greeting.chosen = (greeting.chosen + 1) % greeting.people.len().max(1);

        let is_first = greeting.chosen == 0;
        let person = greeting.person().cloned();

        drop(greeting);

        let mut account = Account::write();

        if let Some(person) = person {
            (account.login, account.name) = (person.login, person.name);
        }

        account.picture = is_first.then(face).flatten();
    }
}

fn people(users: &str, shells: &str) -> Vec<Person> {
    let is_shell = |shell: &str| shells.lines().any(|known| known.trim() == shell);

    users
        .lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split(':').collect();

            let [login, _, number, _, about, _, shell] = parts[..] else {
                return None;
            };

            let number: u32 = number.parse().ok()?;

            ((1000..60_000).contains(&number) && is_shell(shell)).then(|| Person {
                login: String::from(login),
                name: String::from(about.split(',').next().unwrap_or("").trim()),
                session: String::new(),
            })
        })
        .collect()
}

pub fn active() -> bool {
    ACTIVE.get().is_some()
}

pub fn begin() -> bool {
    std::env::var_os("GREETD_SOCK").is_some() && ACTIVE.set(Path::new(FOLDER).join(PROFILE)).is_ok()
}

pub fn face() -> Option<PathBuf> {
    ACTIVE.get().map(|folder| folder.join(FACE)).filter(|face| face.is_file())
}

pub fn person() -> Option<Person> {
    if active() { Greeting::read().person().cloned() } else { None }
}

pub fn welcome() {
    thread::spawn(|| {
        const STEP: Duration = Duration::from_millis(40);
        const TRIES: usize = 50;

        for _ in 0..TRIES {
            locking::start(None);

            thread::sleep(Duration::from_millis(700));

            if Lock::active() && !Lock::take_refusal() {
                break;
            }
        }

        if Lock::active() {
            mark(SHOWN);
        }

        loop {
            let (accepted, unlocked) = {
                let lock = Lock::read();

                (lock.accepted().is_some(), lock.unlocked())
            };

            if accepted && unlocked {
                break;
            }

            thread::sleep(STEP);
        }

        thread::sleep(Duration::from_millis(1200));

        match enter() {
            Ok(()) => mark(DONE),
            Err(error) => eprintln!("amend4: the session could not be started: {error}"),
        }

        crate::restart::end();
    });
}

fn mark(name: &str) {
    let _ = fs::write(paths::home().join(name), "");
}

fn say(stream: &mut UnixStream, words: &Value) -> io::Result<Value> {
    let text = words.to_string();

    stream.write_all(&(text.len() as u32).to_ne_bytes())?;
    stream.write_all(text.as_bytes())?;

    let mut size = [0; 4];

    stream.read_exact(&mut size)?;

    let size = u32::from_ne_bytes(size) as usize;

    if size > 1 << 20 {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }

    let mut answer = vec![0; size];

    stream.read_exact(&mut answer)?;

    Ok(serde_json::from_slice(&answer)?)
}

fn connect() -> io::Result<UnixStream> {
    let path = std::env::var_os("GREETD_SOCK").ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;

    UnixStream::connect(path)
}

pub fn fits(password: &str) -> bool {
    let Some(login) = person().map(|person| person.login) else {
        return false;
    };

    let answered = connect().and_then(|mut stream| {
        let is_right = answer(&mut stream, &login, password)?;

        if is_right {
            *STREAM.lock().unwrap_or_else(PoisonError::into_inner) = Some(stream);
        }

        Ok(is_right)
    });

    answered.unwrap_or_else(|error| {
        eprintln!("amend4: greetd does not answer: {error}");

        false
    })
}

fn answer(stream: &mut UnixStream, login: &str, password: &str) -> io::Result<bool> {
    const QUESTIONS: usize = 12;

    let mut told = say(stream, &json!({ "type": "create_session", "username": login }))?;

    let mut is_typed = false;

    for _ in 0..QUESTIONS {
        match told["type"].as_str() {
            Some("success") => return Ok(true),
            Some("auth_message") => {
                let asks = matches!(told["auth_message_type"].as_str(), Some("secret" | "visible"));

                if asks && is_typed {
                    break;
                }

                is_typed |= asks;

                let response = asks.then_some(password);

                told = say(stream, &json!({ "type": "post_auth_message_response", "response": response }))?;
            }
            _ => break,
        }
    }

    let _ = say(stream, &json!({ "type": "cancel_session" }));

    Ok(false)
}

fn enter() -> io::Result<()> {
    let wanted = Greeting::read().session.clone();

    let sessions = sessions();

    let session = sessions
        .iter()
        .find(|session| session.id == wanted)
        .or_else(|| sessions.first())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "there are no sessions"))?;

    let environment = [
        String::from("XDG_SESSION_TYPE=wayland"),
        format!("XDG_SESSION_DESKTOP={}", session.id),
        format!("DESKTOP_SESSION={}", session.id),
        format!("XDG_CURRENT_DESKTOP={}", session.desktops),
    ];

    let mut stream = STREAM.lock().unwrap_or_else(PoisonError::into_inner).take().map_or_else(connect, Ok)?;

    let command: Vec<String> = session.command.iter().map(|word| if is_simple(word) { word.clone() } else { quote(word) }).collect();

    let told = say(&mut stream, &json!({ "type": "start_session", "cmd": command, "env": environment }))?;

    if told["type"] == "success" { Ok(()) } else { Err(io::Error::other(told["description"].as_str().unwrap_or("no reason was given").to_string())) }
}

pub fn sessions() -> Vec<Session> {
    let mut list: Vec<Session> = fs::read_dir(SESSIONS)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();

            let id = path.file_name()?.to_str()?.strip_suffix(".desktop")?.to_string();

            session(id, &fs::read_to_string(&path).ok()?)
        })
        .collect();

    list.sort_by(|one, other| one.id.cmp(&other.id));

    list
}

fn session(id: String, text: &str) -> Option<Session> {
    let entries: HashMap<&str, &str> = text
        .lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
        .collect();

    let is_hidden = ["Hidden", "NoDisplay"].iter().any(|name| entries.get(name) == Some(&"true"));
    let is_missing = entries.get("TryExec").is_some_and(|program| !Path::new(program).is_file() && find(program).is_none());

    if is_hidden || is_missing {
        return None;
    }

    let command = split(entries.get("Exec")?);

    if command.is_empty() {
        return None;
    }

    let desktops = entries.get("DesktopNames").map_or_else(|| id.clone(), |names| names.trim_end_matches(';').replace(';', ":"));

    Some(Session { name: String::from(*entries.get("Name").unwrap_or(&id.as_str())), command, desktops, id })
}

fn split(command: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut signs = command.chars();
    let mut quoted = false;

    while let Some(sign) = signs.next() {
        match sign {
            '"' => quoted = !quoted,
            '\\' if quoted => words.last_mut().into_iter().for_each(|word| word.extend(signs.next())),
            ' ' if !quoted => words.push(String::new()),
            sign => words.last_mut().into_iter().for_each(|word| word.push(sign)),
        }
    }

    words.retain(|word| !word.is_empty() && !(word.len() == 2 && word.starts_with('%')));

    words
}

fn is_simple(word: &str) -> bool {
    word.chars().all(|sign| sign.is_ascii_alphanumeric() || "/._-+=:,@%".contains(sign))
}

pub fn own_session(wanted: &str) -> String {
    let sessions = sessions();

    if sessions.iter().any(|session| session.id == wanted) {
        return String::from(wanted);
    }

    let now = std::env::var("DESKTOP_SESSION").unwrap_or_default();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();

    let is_managed = std::env::var_os("UWSM_WAIT_VARNAMES").is_some() || std::env::var_os("UWSM_FINALIZE_VARNAMES").is_some();

    sessions
        .iter()
        .max_by_key(|session| {
            let fits = session.desktops.to_lowercase() == desktop;

            (session.id == now && !now.is_empty(), fits, session.id.contains("uwsm") == is_managed)
        })
        .map_or_else(String::new, |session| session.id.clone())
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum State {
    #[default]
    Off,
    On,
    Old,
    Missing(&'static str),
}

#[derive(Default)]
pub struct Entrance {
    pub state: State,
    pub busy: bool,
    pub told: String,
    pub sessions: Vec<(String, String)>,
}

shared!(Entrance);

impl Service for Entrance {
    fn new() -> Self {
        let sessions = sessions().into_iter().map(|session| (session.id, session.name)).collect();

        Self { state: state(), sessions, ..Self::default() }
    }

    fn listen() {}
}

fn state() -> State {
    let is_ours = fs::read_link(LINK).is_ok_and(|unit| unit.ends_with(UNIT));

    if is_ours {
        let kept = fs::read_to_string(Path::new(PROGRAMS).join(VERSION)).unwrap_or_default();

        return if kept.trim() == super::updates::version() { State::On } else { State::Old };
    }

    match () {
        () if !Path::new("/run/systemd/system").is_dir() => State::Missing("systemd"),
        () if find("greetd").is_none() => State::Missing("greetd"),
        () if find("Hyprland").is_none() => State::Missing("hyprland"),
        () if find("pkexec").is_none() => State::Missing("polkit"),
        () => State::Off,
    }
}

pub fn set(on: bool) {
    thread::spawn(move || {
        let mut entrance = Entrance::write();

        if entrance.busy {
            return;
        }

        entrance.busy = true;
        entrance.told.clear();

        drop(entrance);

        let option = |name: &str| {
            let output = Command::new("hyprctl").args(["-j", "getoption", name]).stdin(Stdio::null()).output().ok()?;

            Some(String::from(serde_json::from_slice::<Value>(&output.stdout).ok()?["str"].as_str()?))
        };

        let layout = |name: &str| option(&format!("input:{name}")).filter(|text| !text.is_empty() && text != "[[EMPTY]]").unwrap_or_default();

        let mut command = Command::new("pkexec");

        command.arg(crate::restart::program()).arg("entrance").arg(if on { "on" } else { "off" });

        if on {
            command.args([layout("kb_layout"), layout("kb_variant"), layout("kb_options")]).args(screens());
        }

        let answer = command.stdin(Stdio::null()).output();

        let told = match answer {
            Ok(output) if output.status.success() => String::new(),
            Ok(output) if matches!(output.status.code(), Some(126 | 127)) => String::from(t("Not allowed", "Не разрешено")),
            Ok(output) => String::from_utf8_lossy(&output.stderr).lines().last().unwrap_or("").trim_start_matches("amend4: ").to_string(),
            Err(error) => error.to_string(),
        };

        if on && told.is_empty() {
            sync();
        }

        let mut entrance = Entrance::write();

        entrance.state = state();
        entrance.busy = false;
        entrance.told = told;
    });
}

fn screens() -> Vec<String> {
    let output = Command::new("hyprctl").args(["-j", "monitors", "all"]).stdin(Stdio::null()).output();

    output.ok().and_then(|output| serde_json::from_slice(&output.stdout).ok()).map_or_else(Vec::new, |known| arranged(&known))
}

fn arranged(monitors: &Value) -> Vec<String> {
    let screen = |monitor: &Value| {
        let name = monitor["name"].as_str()?;

        if monitor["disabled"] == true {
            return Some(format!("{name},off"));
        }

        let number = |what: &str| monitor[what].as_f64();

        let (width, height, rate) = (number("width")?, number("height")?, number("refreshRate")?);
        let (x, y, scale, turned) = (number("x")?, number("y")?, number("scale")?, number("transform")?);

        Some(format!("{name},{width}x{height}@{rate:.3},{x}x{y},{scale:.4},{turned}"))
    };

    monitors.as_array().into_iter().flatten().filter_map(screen).collect()
}

pub fn serve() {
    thread::spawn(|| {
        const SETTLES: Duration = Duration::from_secs(2);

        let news = Watch::new([TypeId::of::<Settings>(), TypeId::of::<Account>()]);

        loop {
            if is_shared() {
                sync();
            }

            news.wait(None);

            thread::sleep(SETTLES);
        }
    });
}

fn is_shared() -> bool {
    Path::new(FOLDER).join(PROFILE).metadata().is_ok_and(|data| data.is_dir() && data.uid() == unsafe { libc::getuid() })
}

fn sync() {
    let folder = Path::new(FOLDER).join(PROFILE);

    if let Err(error) = share(&folder) {
        eprintln!("amend4: the login screen could not be told about the settings: {error}");
    }
}

fn share(folder: &Path) -> io::Result<()> {
    let config = Settings::read().config.clone();

    let account = Account::read();

    let person = Person { login: account.login.clone(), name: account.name.clone(), session: own_session(&config.lock.session) };
    let face = account.picture.clone();

    drop(account);

    let file = folder.join("amend4/config.json");

    let wallpaper = copied(&scenery::take_still(&paths::expand(&config.wallpaper.path)), folder, "wallpaper")?;

    let picture = if config.lock.back == LockBack::Picture && !config.lock.picture.trim().is_empty() {
        copied(&scenery::take_still(&paths::expand(&config.lock.picture)), folder, "picture")?
    } else {
        String::new()
    };

    write(&file, &serde_json::to_string_pretty(&dressed(&config, wallpaper, picture))?)?;
    write(&folder.join(PERSON), &serde_json::to_string(&person)?)?;

    match face {
        Some(face) => put(&face, &folder.join(FACE)),
        None => match fs::remove_file(folder.join(FACE)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    }
}

fn dressed(config: &Config, wallpaper: String, picture: String) -> Config {
    let plain = Config::default();

    let mut dressed = Config {
        language: config.language,
        scale: config.scale,
        motion: config.motion,
        pace: config.pace,
        clock: config.clock.clone(),
        lock: config.lock.clone(),
        clock_24h: config.clock_24h,
        monday_first: config.monday_first,
        surface: config.surface.clone(),
        theme: config.theme.clone(),
        wallpaper: config.wallpaper.clone(),
        updates: UpdateSettings::default(),
        widgets: Vec::new(),
        ..plain
    };

    dressed.bar.layout = config.bar.layout;

    dressed.theme.hook.clear();
    dressed.theme.sync_apps = false;
    dressed.theme.dolphin = false;
    dressed.theme.qt = false;
    dressed.theme.gtk = false;
    dressed.theme.icons = false;
    dressed.theme.prism = false;
    dressed.theme.thunderbird = false;

    dressed.wallpaper.path = wallpaper;
    dressed.wallpaper.folder.clear();
    dressed.wallpaper.favourites.clear();
    dressed.wallpaper.rotate = 0;
    dressed.wallpaper.draw = true;

    dressed.lock.picture = picture;
    dressed.lock.weather = false;
    dressed.lock.player = false;
    dressed.lock.notifications = false;
    dressed.lock.power = true;
    dressed.lock.after = 0;
    dressed.lock.session.clear();

    dressed.polkit.agent = false;

    dressed
}

fn copied(from: &Path, folder: &Path, name: &str) -> io::Result<String> {
    if !from.is_file() {
        return Ok(String::new());
    }

    let ending = from.extension().map(|ending| ending.to_string_lossy().to_lowercase()).filter(|ending| ending.chars().all(char::is_alphanumeric));

    let data = from.metadata()?;

    let to = folder.join(format!("{name}-{:x}.{}", data.mtime() as u64 ^ (data.len() << 20), ending.unwrap_or_else(|| String::from("png"))));

    put(from, &to)?;

    for old in fs::read_dir(folder)?.flatten() {
        if old.file_name().to_string_lossy().starts_with(&format!("{name}-")) && old.path() != to {
            fs::remove_file(old.path())?;
        }
    }

    Ok(to.to_string_lossy().into_owned())
}

fn put(from: &Path, to: &Path) -> io::Result<()> {
    let same = from.metadata()?.len() == to.metadata().map_or(u64::MAX, |data| data.len()) && fs::read(from)? == fs::read(to)?;

    if same {
        return Ok(());
    }

    let part = to.with_extension("part");

    fs::copy(from, &part)?;
    fs::set_permissions(&part, fs::Permissions::from_mode(0o644))?;
    fs::rename(&part, to)
}

fn write(file: &Path, text: &str) -> io::Result<()> {
    if fs::read_to_string(file).is_ok_and(|known| known == text) {
        return Ok(());
    }

    write_atomically(file, text)?;

    fs::set_permissions(file, fs::Permissions::from_mode(0o644))
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn sessions_are_read() {
        let text = "[Desktop Entry]\nName=Hyprland\nExec=/usr/bin/start-hyprland --path \"/a b\" %U\nDesktopNames=Hyprland;wlroots;\n[Other]\nExec=no\n";

        let known = session(String::from("hyprland"), text).unwrap();

        assert_eq!(known.command, ["/usr/bin/start-hyprland", "--path", "/a b"]);
        assert_eq!((known.name.as_str(), known.desktops.as_str()), ("Hyprland", "Hyprland:wlroots"));

        assert_eq!(session(String::from("x"), "[Desktop Entry]\nName=X\nExec=x\nHidden=true\n"), None);
        assert_eq!(session(String::from("x"), "[Desktop Entry]\nName=X\nExec=x\nTryExec=/not/there\n"), None);
        assert_eq!(session(String::from("x"), "[Desktop Entry]\nName=X\n"), None);
    }

    #[test]
    fn only_people_can_log_in() {
        let users = "root:x:0:0::/root:/usr/bin/bash\nme:x:1000:1000:Me Myself,,:/home/me:/usr/bin/fish\ndaemon:x:1001:1001::/:/usr/bin/nologin\nnobody:x:65534:65534::/:/usr/bin/bash\n";

        let found = people(users, "/usr/bin/bash\n/usr/bin/fish\n");

        assert_eq!(found, [Person { login: String::from("me"), name: String::from("Me Myself"), session: String::new() }]);
    }

    fn greetd(answers: Vec<Value>) -> (PathBuf, thread::JoinHandle<Vec<Value>>) {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let path = std::env::temp_dir().join(format!("amend4-greetd-{}-{count}", std::process::id()));

        let listener = UnixListener::bind(&path).unwrap();

        let thread = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();

            answers
                .into_iter()
                .map(|answer| {
                    let mut size = [0; 4];

                    stream.read_exact(&mut size).unwrap();

                    let mut heard = vec![0; u32::from_ne_bytes(size) as usize];

                    stream.read_exact(&mut heard).unwrap();

                    let text = answer.to_string();

                    stream.write_all(&(text.len() as u32).to_ne_bytes()).unwrap();
                    stream.write_all(text.as_bytes()).unwrap();

                    serde_json::from_slice(&heard).unwrap()
                })
                .collect()
        });

        (path, thread)
    }

    #[test]
    fn greetd_decides_about_the_password() {
        let asks = |kind: &str| json!({ "type": "auth_message", "auth_message_type": kind, "auth_message": "Password:" });

        let (path, heard) = greetd(vec![asks("info"), asks("secret"), json!({ "type": "success" })]);

        assert!(answer(&mut UnixStream::connect(&path).unwrap(), "me", "open sesame").unwrap());

        let heard = heard.join().unwrap();

        assert_eq!(heard[0], json!({ "type": "create_session", "username": "me" }));
        assert_eq!(heard[1]["response"], Value::Null);
        assert_eq!(heard[2]["response"], "open sesame");

        fs::remove_file(path).unwrap();

        let wrong = json!({ "type": "error", "error_type": "auth_error", "description": "no" });

        let (path, heard) = greetd(vec![asks("secret"), wrong, json!({ "type": "success" })]);

        assert!(!answer(&mut UnixStream::connect(&path).unwrap(), "me", "open").unwrap());
        assert_eq!(heard.join().unwrap()[2]["type"], "cancel_session");

        fs::remove_file(path).unwrap();

        let (path, heard) = greetd(vec![asks("secret"), asks("secret"), json!({ "type": "success" })]);

        assert!(!answer(&mut UnixStream::connect(&path).unwrap(), "me", "open").unwrap());
        assert_eq!(heard.join().unwrap()[2]["type"], "cancel_session");

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_login_screen_runs_nothing_of_the_user() {
        let mut config = Config::default();

        config.theme.hook = String::from("rm -rf /");
        config.theme.sync_apps = true;
        config.lock.power = false;
        config.lock.picture = String::from("/home/me/private.png");
        config.wallpaper.favourites = vec![String::from("/home/me/other.png")];

        let dressed = dressed(&config, String::from("/w.png"), String::new());

        assert!(dressed.theme.hook.is_empty() && !dressed.theme.sync_apps && !dressed.polkit.agent && dressed.lock.power);
        assert!(!serde_json::to_string(&dressed).unwrap().contains("/home/me"));
        assert_eq!(dressed.wallpaper.path, "/w.png");
    }

    #[test]
    fn screens_are_told_as_they_stand() {
        let monitors = json!([
            { "name": "DVI-D-1", "width": 0, "height": 0, "refreshRate": 60.0, "x": -1, "y": -1, "scale": 1, "transform": 0, "disabled": true },
            { "name": "DP-1", "width": 2560, "height": 1440, "refreshRate": 179.998, "x": 0, "y": -200, "scale": 1.25, "transform": 1, "disabled": false },
        ]);

        assert_eq!(arranged(&monitors), ["DVI-D-1,off", "DP-1,2560x1440@179.998,0x-200,1.2500,1"]);
    }

    #[test]
    fn pictures_are_copied_once() {
        let folder = std::env::temp_dir().join(format!("amend4-share-{}", std::process::id()));

        fs::create_dir_all(&folder).unwrap();

        let from = folder.join("from.PNG");

        fs::write(&from, "one").unwrap();

        let first = copied(&from, &folder, "wallpaper").unwrap();

        assert_eq!(copied(&from, &folder, "wallpaper").unwrap(), first);

        fs::write(&from, "another").unwrap();

        let second = copied(&from, &folder, "wallpaper").unwrap();

        assert_ne!(first, second);
        assert!(!Path::new(&first).exists() && second.ends_with(".png"));
        assert_eq!(copied(Path::new("/not/there"), &folder, "wallpaper").unwrap(), "");

        fs::remove_dir_all(folder).unwrap();
    }
}
