//! How programs get to show the screen: the part of xdg-desktop-portal that asks the user and gets
//! the pictures. niri makes those itself, and hands them out the way GNOME does.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use std::{env, fs};

use serde_json::{Value as Json, json};
use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, MessageIterator};
use zbus::fdo::RequestNameFlags;
use zbus::message::{Header, Type};
use zbus::zvariant::{DynamicType, ObjectPath, OwnedObjectPath, OwnedValue, Structure, Value};
use zbus::{Message, names::BusName};

use super::chooser::{self, Choice, Filter, Task, Wish};
use super::share::{self, Ask, Source};
use super::windows::{Compositor, Window, Windows, compositor, text};
use super::socket::{self, Sway};
use super::{quote, sharing};
use crate::config::{Mode, Settings};
use crate::paths;

pub const NAME: &str = "org.freedesktop.impl.portal.desktop.amend4";

/// Where the backends of the portal are looked for.
const PATH: &str = "/org/freedesktop/portal/desktop";

const CAST: &str = "org.freedesktop.impl.portal.ScreenCast";
const SETTINGS: &str = "org.freedesktop.impl.portal.Settings";
pub const FILES: &str = "org.freedesktop.impl.portal.FileChooser";
const SESSION: &str = "org.freedesktop.impl.portal.Session";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// Our own, for the backends that run a command to ask.
const PICK: &str = "org.amend4.Share";

pub const MUTTER: &str = "org.gnome.Mutter.ScreenCast";
const MUTTER_PATH: &str = "/org/gnome/Mutter/ScreenCast";
const MUTTER_SESSION: &str = "org.gnome.Mutter.ScreenCast.Session";
const MUTTER_STREAM: &str = "org.gnome.Mutter.ScreenCast.Stream";

const MONITORS: u32 = 1;
const WINDOWS: u32 = 2;

/// How a request can end.
const DONE: u32 = 0;
const CANCELLED: u32 = 1;
const FAILED: u32 = 2;

type Options = HashMap<String, OwnedValue>;
type Results = HashMap<&'static str, Value<'static>>;

/// What a program has said it wants before it asks to begin.
#[derive(Clone, Default)]
struct Wanted {
    types: u32,
    several: bool,
    cursor: u32,
    /// How long it may keep the choice, as the portal counts it.
    persist: u32,
    /// What it was given the last time.
    kept: Option<String>,
}

#[derive(Default)]
struct Session {
    /// Who has opened it, by the name on the bus.
    owner: String,
    wanted: Wanted,
    /// What niri knows it by, once something is shown.
    cast: Option<String>,
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, Session>,
    /// Who waits for the user, by request, and whether that is over.
    waiting: HashMap<String, (String, bool)>,
    /// The streams that were asked for, and their numbers as soon as they are there.
    streams: HashMap<String, Option<u32>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static NEWS: Condvar = Condvar::new();

/// Light or dark and the accent, for GTK, Qt and browsers.
const APPEARANCE: &str = "org.freedesktop.appearance";

/// Where the ones who asked for the appearance hear of a change.
static BUS: OnceLock<Connection> = OnceLock::new();

fn change<T>(act: impl FnOnce(&mut State) -> T) -> T {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);

    let result = act(state.get_or_insert_default());

    NEWS.notify_all();

    result
}

pub fn serve() {
    std::thread::spawn(|| {
        if let Err(error) = listen() {
            eprintln!("amend4: programs cannot ask for the screen: {error}");
        }
    });
}

fn listen() -> zbus::Result<()> {
    let connection = Builder::session()?.method_timeout(Duration::from_secs(10)).build()?;

    let messages = MessageIterator::from(&connection);

    let bus = DBusProxy::new(&connection)?;

    for rule in [
        format!("type='signal',interface='{MUTTER_SESSION}',member='Closed'"),
        format!("type='signal',interface='{MUTTER_STREAM}',member='PipeWireStreamAdded'"),
        String::from("type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg2=''"),
    ] {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }

    // the shell before this one may still hold it for a moment
    connection.request_name_with_flags(NAME, RequestNameFlags::ReplaceExisting | RequestNameFlags::AllowReplacement)?;

    let _ = BUS.set(connection.clone());

    {
        let connection = connection.clone();

        std::thread::spawn(move || {
            sharing::look_after(&connection);
            sharing::look_after_files(&connection);
        });
    }

    for message in messages {
        let Ok(message) = message else {
            continue;
        };

        match message.message_type() {
            Type::MethodCall => called(&connection, &message),
            Type::Signal => heard(&connection, &message),
            _ => {}
        }
    }

    Ok(())
}

