//! The login screen: the lock screen once more, in front of a session that greetd has yet to start.
//!
//! It runs as a user of its own and sees nothing of anybody's home. So the shell of whoever turned it
//! on lays a copy of the settings and of the wallpaper into a folder for it. `entrance.rs` does the
//! part of it that only root may do.

use std::any::TypeId;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use amane::{Lock, Service, Watch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::account::Account;
use super::held::shared;
use super::session::{self, Power};
use super::socket::{self, Sway};
use super::windows::{Compositor, compositor};
use super::{find, locking, niri, quote, root, scenery};
use crate::config::{Config, LockBack, Settings, write_atomically};
use crate::entrance::{self, Base, DONE, FOLDER, PROGRAMS, SHOWN};
use crate::paths;

const PROFILE: &str = "profile";
const PERSON: &str = "person.json";
const FACE: &str = "face.png";
const SESSIONS: &str = "/usr/share/wayland-sessions";

/// The folder with the copies, once this is the login screen.
static ACTIVE: OnceLock<PathBuf> = OnceLock::new();
/// The talk with greetd in which the password was right. The session has to be started in the same.
static STREAM: Mutex<Option<UnixStream>> = Mutex::new(None);

/// Somebody who can log in.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub login: String,
    pub name: String,
    pub session: String,
}

/// Something that can be started after logging in.
#[derive(Clone, PartialEq, Debug)]
pub struct Session {
    /// The name of its file.
    pub id: String,
    pub name: String,
    command: Vec<String>,
    desktops: String,
}

/// Who can log in here, whoever turned the login screen on comes first.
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

    /// Goes on to the next one who can log in.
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

        // the others have given none
        account.picture = is_first.then(face).flatten();
    }
}

/// The users that are people, from the lists of users and of shells.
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

/// Whether this is the login screen and not a session.
pub fn active() -> bool {
    ACTIVE.get().is_some()
}

/// Only greetd starts the login screen. Whether it did.
pub fn begin() -> bool {
    if std::env::var_os("GREETD_SOCK").is_none() || ACTIVE.set(Path::new(FOLDER).join(PROFILE)).is_err() {
        return false;
    }

    let mut settings = Settings::write();

    let (wallpaper, picture) = (settings.config.wallpaper.path.clone(), settings.config.lock.picture.clone());

    // the folder belongs to somebody who is not logged in here, so what lies there is not trusted
    settings.config = dressed(&settings.config, wallpaper, picture);

    settings.config.lock.power = session::can(Power::Off);

    true
}

pub fn face() -> Option<PathBuf> {
    ACTIVE.get().map(|folder| folder.join(FACE)).filter(|face| face.is_file())
}

pub fn person() -> Option<Person> {
    if active() { Greeting::read().person().cloned() } else { None }
}

/// Locks the screen, and starts the session once it is unlocked.
pub fn welcome() {
    thread::spawn(|| {
        const STEP: Duration = Duration::from_millis(40);
        const TRIES: usize = 50;

        // the compositor may not be ready for it yet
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

        // the lock opens first
        thread::sleep(Duration::from_millis(1200));

        match enter() {
            Ok(()) => mark(DONE),
            Err(error) => eprintln!("amend4: the session could not be started: {error}"),
        }

        crate::restart::end();
    });
}

/// The script around it looks for these files.
fn mark(name: &str) {
    let _ = fs::write(paths::home().join(name), "");
}

/// One request and its answer, each with its length in front.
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

/// Whether greetd lets this person in with this password.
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

    // only the first question is about the password, and there is no answer to a second one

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

    // greetd puts the words together and gives them to a shell
    let command: Vec<String> = started(&session.command, is_bare()).iter().map(|word| if is_simple(word) { word.clone() } else { quote(word) }).collect();

    let told = say(&mut stream, &json!({ "type": "start_session", "cmd": command, "env": environment }))?;

    if told["type"] == "success" { Ok(()) } else { Err(io::Error::other(told["description"].as_str().unwrap_or("no reason was given").to_string())) }
}

