//! Leads programs that want the screen to our way of asking. Who asks the user is up to the files of
//! xdg-desktop-portal and its backends, so this finds out whether they lead here, and writes them.

use std::any::TypeId;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, SystemTime};
use std::{env, fs};

use amane::{Service, Watch};
use serde_json::Value as Json;
use zbus::blocking::Connection;
use zbus::blocking::fdo::DBusProxy;
use zbus::zvariant::OwnedValue;

use super::casts::Casts;
use super::greet;
use super::portal::{self, is_there};
use super::windows::{Compositor, compositor};
use crate::config::{Settings, write_atomically};
use crate::i18n::t;
use crate::services::held::shared;
use crate::{paths, restart};

/// The usual name of xdg-desktop-portal on the bus.
const PORTAL: &str = "org.freedesktop.portal.Desktop";

const CAST: &str = "org.freedesktop.impl.portal.ScreenCast";

/// The names of the backends that run `amend4 share`.
const WLROOTS: &str = "org.freedesktop.impl.portal.desktop.wlr";
const HYPRLAND: &str = "org.freedesktop.impl.portal.desktop.hyprland";

const NAME: &str = "amend4";
const OUR_FILE: &str = "xdg-desktop-portal/portals/amend4.portal";

const OURS: &str = include_str!("../../assets/portal/amend4.portal");

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// We are the backend, and niri gives us the pictures.
    Own,
    /// The backend for wlroots, which runs `amend4 share` to ask.
    Wlr,
    /// The same for Hyprland.
    Hyprland,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Standing {
    /// The compositor asks by itself, or nobody has looked yet.
    #[default]
    Elsewhere,
    /// This has to be installed first.
    Missing(&'static str),
    /// It would work, but the files lead to somebody else.
    Ready(Way),
    Done,
}

#[derive(Default)]
pub struct Sharing {
    pub standing: Standing,
    /// Why it could not be set up.
    pub trouble: String,
}

shared!(Sharing);

impl Service for Sharing {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        refresh();
    }
}

/// Looks again. Asks the bus, so not for views and handlers.
pub fn refresh() {
    let Ok(bus) = Connection::session() else {
        return;
    };

    let standing = look(&bus);

    if Sharing::read().standing != standing {
        Sharing::write().standing = standing;
    }
}

fn look(bus: &Connection) -> Standing {
    let backend = |name: &str| data_file(&format!("xdg-desktop-portal/portals/{name}.portal")).is_some();

    let way = match compositor() {
        // it has a window for this, and no way to put another one in its place
        Compositor::Jay => return Standing::Elsewhere,
        Compositor::Niri if is_there(bus, portal::MUTTER) => Way::Own,
        Compositor::Hyprland if backend("hyprland") => Way::Hyprland,
        Compositor::Hyprland => return Standing::Missing("xdg-desktop-portal-hyprland"),
        _ if backend("wlr") => Way::Wlr,
        _ => return Standing::Missing("xdg-desktop-portal-wlr"),
    };

    if !is_there(bus, PORTAL) && data_file(&format!("dbus-1/services/{PORTAL}.service")).is_none() {
        return Standing::Missing("xdg-desktop-portal");
    }

    if leads_here(way) { Standing::Done } else { Standing::Ready(way) }
}

fn leads_here(way: Way) -> bool {
    let chosen = |backend: &str| portals().is_some_and(|(_, text)| first(&text) == backend);

    match way {
        Way::Own => chosen(NAME) && data_file(OUR_FILE).is_some(),
        Way::Wlr => {
            let ours = wlr_file().and_then(|path| fs::read_to_string(path).ok()).is_some_and(|text| {
                get(&text, "screencast", "chooser_type") == Some("simple")
                    && get(&text, "screencast", "chooser_cmd").is_some_and(runs_this)
            });

            // everywhere else it is the usual one
            ours && (compositor() != Compositor::Niri || chosen("wlr"))
        }
        Way::Hyprland => {
            fs::read_to_string(hyprland_file()).is_ok_and(|text| picker(&text).is_some_and(runs_this))
        }
    }
}