fn called(connection: &Connection, message: &Message) {
    let header = message.header();

    // the bus has asked for this name itself, so all of it is about us
    let interface = header.interface().map_or("", |name| name.as_str());
    let method = header.member().map_or("", |name| name.as_str());
    let path = header.path().map_or("", |path| path.as_str());
    let sender = header.sender().map(ToString::to_string).unwrap_or_default();

    let body = message.body();

    match (interface, method) {
        (CAST, "CreateSession") => {
            if let Ok((_, session, _, _)) = body.deserialize::<(ObjectPath, ObjectPath, &str, Options)>() {
                change(|state| state.sessions.insert(session.to_string(), Session { owner: sender, ..Session::default() }));

                return answer(connection, &header, (DONE, Results::new()));
            }
        }
        (CAST, "SelectSources") => {
            if let Ok((_, session, _, options)) = body.deserialize::<(ObjectPath, ObjectPath, &str, Options)>() {
                let known = change(|state| {
                    let session = state.sessions.get_mut(session.as_str());

                    session.map(|session| session.wanted = wanted(&options)).is_some()
                });

                return answer(connection, &header, (if known { DONE } else { FAILED }, Results::new()));
            }
        }
        (CAST, "Start") => {
            if let Ok((request, session, app, _, _)) = body.deserialize::<(ObjectPath, ObjectPath, &str, &str, Options)>() {
                let (request, session, app) = (request.to_string(), session.to_string(), String::from(app));
                let (connection, message) = (connection.clone(), message.clone());

                // the user takes as long as they like
                std::thread::spawn(move || {
                    change(|state| state.waiting.insert(request.clone(), (sender, false)));

                    let results = start(&connection, &request, &session, &app);

                    change(|state| state.waiting.remove(&request));

                    answer(&connection, &message.header(), results);
                });

                return;
            }
        }
        (SETTINGS, "ReadAll") => {
            if let Ok(names) = body.deserialize::<Vec<String>>() {
                let all: HashMap<&str, Results> = asked_for(&names).then(|| (APPEARANCE, appearance())).into_iter().collect();

                return answer(connection, &header, (all,));
            }
        }
        (SETTINGS, "Read") => {
            if let Ok((APPEARANCE, key)) = body.deserialize::<(&str, &str)>()
                && let Some(value) = appearance().remove(key)
            {
                return answer(connection, &header, (value,));
            }
        }
        (FILES, "OpenFile" | "SaveFile" | "SaveFiles") => {
            if let Ok((request, app, _, title, options)) = body.deserialize::<(ObjectPath, &str, &str, &str, Options)>() {
                let (request, app) = (request.to_string(), String::from(app));
                let wish = wish(method, title, &options);
                let (connection, message) = (connection.clone(), message.clone());

                std::thread::spawn(move || {
                    change(|state| state.waiting.insert(request.clone(), (sender, false)));

                    let process = process_of(&connection, &request);
                    let wish = Wish { app: who(process, &app), root: process.and_then(root_of).unwrap_or(wish.root), ..wish };

                    let results = match chooser::ask(wish, || over(&request)) {
                        Some(answer) => (DONE, chosen(answer)),
                        None => (CANCELLED, Results::new()),
                    };

                    change(|state| state.waiting.remove(&request));

                    answer(&connection, &message.header(), results);
                });

                return;
            }
        }
        (SESSION, "Close") => {
            let cast = change(|state| state.sessions.remove(path)).and_then(|session| session.cast);

            stop(connection, cast);

            return answer(connection, &header, ());
        }
        (REQUEST, "Close") => {
            change(|state| state.waiting.get_mut(path).map(|(_, over)| *over = true));

            return answer(connection, &header, ());
        }
        (PROPERTIES, "GetAll") => {
            if let Ok(interface) = body.deserialize::<&str>() {
                return answer(connection, &header, (properties(interface),));
            }
        }
        (PROPERTIES, "Get") => {
            if let Ok((interface, name)) = body.deserialize::<(&str, &str)>()
                && let Some(value) = properties(interface).remove(name)
            {
                return answer(connection, &header, (value,));
            }
        }
        (PICK, "Pick") => {
            if let Ok((hyprland, list)) = body.deserialize::<(bool, String)>() {
                let (connection, message) = (connection.clone(), message.clone());

                std::thread::spawn(move || {
                    let line = pick(&message, sender, hyprland.then_some(&list));

                    answer(&connection, &message.header(), (line,));
                });

                return;
            }
        }
        _ => {}
    }

    let _ = connection.reply_error(&header, "org.freedesktop.DBus.Error.UnknownMethod", &format!("no {interface}.{method} here"));
}