/// Whether nobody here prepares a session for programs, as systemd does.
fn is_bare() -> bool {
    !Path::new("/run/systemd/system").is_dir()
}

/// The command of a session, with what it takes to run where it has to look after itself.
fn started(command: &[String], is_bare: bool) -> Vec<String> {
    if !is_bare {
        return command.to_vec();
    }

    let mut words = vec![format!("{PROGRAMS}/session")];

    let is_niri = command.len() == 1 && Path::new(&command[0]).ends_with("niri-session");

    // it hands niri over to systemd or dinit, and ends when there is neither
    if is_niri && find("dinitctl").is_none() {
        words.extend(["niri", "--session"].map(String::from));
    } else {
        words.extend_from_slice(command);
    }

    words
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

/// Reads the file of a session, unless it is hidden or its program is missing.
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

/// The words of a command, without the places for files.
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

/// The session to log in to: the wanted one, or else the one that runs now.
pub fn own_session(wanted: &str, sessions: &[Session]) -> String {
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
    /// It is on, and made from another amend4 than the one that runs.
    Old,
    Missing(&'static str),
}

/// What the settings show about the login screen.
#[derive(Default)]
pub struct Entrance {
    pub state: State,
    pub busy: bool,
    pub told: String,
    pub sessions: Vec<Session>,
}

shared!(Entrance);

impl Service for Entrance {
    fn new() -> Self {
        Self { sessions: sessions(), ..Self::default() }
    }

    fn listen() {
        refresh();
    }
}

fn refresh() {
    let state = match () {
        () if entrance::stands() => if entrance::is_old() { State::Old } else { State::On },
        () => match entrance::missing() {
            Some(what) => State::Missing(what),
            None => State::Off,
        },
    };

    Entrance::write().state = state;
}

/// Turns the login screen on or off. On also makes it anew.
pub fn set(on: bool) {
    thread::spawn(move || {
        let mut entrance = Entrance::write();

        if entrance.busy {
            return;
        }

        entrance.busy = true;
        entrance.told.clear();

        drop(entrance);

        let told = if on { turn_on() } else { root::ask(&["entrance", "off"]) };

        if on && told.is_ok() {
            sync();
        }

        refresh();

        let mut entrance = Entrance::write();

        entrance.busy = false;
        entrance.told = told.err().unwrap_or_default();
    });
}

fn turn_on() -> Result<(), String> {
    let base = match compositor() {
        Compositor::Niri => Some(Base::Niri),
        Compositor::Hyprland => Some(Base::Hyprland),
        Compositor::Sway => Some(Base::Sway),
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => None,
    };

    let base = base.or_else(entrance::any_base).ok_or("niri / Hyprland / Sway")?;

    let keyboard = keyboard();
    let screens = screens();

    let words = [&["entrance", "on", base.name()], &keyboard.each_ref().map(String::as_str)[..], &screens.iter().map(String::as_str).collect::<Vec<_>>()].concat();

    root::ask(&words)
}

/// The layout, the variant and the options, as the settings of the compositor have them.
fn keyboard() -> [String; 3] {
    match compositor() {
        Compositor::Niri => niri::keyboard(),
        Compositor::Sway => xkb_of(socket::sway(Sway::Config)["config"].as_str().unwrap_or("")),
        Compositor::Hyprland => ["layout", "variant", "options"].map(|name| {
            let answer = socket::hyprland(&format!("getoption input:kb_{name}"));

            String::from(answer["str"].as_str().filter(|text| *text != "[[EMPTY]]").unwrap_or(""))
        }),
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => Default::default(),
    }
}

/// The same from the settings of Sway, where the last one counts.
fn xkb_of(settings: &str) -> [String; 3] {
    ["xkb_layout", "xkb_variant", "xkb_options"].map(|name| {
        let value = |line: &str| {
            let words: Vec<&str> = line.split_whitespace().take_while(|word| !word.starts_with('#')).collect();

            let place = words.iter().position(|word| *word == name)?;

            Some(words.get(place + 1)?.trim_matches(['"', '\'', ';']).to_string())
        };

        settings.lines().filter_map(value).last().unwrap_or_default()
    })
}

/// How the monitors stand, in the words `entrance.rs` reads.
fn screens() -> Vec<String> {
    match compositor() {
        Compositor::Niri => on_niri(&socket::niri("Outputs")),
        Compositor::Sway => on_sway(&socket::sway(Sway::Outputs)),
        Compositor::Hyprland => on_hyprland(&socket::hyprland("monitors all")),
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => Vec::new(),
    }
}

/// One of them, out of its name, its size with the rate, its place, its scale and how it is turned.
/// It is off where something of that is not known.
fn screen(name: &str, [width, height, rate]: [&Value; 3], [x, y, scale]: [&Value; 3], turned: Option<u64>) -> String {
    let known = || {
        let (width, height, rate) = (width.as_f64()?, height.as_f64()?, rate.as_f64()?);
        let (x, y, scale) = (x.as_f64()?, y.as_f64()?, scale.as_f64()?);

        Some(format!("{width}x{height}@{rate:.3},{x}x{y},{scale:.4},{}", turned?))
    };

    format!("{name},{}", known().unwrap_or_else(|| String::from("off")))
}

/// Quarters of a turn, and four more for a mirrored one. niri and Sway have different words for it.
fn turned(words: &Value) -> Option<u64> {
    let words = words.as_str()?.to_lowercase().replace(['-', '_'], "");

    let (mirrored, turn) = match words.strip_prefix("flipped") {
        Some(turn) => (4, turn),
        None => (0, words.as_str()),
    };

    Some(mirrored + match turn {
        "" | "normal" => 0,
        "90" => 1,
        "180" => 2,
        "270" => 3,
        _ => return None,
    })
}

fn on_niri(outputs: &Value) -> Vec<String> {
    let one = |(name, output): (&String, &Value)| {
        let mode = output["current_mode"].as_u64().map_or(&Value::Null, |at| &output["modes"][at as usize]);
        let logical = &output["logical"];

        let rate = thousandth(&mode["refresh_rate"]);

        screen(name, [&mode["width"], &mode["height"], &rate], [&logical["x"], &logical["y"], &logical["scale"]], turned(&logical["transform"]))
    };

    outputs.as_object().into_iter().flatten().map(one).collect()
}

fn on_sway(outputs: &Value) -> Vec<String> {
    let one = |output: &Value| {
        let (mode, rect) = (&output["current_mode"], &output["rect"]);

        // one that is off still has a mode
        let turned = turned(&output["transform"]).filter(|_| output["active"] == true);

        let rate = thousandth(&mode["refresh"]);

        Some(screen(output["name"].as_str()?, [&mode["width"], &mode["height"], &rate], [&rect["x"], &rect["y"], &output["scale"]], turned))
    };

    outputs.as_array().into_iter().flatten().filter_map(one).collect()
}

fn on_hyprland(monitors: &Value) -> Vec<String> {
    let one = |monitor: &Value| {
        let turned = monitor["transform"].as_u64().filter(|_| monitor["disabled"] != true);

        let part = |names: [&str; 3]| names.map(|name| &monitor[name]);

        Some(screen(monitor["name"].as_str()?, part(["width", "height", "refreshRate"]), part(["x", "y", "scale"]), turned))
    };

    monitors.as_array().into_iter().flatten().filter_map(one).collect()
}

fn thousandth(number: &Value) -> Value {
    number.as_f64().map_or(Value::Null, |number| json!(number / 1000.0))
}

/// Keeps the copies for the login screen up to date, where it is on.
pub fn serve() {
    thread::spawn(|| {
        const SETTLES: Duration = Duration::from_secs(2);
        /// It may have been turned on from a terminal.
        const AGAIN: Duration = Duration::from_secs(20);

        let news = Watch::new([TypeId::of::<Settings>(), TypeId::of::<Account>()]);

        let mut told = None;

        loop {
            let now = is_shared().then(|| (Settings::read().config.clone(), Account::read().clone()));

            if now.is_some() && now != told {
                sync();
            }

            told = now;

            news.wait(Some(AGAIN));

            thread::sleep(SETTLES);
        }
    });
}

/// Whether the folder for them is there and belongs to this user.
fn is_shared() -> bool {
    // SAFETY: only asks for a number
    let own = unsafe { libc::getuid() };

    Path::new(FOLDER).join(PROFILE).metadata().is_ok_and(|data| data.is_dir() && data.uid() == own)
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

    let person = Person { login: account.login.clone(), name: account.name.clone(), session: own_session(&config.lock.session, &sessions()) };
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

/// The settings as the login screen takes them: only how things look, nothing that runs a program or
/// tells about somebody, and no paths into a home.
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
        widgets: Vec::new(),
        ..plain
    };

    dressed.bar.layout = config.bar.layout;

    dressed.theme.hook.clear();
    dressed.theme.sync_apps = false;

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
    dressed.lock.finger = false;
    dressed.lock.session.clear();

    dressed.notifications.drives = false;
    dressed.file_window = false;

    dressed
}

/// Copies a picture there, under a name that changes with it, as the old one may still be shown. Empty
/// when there is no such picture.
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

        assert!(dressed.theme.hook.is_empty() && !dressed.theme.sync_apps && dressed.lock.power);
        assert!(!serde_json::to_string(&dressed).unwrap().contains("/home/me"));
        assert_eq!(dressed.wallpaper.path, "/w.png");
    }

    #[test]
    fn screens_are_told_as_they_stand() {
        let told = ["DP-1,2560x1440@179.998,0x-200,1.2500,1", "DVI-D-1,off"];

        let niri = json!({
            "DP-1": {
                "modes": [{ "width": 1920, "height": 1080, "refresh_rate": 60000 }, { "width": 2560, "height": 1440, "refresh_rate": 179998 }],
                "current_mode": 1,
                "logical": { "x": 0, "y": -200, "width": 1152, "height": 2048, "scale": 1.25, "transform": "90" },
            },
            "DVI-D-1": { "modes": [], "current_mode": null, "logical": null },
        });

        assert_eq!(on_niri(&niri), told);

        let mode = json!({ "width": 2560, "height": 1440, "refresh": 179998 });

        let sway = json!([
            { "name": "DP-1", "active": true, "current_mode": mode, "rect": { "x": 0, "y": -200 }, "scale": 1.25, "transform": "90" },
            { "name": "DVI-D-1", "active": false, "current_mode": mode, "rect": { "x": 0, "y": 0 }, "scale": 1.0, "transform": "normal" },
        ]);

        assert_eq!(on_sway(&sway), told);

        let hyprland = json!([
            { "name": "DP-1", "width": 2560, "height": 1440, "refreshRate": 179.998, "x": 0, "y": -200, "scale": 1.25, "transform": 1, "disabled": false },
            { "name": "DVI-D-1", "width": 0, "height": 0, "refreshRate": 60.0, "x": -1, "y": -1, "scale": 1, "transform": 0, "disabled": true },
        ]);

        assert_eq!(on_hyprland(&hyprland), told);

        assert_eq!(["Normal", "Flipped", "Flipped90", "flipped-270"].map(|word| turned(&json!(word))), [Some(0), Some(4), Some(5), Some(7)]);
    }

    #[test]
    fn the_keyboard_of_sway_is_read() {
        let settings = "input type:keyboard {\n    xkb_layout \"us,ru\" # both\n    xkb_options grp:alt_shift_toggle\n}\n# input * xkb_layout de\n";

        assert_eq!(xkb_of(settings), ["us,ru", "", "grp:alt_shift_toggle"]);
        assert_eq!(xkb_of("input * { xkb_layout \"us,ru\"; }"), ["us,ru", "", ""]);
    }

    #[test]
    fn a_session_looks_after_itself_without_systemd() {
        let words = |command: &[&str]| command.iter().map(|word| String::from(*word)).collect::<Vec<_>>();

        assert_eq!(started(&words(&["sway", "-d"]), false), ["sway", "-d"]);
        assert_eq!(started(&words(&["sway", "-d"]), true), ["/usr/local/lib/amend4/session", "sway", "-d"]);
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