/// Writes the files and has everybody read them. Says what went wrong.
pub fn set_up() {
    // asked first, as nothing is to be done any more once the files are there
    let backend = match Sharing::read().standing {
        Standing::Ready(Way::Wlr) => WLROOTS,
        Standing::Ready(Way::Hyprland) => HYPRLAND,
        _ => "",
    };

    let result = write();

    if result.is_ok()
        && let Ok(bus) = Connection::session()
    {
        tell_surroundings(&bus);

        // whoever reads the files only does it at the beginning, and is started again when needed
        for name in [backend, PORTAL] {
            if !name.is_empty() {
                portal::restart(&bus, name);
            }
        }
    }

    Sharing::write().trouble = result.err().unwrap_or_default();

    refresh();
}

fn write() -> Result<(), String> {
    let standing = Sharing::read().standing.clone();

    let Standing::Ready(way) = standing else {
        return Ok(());
    };

    let command = command();

    match way {
        Way::Own => {
            if data_file(OUR_FILE).is_none() {
                put_down(&paths::data(OUR_FILE), OURS)?;
            }

            lead_to(CAST, NAME)
        }
        Way::Wlr => {
            let known = wlr_file();

            let text = known.as_ref().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();

            let text = put(&text, "screencast", "chooser_type", "simple");
            let text = put(&text, "screencast", "chooser_cmd", &format!("{command} share"));

            // the files of the system stay as they are
            let own = paths::settings("xdg-desktop-portal-wlr");
            let path = known.filter(|path| path.starts_with(&own)).unwrap_or_else(|| own.join("config"));

            put_down(&path, &text)?;

            if compositor() == Compositor::Niri { lead_to(CAST, "wlr") } else { Ok(()) }
        }
        Way::Hyprland => {
            let path = hyprland_file();
            let text = fs::read_to_string(&path).unwrap_or_default();

            put_down(&path, &with_picker(&text, &command))
        }
    }
}