/// Whoever has asked may be gone by now, and then nobody hears it.
fn answer(connection: &Connection, header: &Header, body: impl serde::Serialize + DynamicType) {
    let _ = connection.reply(header, &body);
}

fn properties(interface: &str) -> Results {
    match interface {
        CAST => [
            ("AvailableSourceTypes", Value::from(MONITORS | WINDOWS)),
            // without the pointer, with it in the picture, and with it next to the picture
            ("AvailableCursorModes", Value::from(1u32 | 2 | 4)),
            ("version", Value::from(5u32)),
        ]
        .into(),
        SESSION | REQUEST => [("version", Value::from(1u32))].into(),
        SETTINGS => [("version", Value::from(2u32))].into(),
        _ => Results::new(),
    }
}

/// Whether one of these names, which may end in a star, means the appearance. None at all mean everything.
fn asked_for(names: &[String]) -> bool {
    names.is_empty()
        || names.iter().any(|name| match name.strip_suffix('*') {
            Some(start) => APPEARANCE.starts_with(start),
            None => name.is_empty() || name == APPEARANCE,
        })
}

fn appearance() -> Results {
    let scheme: u32 = match Settings::read().config.theme.mode {
        Mode::Dark => 1,
        Mode::Light => 2,
    };

    let mut results = Results::from([("color-scheme", Value::from(scheme)), ("contrast", Value::from(0u32))]);

    let colors = fs::read_to_string(paths::state("theme/colors.json")).unwrap_or_default();
    let colors: Json = serde_json::from_str(&colors).unwrap_or_default();

    if let Some(accent) = colors["primary"].as_str().and_then(accent) {
        results.insert("accent-color", Value::from(accent));
    }

    results
}

fn accent(hex: &str) -> Option<(f64, f64, f64)> {
    let number = u32::from_str_radix(hex.strip_prefix('#')?, 16).ok()?;

    let part = |shift: u32| f64::from(number >> shift & 0xff) / 255.0;

    Some((part(16), part(8), part(0)))
}

/// Tells everybody that the colours have changed.
pub fn recolored() {
    if let Some(bus) = BUS.get() {
        for (key, value) in appearance() {
            let _ = bus.emit_signal(None::<BusName>, PATH, SETTINGS, "SettingChanged", &(APPEARANCE, key, value));
        }
    }
}

fn wanted(options: &Options) -> Wanted {
    let number = |name: &str| options.get(name).and_then(|value| u32::try_from(&**value).ok());

    let kept = options.get("restore_data").and_then(|data| match &**data {
        Value::Structure(data) => match data.fields() {
            [Value::Str(vendor), Value::U32(1), data] if vendor.as_str() == "amend4" => plain(data),
            _ => None,
        },
        _ => None,
    });

    Wanted {
        types: number("types").filter(|types| types & (MONITORS | WINDOWS) != 0).unwrap_or(MONITORS),
        several: options.get("multiple").is_some_and(|value| matches!(&**value, Value::Bool(true))),
        cursor: number("cursor_mode").unwrap_or(1),
        persist: number("persist_mode").unwrap_or(0),
        kept,
    }
}

fn wish(method: &str, title: &str, options: &Options) -> Wish {
    let get = |name: &str| options.get(name).map(|value| inner(value));
    let is = |name: &str| matches!(get(name), Some(Value::Bool(true)));
    let word = |name: &str| get(name).and_then(plain).unwrap_or_default();
    let path = |name: &str| get(name).and_then(bytes).and_then(chooser::path_of);

    let file = path("current_file");

    let task = match method {
        "SaveFile" => Task::Save,
        "SaveFiles" => Task::SaveAll,
        _ if is("directory") => Task::Folder,
        _ => Task::Open,
    };

    let mut filters: Vec<Filter> = get("filters").map(|list| items(list).iter().filter_map(filter).collect()).unwrap_or_default();

    let current = get("current_filter").and_then(filter);

    let place = current.as_ref().and_then(|current| filters.iter().position(|filter| filter == current));

    if let (Some(current), None) = (current, place) {
        filters.insert(0, current);
    }

    let name = match &file {
        Some(file) => chooser::last_name(file),
        None => chooser::only_name(&word("current_name")),
    };

    Wish {
        app: String::new(),
        root: PathBuf::from("/"),
        title: String::from(title),
        label: word("accept_label"),
        task,
        several: is("multiple") && matches!(task, Task::Open | Task::Folder),
        folder: file.as_ref().and_then(|file| file.parent().map(PathBuf::from)).or_else(|| path("current_folder")),
        name,
        files: get("files").map(items).unwrap_or_default().iter().filter_map(bytes).map(|name| chooser::only_name(&String::from_utf8_lossy(&name))).filter(|name| !name.is_empty()).collect(),
        filters,
        filter: place.unwrap_or(0),
        choices: get("choices").map(|list| items(list).iter().filter_map(choice).collect()).unwrap_or_default(),
    }
}

fn chosen(answer: chooser::Answer) -> Results {
    let uris: Vec<String> = answer.paths.iter().map(|path| chooser::address(path)).collect();

    let mut results = Results::from([("uris", Value::from(uris)), ("writable", Value::from(true))]);

    if let Some(Filter { name, rules }) = answer.filter {
        results.insert("current_filter", Value::from((name, rules)));
    }

    if !answer.choices.is_empty() {
        results.insert("choices", Value::from(answer.choices));
    }

    results
}

fn inner<'a>(value: &'a Value<'a>) -> &'a Value<'a> {
    match value {
        Value::Value(value) => inner(value),
        value => value,
    }
}

fn items<'a>(value: &'a Value<'a>) -> &'a [Value<'a>] {
    match inner(value) {
        Value::Array(list) => list,
        _ => &[],
    }
}

fn bytes(value: &Value) -> Option<Vec<u8>> {
    items(value).iter().map(|byte| if let Value::U8(byte) = byte { Some(*byte) } else { None }).collect()
}

fn filter(value: &Value) -> Option<Filter> {
    let Value::Structure(parts) = inner(value) else {
        return None;
    };

    let [name, rules] = parts.fields() else {
        return None;
    };

    let rule = |value: &Value| match inner(value) {
        Value::Structure(parts) => match parts.fields() {
            [Value::U32(kind), rule] => Some((*kind, plain(rule)?)),
            _ => None,
        },
        _ => None,
    };

    Some(Filter { name: plain(name)?, rules: items(rules).iter().filter_map(rule).collect() })
}

fn choice(value: &Value) -> Option<Choice> {
    let Value::Structure(parts) = inner(value) else {
        return None;
    };

    let [id, label, options, chosen] = parts.fields() else {
        return None;
    };

    let option = |value: &Value| match inner(value) {
        Value::Structure(parts) => match parts.fields() {
            [id, name] => Some((plain(id)?, plain(name)?)),
            _ => None,
        },
        _ => None,
    };

    let options: Vec<(String, String)> = items(options).iter().filter_map(option).collect();

    let chosen = plain(chosen).filter(|chosen| !chosen.is_empty());
    let first = || options.first().map_or_else(|| String::from("false"), |(id, _)| id.clone());

    Some(Choice { id: plain(id)?, label: plain(label)?, chosen: chosen.unwrap_or_else(first), options })
}

/// Text, however often it is wrapped.
fn plain(value: &Value) -> Option<String> {
    match value {
        Value::Str(text) => Some(text.to_string()),
        Value::Value(inner) => plain(inner),
        _ => None,
    }
}

fn heard(connection: &Connection, message: &Message) {
    let header = message.header();

    let path = header.path().map_or("", |path| path.as_str());
    let body = message.body();

    match header.member().map_or("", |name| name.as_str()) {
        "PipeWireStreamAdded" => {
            if let Ok(node) = body.deserialize::<u32>() {
                change(|state| state.streams.get_mut(path).map(|stream| *stream = Some(node)));
            }
        }
        // the monitor is gone, or somebody has ended it from here
        "Closed" => {
            let ended = change(|state| {
                let session = state.sessions.iter().find(|(_, session)| session.cast.as_deref() == Some(path));
                let session = session.map(|(session, _)| session.clone());

                session.inspect(|session| drop(state.sessions.remove(session)))
            });

            if let Some(session) = ended {
                let _ = connection.emit_signal(None::<BusName>, session.as_str(), SESSION, "Closed", &());
            }
        }
        "NameOwnerChanged" => {
            if let Ok((name, _, _)) = body.deserialize::<(&str, &str, &str)>() {
                for cast in left(name) {
                    stop(connection, Some(cast));
                }
            }
        }
        _ => {}
    }
}

/// Somebody has left the bus. Gives back what was shown to them.
fn left(name: &str) -> Vec<String> {
    change(|state| {
        for (owner, over) in state.waiting.values_mut() {
            *over |= owner == name;
        }

        let theirs: Vec<String> =
            state.sessions.iter().filter(|(_, session)| session.owner == name).map(|(path, _)| path.clone()).collect();

        theirs.iter().filter_map(|path| state.sessions.remove(path)?.cast).collect()
    })
}

/// Tells niri to stop, without waiting for it.
fn stop(connection: &Connection, cast: Option<String>) {
    let Some(cast) = cast else {
        return;
    };

    let connection = connection.clone();

    std::thread::spawn(move || {
        let _ = connection.call_method(Some(MUTTER), cast.as_str(), Some(MUTTER_SESSION), "Stop", &());
    });
}