fn put_down(path: &Path, text: &str) -> Result<(), String> {
    // it may be a link to where somebody keeps all their settings
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

    write_atomically(&path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Chooses who does this and leaves everything else as it was.
fn lead_to(interface: &str, backend: &str) -> Result<(), String> {
    let own = paths::settings("xdg-desktop-portal");

    let (path, text) = portals().unwrap_or_else(|| (PathBuf::new(), String::from("[preferred]\ndefault=gnome;gtk;\n")));

    // only the first file counts, so ours has everything that is in that one
    let path = if path.starts_with(&own) { path } else { own.join(format!("{}-portals.conf", desktops()[0])) };

    put_down(&path, &put(&text, "preferred", interface, backend))
}

/// Whether the portal already asks here for files. Until it does, nobody is told to use it.
static FILES_LEAD_HERE: AtomicBool = AtomicBool::new(false);

pub fn files_lead_here() -> bool {
    FILES_LEAD_HERE.load(Relaxed)
}

/// Writes down that the portal asks here for files, and takes it back when that is turned off. The portal
/// reads it only when it starts, so it is started again, but never while somebody uses it.
pub fn look_after_files(bus: &Connection) {
    const AGAIN: Duration = Duration::from_secs(2);

    let news = Watch::new([TypeId::of::<Settings>()]);

    let mut known = None;
    let mut waits = false;

    loop {
        let on = Settings::read().config.file_window && !greet::active();

        if known.replace(on) != Some(on) {
            match lead_files(on) {
                Ok(is_new) => waits |= is_new,
                Err(error) => eprintln!("amend4: programs keep their own windows for files: {error}"),
            }
        }

        if waits && !is_in_use(bus) {
            waits = false;

            if is_there(bus, PORTAL) {
                portal::restart(bus, PORTAL);
            }
        }

        FILES_LEAD_HERE.store(on && !waits, Relaxed);

        news.wait(waits.then_some(AGAIN));
    }
}

/// Whether somebody waits for an answer of the portal, or shows a screen through it.
fn is_in_use(bus: &Connection) -> bool {
    const ASKED: &str = "/org/freedesktop/portal/desktop/request";

    if !is_there(bus, PORTAL) {
        return false;
    }

    let answer = bus.call_method(Some(PORTAL), ASKED, Some("org.freedesktop.DBus.Introspectable"), "Introspect", &());

    let is_asked = answer.is_ok_and(|answer| answer.body().deserialize::<String>().is_ok_and(|text| text.contains("<node name=")));

    is_asked || !Casts::read().list.is_empty() || is_watched(&amane::output("pw-dump -N 2>/dev/null"))
}

/// The portal of Hyprland tells nobody that a screen is shown, but PipeWire knows.
fn is_watched(dump: &str) -> bool {
    let nodes: Json = serde_json::from_str(dump).unwrap_or_default();

    nodes.as_array().into_iter().flatten().any(|node| {
        let info = &node["info"];

        info["state"] == "running" && info["props"]["media.name"].as_str().is_some_and(|name| name.starts_with("xdph-streaming"))
    })
}

/// Whether something had to be changed for it.
fn lead_files(on: bool) -> Result<bool, String> {
    let said = portals().map(|(_, text)| text);
    let backends = said.as_deref().and_then(|text| get(text, "preferred", portal::FILES)).unwrap_or("");

    let leads = !says_none(backends) && backends.split(';').next().is_some_and(|name| name.trim() == NAME);

    let is_known = data_file(OUR_FILE).and_then(|path| fs::read_to_string(path).ok()).is_some_and(|text| text.contains(portal::FILES));

    if !on {
        let own = portals().filter(|(path, _)| leads && path.starts_with(paths::settings("xdg-desktop-portal")));

        let Some((path, text)) = own else {
            return Ok(false);
        };

        return put_down(&path, &without(&text, "preferred", portal::FILES)).map(|()| true);
    }

    if data_file(&format!("dbus-1/services/{PORTAL}.service")).is_none() {
        return Err(format!("{PORTAL} is not installed"));
    }

    if !is_known {
        put_down(&paths::data(OUR_FILE), OURS)?;
    }

    if !leads {
        let others = said.as_deref().and_then(|text| get(text, "preferred", "default")).unwrap_or("");
        let others = if backends.is_empty() { others } else { backends };
        let others = if says_none(others) { "" } else { others };

        lead_to(portal::FILES, format!("{NAME};{others}").trim_end_matches(';'))?;
    }

    Ok(!is_known || !leads)
}

fn says_none(backends: &str) -> bool {
    backends.split(';').any(|name| name.trim() == "none")
}

/// The same text without one key of one section.
fn without(text: &str, section: &str, key: &str) -> String {
    let mut inside = false;

    let lines: Vec<&str> = text
        .lines()
        .filter(|line| {
            let bare = line.trim();

            if bare.starts_with('[') {
                inside = bare.trim_matches(['[', ']']) == section;
            }

            !(inside && bare.split_once('=').is_some_and(|(name, _)| name.trim() == key))
        })
        .collect();

    lines.join("\n") + "\n"
}

/// How the shell is started. In the PATH of others it may not be, so with all of its path. There may
/// also be an older copy of it in ours.
fn command() -> String {
    super::find("amend4").filter(|path| is_this(path)).unwrap_or_else(restart::program).to_string_lossy().into_owned()
}

fn is_this(program: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).ok();

    real(program).is_some_and(|path| real(&restart::program()) == Some(path))
}

/// Whether a command in one of the files runs the copy of the shell that is running now.
fn runs_this(command: &str) -> bool {
    let program = command.split_whitespace().next().unwrap_or("");

    if program.contains('/') { is_this(Path::new(program)) } else { super::find(program).is_some_and(|path| is_this(&path)) }
}

/// The shell was put somewhere else since the file was written, or this one is another build.
fn runs_another_of_us(command: &str) -> bool {
    let program = command.split_whitespace().next().unwrap_or("");

    Path::new(program).file_name().is_some_and(|name| name == "amend4") && !runs_this(command)
}

/// What a backend runs now to ask what is to be shared.
fn chosen_command(way: Way) -> Option<String> {
    match way {
        Way::Own => None,
        Way::Wlr => get(&fs::read_to_string(wlr_file()?).ok()?, "screencast", "chooser_cmd").map(String::from),
        Way::Hyprland => picker(&fs::read_to_string(hyprland_file()).ok()?).map(String::from),
    }
}

fn data_file(name: &str) -> Option<PathBuf> {
    let system = paths::folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share");

    [paths::data(name)].into_iter().chain(system.into_iter().map(|folder| folder.join(name))).find(|path| path.is_file())
}

pub(super) fn desktops() -> Vec<String> {
    let known = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();

    let mut list: Vec<String> = known.split(':').filter(|name| !name.is_empty()).map(String::from).collect();

    // niri only says it in a whole session
    if compositor() == Compositor::Niri && !list.iter().any(|name| name == "niri") {
        list.insert(0, String::from("niri"));
    }

    if list.is_empty() {
        list.push(String::from("wlroots"));
    }

    list
}

/// The file that says which backend does what, and what is in it.
fn portals() -> Option<(PathBuf, String)> {
    let mut folders = vec![paths::settings("")];

    folders.extend(paths::folders("XDG_CONFIG_DIRS", "/etc/xdg"));
    folders.push(PathBuf::from("/etc"));
    folders.push(paths::data(""));
    folders.extend(paths::folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share"));

    let names: Vec<String> =
        desktops().iter().map(|name| format!("{name}-portals.conf")).chain([String::from("portals.conf")]).collect();

    folders.iter().flat_map(|folder| names.iter().map(|name| folder.join("xdg-desktop-portal").join(name))).find_map(|path| {
        let text = fs::read_to_string(&path).ok()?;

        // an empty one does not count
        text.contains("[preferred]").then_some((path, text))
    })
}

/// The backend this file wants for the screen.
fn first(text: &str) -> &str {
    let list = get(text, "preferred", CAST).or_else(|| get(text, "preferred", "default")).unwrap_or("");

    list.split(';').next().unwrap_or("").trim()
}

fn wlr_file() -> Option<PathBuf> {
    let desktops = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();

    let names: Vec<&str> = desktops.split(':').filter(|name| !name.is_empty()).chain(["config"]).collect();

    [paths::settings(""), PathBuf::from("/etc/xdg")]
        .iter()
        .flat_map(|folder| names.iter().map(|name| folder.join("xdg-desktop-portal-wlr").join(name)))
        .find(|path| path.is_file())
}

fn hyprland_file() -> PathBuf {
    paths::settings("hypr/xdph.conf")
}

/// What a file with sections says for a name. The last one counts.
pub(super) fn get<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    let mut found = None;

    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line.trim_matches(['[', ']']) == section;
        } else if inside && let Some((name, value)) = line.split_once('=') && name.trim() == key {
            found = Some(value.trim());
        }
    }

    found
}