fn over(request: &str) -> bool {
    change(|state| state.waiting.get(request).is_none_or(|(_, over)| *over))
}

/// Asks for the commands of other portals, and says it the way they want to hear it. Hyprland gives
/// a list of the windows along. Nothing when the user has not chosen any.
fn pick(message: &Message, sender: String, list: Option<&String>) -> String {
    let request = format!("{sender} {}", message.primary_header().serial_num());

    // what the portal calls the windows, by what the compositor calls them
    let names = match list {
        Some(list) => hyprland_windows(list, &socket::hyprland("clients")),
        None if compositor() == Compositor::Sway => sway_windows(&socket::sway(Sway::Tree)),
        None => HashMap::new(),
    };

    let ask = Ask { screens: true, windows: !names.is_empty(), only: Some(names.keys().cloned().collect()), ..Ask::default() };

    change(|state| state.waiting.insert(request.clone(), (sender, false)));

    let answer = share::ask(ask, || over(&request));

    change(|state| state.waiting.remove(&request));

    let source = answer.and_then(|answer| answer.sources.into_iter().next());

    match (source, list) {
        (Some(Source::Screen(name)), Some(_)) => format!("[SELECTION]r/screen:{name}"),
        // the bare name is what older ones want, and the newer still take it
        (Some(Source::Screen(name)), None) => name,
        (Some(Source::Window(id)), list) => match (names.get(&id), list) {
            (Some(name), Some(_)) => format!("[SELECTION]r/window:{name}"),
            (Some(name), None) => format!("Window: {name}"),
            (None, _) => String::new(),
        },
        (None, _) => String::new(),
    }
}

fn start(connection: &Connection, request: &str, session: &str, app: &str) -> (u32, Results) {
    let nothing = |response: u32| (response, Results::new());

    let Some(wanted) = change(|state| state.sessions.get(session).map(|session| session.wanted.clone())) else {
        return nothing(FAILED);
    };

    if !is_there(connection, MUTTER) {
        eprintln!("amend4: {MUTTER} is not on the session bus, niri has to be built with its screencasts");

        return nothing(FAILED);
    }

    let screens: Vec<String> = crate::shell::monitors().into_iter().map(|(name, _)| name).collect();

    // the windows are only known by themselves, and not when they were opened
    Windows::refresh();

    let run = run();

    let known = wanted.kept.as_deref().and_then(|kept| still_there(kept, &run, wanted.types, &screens, &Windows::read().list));

    let (sources, keep) = match known {
        Some(sources) => (sources, true),
        None => {
            let ask = Ask {
                app: who(process_of(connection, request), app),
                screens: wanted.types & MONITORS != 0,
                windows: wanted.types & WINDOWS != 0,
                several: wanted.several,
                keeps: wanted.persist > 0,
                only: None,
            };

            match share::ask(ask, || over(request)) {
                Some(answer) => (answer.sources, answer.keep),
                None => return nothing(CANCELLED),
            }
        }
    };

    match cast(connection, session, &sources, wanted.cursor) {
        Ok(streams) => {
            let mut results = Results::from([("streams", streams)]);

            let persist = if keep { wanted.persist } else { 0 };

            results.insert("persist_mode", Value::from(persist));

            if persist > 0 {
                let data = remembered(&sources, &run, &Windows::read().list);

                results.insert("restore_data", Value::from(("amend4", 1u32, Value::from(data))));
            }

            (DONE, results)
        }
        Err(error) => {
            eprintln!("amend4: niri does not show the screen to a program: {error}");

            nothing(FAILED)
        }
    }
}

pub fn is_there(connection: &Connection, name: &str) -> bool {
    let has = || DBusProxy::new(connection).ok()?.name_has_owner(name.try_into().ok()?).ok();

    has() == Some(true)
}

fn process_of(connection: &Connection, request: &str) -> Option<u32> {
    // /org/freedesktop/portal/desktop/request/1_42/token comes from :1.42
    let name = request.strip_prefix(PATH)?.split('/').nth(2)?.replace('_', ".");

    DBusProxy::new(connection).ok()?.get_connection_unix_process_id(format!(":{name}").as_str().try_into().ok()?).ok()
}

fn root_of(process: u32) -> Option<PathBuf> {
    let root = PathBuf::from(format!("/proc/{process}/root"));
    let is_container = |root: &Path| ["run/.containerenv", ".dockerenv"].iter().any(|name| root.join(name).exists());

    (is_container(&root) && !is_container(Path::new("/"))).then_some(root)
}

/// The program that asks, by the id of its windows or at least by its name.
fn who(process: Option<u32>, app: &str) -> String {
    if !app.is_empty() {
        return String::from(app);
    }

    let Some(process) = process else {
        return String::new();
    };

    let windows = socket::niri("Windows");

    let window = windows.as_array().into_iter().flatten().find(|window| window["pid"] == process);

    match window.map(|window| text(&window["app_id"])).filter(|app| !app.is_empty()) {
        Some(app) => app,
        None => fs::read_to_string(format!("/proc/{process}/comm")).unwrap_or_default().trim().to_string(),
    }
}

/// Has niri show these. Gives back the streams, the way the portal hands them on.
fn cast(connection: &Connection, session: &str, sources: &[Source], cursor: u32) -> zbus::Result<Value<'static>> {
    const STARTS: Duration = Duration::from_secs(10);

    let nothing = HashMap::<&str, Value>::new();

    let begun = connection.call_method(Some(MUTTER), MUTTER_PATH, Some(MUTTER), "CreateSession", &(nothing,))?;

    let cast = begun.body().deserialize::<OwnedObjectPath>()?.to_string();

    // the program can change its mind at any time, and then nobody would end this
    let open = change(|state| state.sessions.get_mut(session).map(|session| session.cast = Some(cast.clone())).is_some());

    let failed = |reason: &str| {
        change(|state| state.sessions.get_mut(session).map(|session| session.cast = None));

        stop(connection, Some(cast.clone()));

        zbus::Error::Failure(String::from(reason))
    };

    if !open {
        return Err(failed("the program has left"));
    }

    let mode = match cursor {
        2 => 1u32,
        4 => 2,
        _ => 0,
    };

    let record = |method: &str, body: Structure| {
        connection.call_method(Some(MUTTER), cast.as_str(), Some(MUTTER_SESSION), method, &body)
    };

    let mut streams = Vec::new();

    for source in sources {
        let mut options = HashMap::from([("cursor-mode", Value::from(mode))]);

        let answer = match source {
            Source::Screen(name) => record("RecordMonitor", Structure::from((name.as_str(), options))),
            Source::Window(id) => {
                options.insert("window-id", Value::from(id.parse::<u64>().unwrap_or_default()));

                record("RecordWindow", Structure::from((options,)))
            }
        };

        let stream = answer.and_then(|answer| answer.body().deserialize::<OwnedObjectPath>()).map_err(|error| failed(&error.to_string()))?;

        change(|state| state.streams.insert(stream.to_string(), None));

        streams.push(stream.to_string());
    }

    connection
        .call_method(Some(MUTTER), cast.as_str(), Some(MUTTER_SESSION), "Start", &())
        .map_err(|error| failed(&error.to_string()))?;

    let nodes = wait(session, &streams, STARTS);

    change(|state| state.streams.retain(|stream, _| !streams.contains(stream)));

    let Some(nodes) = nodes else {
        return Err(failed("no picture came"));
    };

    let described: Vec<(u32, HashMap<&str, Value>)> = streams
        .iter()
        .zip(nodes)
        .zip(sources)
        .map(|((stream, node), source)| {
            let about = match source {
                Source::Screen(_) => {
                    let mut about = place(connection, stream);

                    about.insert("source_type", Value::from(MONITORS));

                    about
                }
                // where a window is does not matter to anybody
                Source::Window(_) => HashMap::from([("source_type", Value::from(WINDOWS))]),
            };

            (node, about)
        })
        .collect();

    Ok(Value::from(described))
}

/// The numbers of all these streams, or nothing when one of them does not come.
fn wait(session: &str, streams: &[String], longest: Duration) -> Option<Vec<u32>> {
    let since = Instant::now();

    let mut held: MutexGuard<Option<State>> = STATE.lock().unwrap_or_else(PoisonError::into_inner);

    loop {
        let state = held.as_ref()?;

        // ended while it began
        state.sessions.get(session)?.cast.as_ref()?;

        if let Some(nodes) = streams.iter().map(|stream| *state.streams.get(stream)?).collect() {
            return Some(nodes);
        }

        let left = longest.checked_sub(since.elapsed())?;

        held = NEWS.wait_timeout(held, left).unwrap_or_else(PoisonError::into_inner).0;
    }
}

/// Where a monitor is and how large, as far as niri says so.
fn place(connection: &Connection, stream: &str) -> HashMap<&'static str, Value<'static>> {
    let read = || -> Option<HashMap<String, OwnedValue>> {
        let answer = connection.call_method(Some(MUTTER), stream, Some(PROPERTIES), "Get", &(MUTTER_STREAM, "Parameters")).ok()?;

        HashMap::try_from(answer.body().deserialize::<OwnedValue>().ok()?).ok()
    };

    let mut known = read().unwrap_or_default();

    ["position", "size"].into_iter().filter_map(|name| Some((name, Value::from(known.remove(name)?)))).collect()
}