/// The same file with this said in it, and once.
pub(super) fn put(text: &str, section: &str, key: &str, value: &str) -> String {
    let said = format!("{key}={value}");
    let head = format!("[{section}]");

    let mut inside = false;
    let mut lines: Vec<&str> = Vec::new();
    let mut place = None;

    for line in text.lines() {
        let bare = line.trim();

        if bare.starts_with('[') {
            inside = bare == head;
        }

        if inside && bare.split_once('=').is_some_and(|(name, _)| name.trim() == key) {
            place.get_or_insert(lines.len());

            continue;
        }

        lines.push(line);

        if inside && bare == head && get(text, section, key).is_none() {
            place.get_or_insert(lines.len());
        }
    }

    match place {
        Some(place) => lines.insert(place, &said),
        None => {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push("");
            }

            lines.extend([head.as_str(), &said]);
        }
    }

    lines.join("\n") + "\n"
}

const PICKER: &str = "custom_picker_binary";

fn is_picker(line: &str) -> Option<&str> {
    let (name, value) = line.split_once('=')?;

    // the file of Hyprland has its sections in brackets, or before the name
    matches!(name.trim(), PICKER | "screencopy:custom_picker_binary").then(|| value.trim())
}

/// The program Hyprland asks with. The one for files has the same name in its own section.
fn picker(text: &str) -> Option<&str> {
    let mut section = "";

    let mut found = None;

    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_suffix('{') {
            section = name.trim();
        } else if line.starts_with('}') {
            section = "";
        } else if let Some(value) = is_picker(line)
            && (section == "screencopy" || line.starts_with("screencopy:"))
        {
            found = Some(value);
        }
    }

    found
}

fn with_picker(text: &str, command: &str) -> String {
    let said = format!("    {PICKER} = {command}");

    let mut lines: Vec<&str> = Vec::new();
    let mut section = "";
    let mut place = None;

    for line in text.lines() {
        let bare = line.trim();

        if is_picker(bare).is_some() && (section == "screencopy" || bare.starts_with("screencopy:")) {
            continue;
        }

        lines.push(line);

        if let Some(name) = bare.strip_suffix('{') {
            section = name.trim();

            if section == "screencopy" {
                place.get_or_insert(lines.len());
            }
        } else if bare.starts_with('}') {
            section = "";
        }
    }

    match place {
        Some(place) => lines.insert(place, &said),
        None => {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push("");
            }

            lines.extend(["screencopy {", &said, "}"]);
        }
    }

    lines.join("\n") + "\n"
}

/// Tells whoever is started by the bus where they are. A session that was not started as one by niri
/// does not do that, and then the portal looks for the wrong files and has no display.
fn tell_surroundings(bus: &Connection) {
    let mut about: HashMap<&str, String> = ["WAYLAND_DISPLAY", "NIRI_SOCKET", "DISPLAY", "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP"]
        .into_iter()
        .filter_map(|name| Some((name, env::var(name).ok()?)))
        .collect();

    if compositor() == Compositor::Niri {
        about.entry("XDG_CURRENT_DESKTOP").or_insert_with(|| String::from("niri"));
    }

    let about = about.iter().map(|(name, value)| (*name, value.as_str())).collect();

    if let Ok(proxy) = DBusProxy::new(bus) {
        let _ = proxy.update_activation_environment(about);
    }
}

/// The portal of Hyprland only reads its file when it starts, and may be running since before that.
fn missed_the_change(bus: &Connection) -> bool {
    let changed = || fs::metadata(hyprland_file()).ok()?.modified().ok();

    let started = || {
        let process = DBusProxy::new(bus).ok()?.get_connection_unix_process_id(HYPRLAND.try_into().ok()?).ok()?;

        let uptime = fs::read_to_string("/proc/uptime").ok()?;
        let age = age(&fs::read_to_string(format!("/proc/{process}/stat")).ok()?, &uptime)?;

        SystemTime::now().checked_sub(age)
    };

    matches!((changed(), started()), (Some(changed), Some(started)) if started + Duration::from_secs(1) < changed)
}

/// How long a program has been running, from its line in /proc.
fn age(stat: &str, uptime: &str) -> Option<Duration> {
    /// Of the clock, in a second. It is the same on every computer.
    const TICKS: f64 = 100.0;

    let began: f64 = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()?;
    let now: f64 = uptime.split_whitespace().next()?.parse().ok()?;

    Duration::try_from_secs_f64((now - began / TICKS).max(0.0)).ok()
}

/// Runs once we have our name on the bus. A portal that was started before that does not know what we
/// can do, and never asks again.
pub fn look_after(bus: &Connection) {
    refresh();

    let standing = Sharing::read().standing.clone();

    // it was set up before, so nobody has to be asked again
    if let Standing::Ready(way) = standing
        && chosen_command(way).is_some_and(|command| runs_another_of_us(&command))
    {
        set_up();
    } else if compositor() == Compositor::Hyprland && missed_the_change(bus) {
        portal::restart(bus, HYPRLAND);
        portal::restart(bus, PORTAL);
    }

    if Sharing::read().standing != Standing::Done || compositor() != Compositor::Niri {
        return;
    }

    tell_surroundings(bus);

    if !is_there(bus, PORTAL) {
        return;
    }

    let version = || -> Option<u32> {
        let answer = bus
            .call_method(
                Some(PORTAL),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.freedesktop.portal.ScreenCast", "version"),
            )
            .ok()?;

        answer.body().deserialize::<OwnedValue>().ok()?.try_into().ok()
    };

    if version().unwrap_or(0) == 0 {
        portal::restart(bus, PORTAL);
    }
}