/// Windows only have the same ids for as long as niri runs, and this is different every time.
fn run() -> String {
    env::var("NIRI_SOCKET").unwrap_or_default()
}

/// What a program can give back to get the same again.
fn remembered(sources: &[Source], run: &str, windows: &[Window]) -> String {
    let list: Vec<Json> = sources
        .iter()
        .map(|source| match source {
            Source::Screen(name) => json!({"monitor": name}),
            Source::Window(id) => {
                let window = windows.iter().find(|window| window.id == *id);
                let (app, title) = window.map(|window| (window.app.as_str(), window.title.as_str())).unwrap_or_default();

                json!({"window": id, "app": app, "title": title})
            }
        })
        .collect();

    json!({"run": run, "list": list}).to_string()
}

/// The same things again, if every one of them is there. A window that is only like the one before
/// is not it: the user may never have wanted to show that.
fn still_there(kept: &str, run: &str, types: u32, screens: &[String], windows: &[Window]) -> Option<Vec<Source>> {
    let kept: Json = serde_json::from_str(kept).ok()?;

    let same_run = kept["run"] == run;

    let found = kept["list"].as_array()?.iter().map(|one| {
        if let Some(name) = one["monitor"].as_str() {
            return (types & MONITORS != 0 && screens.iter().any(|screen| screen == name)).then(|| Source::Screen(String::from(name)));
        }

        if types & WINDOWS == 0 {
            return None;
        }

        if same_run {
            return windows.iter().find(|window| one["window"] == window.id && one["app"] == window.app).map(|window| Source::Window(window.id.clone()));
        }

        let mut alike = windows.iter().filter(|window| one["app"] == window.app && one["title"] == window.title);

        // two of them, and it could be either
        alike.next().filter(|_| alike.next().is_none()).map(|window| Source::Window(window.id.clone()))
    });

    found.collect::<Option<Vec<_>>>().filter(|found| !found.is_empty())
}

/// `amend4 share`: has the shell ask and prints the answer for the portal that has run it. That one
/// may have been started by the bus, and then only the shell knows how to talk to the compositor.
pub fn print_choice() -> bool {
    let list = env::var("XDPH_WINDOW_SHARING_LIST").ok();

    let picked = || -> zbus::Result<String> {
        let about = (list.is_some(), list.as_deref().unwrap_or(""));

        Connection::session()?.call_method(Some(NAME), PATH, Some(PICK), "Pick", &about)?.body().deserialize()
    };

    match picked() {
        Ok(line) if line.is_empty() => false,
        Ok(line) => {
            println!("{line}");

            true
        }
        Err(error) => {
            eprintln!("amend4: {error}");

            false
        }
    }
}

/// The portal of Hyprland gives `number[HC>]class[HT>]title[HE>]address[HA>]` for every window.
/// Older ones do not know the address, and then the class and the title have to do.
fn hyprland_windows(list: &str, clients: &Json) -> HashMap<String, String> {
    let mut names = HashMap::new();

    for line in list.split("[HA>]") {
        let Some((number, rest)) = line.split_once("[HC>]") else {
            continue;
        };

        let (class, rest) = rest.split_once("[HT>]").unwrap_or((rest, ""));
        let (title, address) = rest.split_once("[HE>]").unwrap_or((rest, ""));

        let address = address.parse::<u64>().ok().filter(|address| *address != 0).map(|address| format!("{address:#x}"));

        let window = clients.as_array().into_iter().flatten().find(|window| match &address {
            Some(address) => window["address"] == address.as_str(),
            None => window["class"] == class && window["title"] == title,
        });

        if let Some(window) = window {
            names.insert(text(&window["address"]), String::from(number));
        }
    }

    names
}

fn sway_windows(node: &Json) -> HashMap<String, String> {
    let own = node["foreign_toplevel_identifier"].as_str().map(|name| (text(&node["id"]), String::from(name)));

    let below = ["nodes", "floating_nodes"].into_iter().flat_map(|kind| node[kind].as_array().into_iter().flatten());

    below.flat_map(sway_windows).chain(own).collect()
}

fn process(connection: &Connection, name: &str) -> Option<u32> {
    DBusProxy::new(connection).ok()?.get_connection_unix_process_id(name.try_into().ok()?).ok()
}

/// Ends the program that has this name on the bus. It is started again when somebody needs it.
pub fn restart(connection: &Connection, name: &str) {
    if let Some(process) = process(connection, name) {
        amane::output(&format!("kill {}", quote(&process.to_string())));

        // one that hangs does not hear that
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(100));

            if self::process(connection, name) != Some(process) {
                return;
            }
        }

        amane::output(&format!("kill -9 {}", quote(&process.to_string())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: &str, app: &str, title: &str) -> Window {
        Window { id: String::from(id), app: String::from(app), title: String::from(title), ..Window::default() }
    }

    #[test]
    fn the_same_is_shown_again_only_while_it_is_there() {
        let windows = [window("1", "firefox", "Bank"), window("2", "foot", "~")];
        let screens = [String::from("DP-1")];

        let sources = [Source::Screen(String::from("DP-1")), Source::Window(String::from("2"))];

        let kept = remembered(&sources, "a", &windows);

        assert_eq!(still_there(&kept, "a", 3, &screens, &windows).as_deref(), Some(&sources[..]));

        // not asked for windows this time, and a monitor that was unplugged
        assert_eq!(still_there(&kept, "a", 1, &screens, &windows), None);
        assert_eq!(still_there(&kept, "a", 3, &[], &windows), None);

        assert_eq!(still_there("{", "a", 3, &screens, &windows), None);
        assert_eq!(still_there(r#"{"run":"a","list":[]}"#, "a", 3, &screens, &windows), None);
    }

    #[test]
    fn another_window_is_never_taken_for_the_one_before() {
        let kept = remembered(&[Source::Window(String::from("1"))], "a", &[window("1", "firefox", "Talk")]);

        let again = |run: &str, windows: &[Window]| still_there(&kept, run, 3, &[], windows);

        // the title changes all the time, and the id does not
        assert!(again("a", &[window("1", "firefox", "Mail")]).is_some());
        assert_eq!(again("a", &[window("1", "foot", "Talk")]), None);

        // after a new start ids mean something else
        assert_eq!(again("b", &[window("1", "firefox", "Mail")]), None);
        assert_eq!(again("b", &[window("5", "firefox", "Talk")]), Some(vec![Source::Window(String::from("5"))]));
        assert_eq!(again("b", &[window("5", "firefox", "Talk"), window("6", "firefox", "Talk")]), None);
    }

    #[test]
    fn options_are_read() {
        let options = |list: Vec<(&str, Value<'static>)>| -> Options {
            list.into_iter().map(|(name, value)| (String::from(name), value.try_into().unwrap())).collect()
        };

        let bare = wanted(&Options::new());

        assert_eq!((bare.types, bare.several, bare.cursor, bare.persist), (1, false, 1, 0));

        let data = |vendor: &'static str| Value::from((vendor, 1u32, Value::from("{}")));

        let full = wanted(&options(vec![
            ("types", Value::from(3u32)),
            ("multiple", Value::from(true)),
            ("cursor_mode", Value::from(4u32)),
            ("persist_mode", Value::from(2u32)),
            ("restore_data", data("amend4")),
        ]));

        assert_eq!((full.types, full.several, full.cursor, full.persist), (3, true, 4, 2));
        assert_eq!(full.kept.as_deref(), Some("{}"));

        assert_eq!(wanted(&options(vec![("restore_data", data("GNOME"))])).kept, None);
    }

    #[test]
    fn windows_of_hyprland_are_found() {
        let clients = json!([
            {"address": "0x55aa", "class": "foot", "title": "~"},
            {"address": "0x66bb", "class": "firefox", "title": "News"},
        ]);

        let names = hyprland_windows("7[HC>]foot[HT>]~[HE>]21930[HA>]9[HC>]firefox[HT>]News[HE>]0[HA>]", &clients);

        assert_eq!(names["0x55aa"], "7");
        assert_eq!(names["0x66bb"], "9");
    }

    #[test]
    fn the_appearance_is_found_by_its_name() {
        let names = |names: &[&str]| asked_for(&names.iter().map(ToString::to_string).collect::<Vec<_>>());

        assert!(names(&[]) && names(&[""]) && names(&["org.freedesktop.*"]) && names(&["org.gnome.x", APPEARANCE]));
        assert!(!names(&["org.gnome.*"]) && !names(&["org.freedesktop.appearance.more"]));

        assert_eq!(accent("#ff0033"), Some((1.0, 0.0, 0.2)));
        assert_eq!(accent("red"), None);
    }

    #[test]
    fn windows_of_sway_are_found() {
        let tree = json!({"id": 1, "nodes": [{"id": 5, "foreign_toplevel_identifier": "abc"}], "floating_nodes": [{"id": 6}]});

        assert_eq!(sway_windows(&tree), HashMap::from([(String::from("5"), String::from("abc"))]));
    }
}