/// What to say about it in one line.
pub fn detail(standing: &Standing) -> String {
    match standing {
        Standing::Missing(name) => format!("{name} {}", t("is not installed", "не установлен")),
        Standing::Ready(Way::Hyprland) => String::from("xdph.conf"),
        Standing::Ready(Way::Wlr) => String::from("xdg-desktop-portal-wlr"),
        _ => String::from("xdg-desktop-portal"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backend_is_chosen_and_the_rest_stays() {
        let text = "# mine\n[preferred]\ndefault=gnome;gtk;\norg.freedesktop.impl.portal.Secret=gnome-keyring;\n";

        assert_eq!(first(text), "gnome");

        let after = put(text, "preferred", CAST, "amend4");

        assert_eq!(first(&after), "amend4");
        assert_eq!(get(&after, "preferred", "default"), Some("gnome;gtk;"));
        assert_eq!(get(&after, "preferred", "org.freedesktop.impl.portal.Secret"), Some("gnome-keyring;"));
        assert!(after.starts_with("# mine\n"));

        // a second time changes nothing
        assert_eq!(put(&after, "preferred", CAST, "amend4"), after);
        assert_eq!(first(&put(&after, "preferred", CAST, "wlr")), "wlr");
    }

    #[test]
    fn only_a_running_stream_is_watched() {
        let dump = |state: &str, name: &str| format!(r#"[{{"id": 1, "type": "x"}}, {{"id": 2, "info": {{"state": "{state}", "props": {{"media.name": "{name}"}}}}}}]"#);

        assert!(is_watched(&dump("running", "xdph-streaming-1")));
        assert!(!is_watched(&dump("suspended", "xdph-streaming-1")) && !is_watched(&dump("running", "song")) && !is_watched(""));
    }

    #[test]
    fn a_line_goes_and_the_rest_stays() {
        let text = "[a]\nx=1\ny=2\n[b]\nx=3\n";

        assert_eq!(without(text, "b", "x"), "[a]\nx=1\ny=2\n[b]\n");
        assert_eq!(without(&put(text, "b", "z", "4"), "b", "z"), text);
        assert_eq!(without(text, "c", "x"), text);
    }

    #[test]
    fn a_section_that_is_not_there_is_added() {
        assert_eq!(put("", "screencast", "chooser_type", "simple"), "[screencast]\nchooser_type=simple\n");
        assert_eq!(put("[a]\nb=1", "screencast", "c", "2"), "[a]\nb=1\n\n[screencast]\nc=2\n");

        // the same name somewhere else is not it
        assert_eq!(put("[a]\nc=1\n[b]\nd=1\n", "b", "c", "2"), "[a]\nc=1\n[b]\nc=2\nd=1\n");
    }

    #[test]
    fn another_copy_of_the_shell_is_not_this_one() {
        let folder = env::temp_dir().join(format!("amend4-sharing-{}", std::process::id()));
        let copy = folder.join("amend4");
        let link = folder.join("link");

        fs::create_dir_all(&folder).unwrap();
        fs::write(&copy, "").unwrap();
        std::os::unix::fs::symlink(restart::program(), &link).unwrap();

        assert!(runs_another_of_us(&copy.to_string_lossy()));
        assert!(runs_another_of_us(&format!("{} share", copy.display())));
        assert!(!runs_another_of_us("hyprland-share-picker"));
        assert!(runs_this(&format!("{} share", link.display())) && !runs_this(&copy.to_string_lossy()));
        assert!(is_this(Path::new(&command())));

        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_age_of_a_program_is_known() {
        let stat = "820602 (a (strange) name) S 817 1 1 0 -1 4194560 1 0 0 0 1 1 0 0 20 0 9 0 5000 1 1";

        assert_eq!(age(stat, "80.50 1.0"), Some(Duration::from_millis(30_500)));
        assert_eq!(age("nonsense", "80.50 1.0"), None);
    }

    #[test]
    fn hyprland_gets_our_picker_once() {
        let ours = with_picker("", "/usr/bin/amend4");

        assert_eq!(ours, "screencopy {\n    custom_picker_binary = /usr/bin/amend4\n}\n");
        assert_eq!(picker(&ours), Some("/usr/bin/amend4"));
        assert_eq!(with_picker(&ours, "/usr/bin/amend4"), ours);

        let theirs = "screencopy {\n    max_fps = 60\n    custom_picker_binary = other\n}\nfilechooser {\n    custom_picker_binary = files\n}\n";
        let after = with_picker(theirs, "amend4");

        assert_eq!(picker(theirs), Some("other"));
        assert_eq!(picker(&after), Some("amend4"));
        assert!(after.contains("max_fps = 60") && after.contains("custom_picker_binary = files") && !after.contains("other"));
    }
}
