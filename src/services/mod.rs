//! Data the views read. Slow work, like the network, always happens outside the locks.

pub mod account;
pub mod awake;
pub mod brightness;
pub mod calc;
pub mod capture;
pub mod casts;
pub mod clipboard;
pub mod clock;
pub mod codes;
pub mod devices;
pub mod dolphin;
pub mod emoji;
pub mod files;
pub mod filling;
pub mod held;
pub mod frames;
pub mod glyph;
pub mod kdl;
pub mod keepass;
pub mod layout;
pub mod marks;
pub mod movie;
pub mod network;
pub mod niri;
pub mod notify;
pub mod overview;
pub mod packed;
pub mod openers;
pub mod password;
pub mod places;
pub mod player;
pub mod pointer;
pub mod polkit;
pub mod portal;
pub mod prism;
pub mod processes;
pub mod root;
pub mod scenery;
pub mod screens;
pub mod session;
pub mod share;
pub mod sharing;
pub mod snapshots;
pub mod sound;
pub mod stats;
pub mod timers;
pub mod todo;
pub mod toggles;
pub mod toplevels;
pub mod track;
pub mod tray;
pub mod typing;
pub mod visualizer;
pub mod updates;
pub mod wallpapers;
pub mod weather;
pub mod web;
pub mod windows;
pub mod workspaces;

use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::{Apps, Bus, DesktopApp, arguments};

use crate::paths;

/// Where a program is installed.
pub fn find(program: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?).map(|folder| folder.join(program)).find(|path| path.is_file())
}

pub fn has(program: &str) -> bool {
    find(program).is_some()
}

/// Quotes text so the shell passes it on as one argument, whatever is in it.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The icon of a program.
///
/// Amane only looks into folders with a list of what is in them. Flatpak has none where
/// gtk-update-icon-cache is not installed, so its icons are looked for by their names.
pub fn icon_of(app: &DesktopApp) -> Option<PathBuf> {
    const AGAIN: Duration = Duration::from_secs(60);

    type Known = HashMap<String, (Option<PathBuf>, Instant)>;

    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);

    if let Some(path) = app.icon_path() {
        return Some(path.to_path_buf());
    }

    let name = app.icon()?;

    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);

    if let Some((path, since)) = known.get(name)
        && (path.is_some() || since.elapsed() < AGAIN)
    {
        return path.clone();
    }

    let sizes = ["scalable", "512x512", "256x256", "128x128", "64x64", "48x48"];

    let found = paths::flatpaks()
        .iter()
        .flat_map(|folder| sizes.map(|size| folder.join("icons/hicolor").join(size).join("apps")))
        .flat_map(|folder| ["svg", "png"].map(|kind| folder.join(format!("{name}.{kind}"))))
        .find(|path| path.is_file());

    known.insert(String::from(name), (found.clone(), Instant::now()));

    found
}

/// The icon of the program a window belongs to.
pub fn app_icon(apps: &Apps, app_id: &str) -> Option<PathBuf> {
    find_app(apps, app_id).and_then(icon_of)
}

/// What a program calls itself, for the id its windows carry.
pub fn app_name(apps: &Apps, app_id: &str) -> Option<String> {
    find_app(apps, app_id).map(|app| String::from(app.name()))
}

/// The windows of the shell itself: an id for each, its symbol, and what it is called.
const OWN: [(&str, &str, &str, &str); 3] = [
    ("amend4-settings", crate::ui::icons::SETTINGS, "Settings", "Настройки"),
    ("amend4-tasks", crate::ui::icons::MONITORING, "Task manager", "Диспетчер задач"),
    ("amend4-tools", crate::ui::icons::CONSTRUCTION, "Tools", "Инструменты"),
];

/// Amane gives every window it opens its own id, and the title tells which one it is.
pub fn own_id(app_id: String, title: &str) -> String {
    match OWN.iter().find(|(_, _, english, russian)| app_id == "amane" && (title == *english || title == *russian)) {
        Some((id, ..)) => String::from(*id),
        None => app_id,
    }
}

/// The symbol of a window of ours.
pub fn own_symbol(app_id: &str) -> Option<&'static str> {
    OWN.iter().find(|(id, ..)| *id == app_id).map(|(_, symbol, ..)| *symbol)
}

/// What to call a window: by its program, or by its title when it is one of ours.
pub fn window_name(apps: &Apps, app_id: &str, title: &str) -> String {
    if let Some((_, _, english, russian)) = OWN.iter().find(|(id, ..)| *id == app_id) {
        return String::from(crate::i18n::t(english, russian));
    }

    if app_id == "amane" {
        return String::from(title);
    }

    app_name(apps, app_id).unwrap_or_else(|| String::from(app_id))
}

/// The words every installed program answers to, and what was found with them. The dock and the
/// task manager ask for the same few names again in every frame.
struct Index {
    /// Where the list was that this was made from. A new list is somewhere else.
    list: (*const DesktopApp, usize),
    since: Instant,
    /// The place in the list, and in small letters the icon, the program and the name.
    words: Vec<(usize, [String; 3])>,
    found: HashMap<String, Option<usize>>,
}

impl Index {
    /// An icon can also turn up later, so nothing is believed for longer than this.
    const LASTS: Duration = Duration::from_secs(60);

    fn new(apps: &[DesktopApp]) -> Self {
        let program = |exec: &str| {
            let first = exec.split_whitespace().next().unwrap_or("");

            first.rsplit('/').next().unwrap_or("").to_lowercase()
        };

        let words = apps
            .iter()
            .enumerate()
            .filter(|(_, app)| icon_of(app).is_some())
            .map(|(index, app)| (index, [app.icon().unwrap_or("").to_lowercase(), program(app.exec()), app.name().to_lowercase()]))
            .collect();

        Self { list: (apps.as_ptr(), apps.len()), since: Instant::now(), words, found: HashMap::new() }
    }

    fn fits(&self, apps: &[DesktopApp]) -> bool {
        self.list == (apps.as_ptr(), apps.len()) && self.since.elapsed() < Self::LASTS
    }

    fn find(&mut self, app_id: &str) -> Option<usize> {
        if let Some(known) = self.found.get(app_id) {
            return *known;
        }

        let found = best(&self.words, app_id);

        self.found.insert(String::from(app_id), found);

        found
    }
}

/// The program that answers best to a name.
fn best(words: &[(usize, [String; 3])], app_id: &str) -> Option<usize> {
    let wanted = app_id.to_lowercase();

    if wanted.is_empty() {
        return None;
    }

    // com.example.Editor also answers to "editor"
    let short = wanted.rsplit('.').next().unwrap_or(&wanted);

    let rank = |[icon, program, name]: &[String; 3]| match () {
        () if *icon == wanted => 5,
        () if *program == wanted => 4,
        () if *name == wanted => 3,
        () if icon == short || program == short => 2,
        () if name == short => 1,
        () => 0,
    };

    words
        .iter()
        .map(|(index, words)| (rank(words), words[2].len(), *index))
        .filter(|(rank, ..)| *rank > 0)
        // foot and "Foot Server" run the same program; the plain one has the shorter name
        .max_by_key(|(rank, long, _)| (*rank, std::cmp::Reverse(*long)))
        .map(|(.., index)| index)
}

fn find_app<'a>(apps: &'a Apps, app_id: &str) -> Option<&'a DesktopApp> {
    thread_local! {
        static INDEX: RefCell<Option<Index>> = const { RefCell::new(None) };
    }

    let list = apps.list();

    let place = INDEX.with_borrow_mut(|index| {
        if !index.as_ref().is_some_and(|index| index.fits(list)) {
            *index = Some(Index::new(list));
        }

        index.as_mut()?.find(app_id)
    });

    list.get(place?)
}

/// Starts a program that lives on by itself. What it prints stays out of the terminal the shell was
/// started from, and Ctrl+C there ends the shell but not the program.
pub fn start(command: &str) {
    let mut shell = Command::new("sh");

    shell.arg("-c").arg(dolphin::dressed(command).as_ref()).process_group(0);

    // the trust Jay has in the shell is not meant for what it starts
    if let Some(open) = env::var("WAYLAND_DISPLAY").ok().as_deref().and_then(|display| display.strip_suffix(windows::TRUSTED)) {
        shell.env("WAYLAND_DISPLAY", open);
    }

    match shell.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        // one that has finished stays behind until somebody asks how it ended
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(error) => eprintln!("amend4: could not start {command}: {error}"),
    }
}

/// Tells programs what an object on the session bus can do. Some of them ask for that before
/// anything else, and hang until they hear it.
pub fn describe(path: &str, interface: &str, members: &str) {
    let questions = Bus::session().methods(path, "org.freedesktop.DBus.Introspectable");

    let answer = format!("<node>\n  <interface name=\"{interface}\">{members}\n  </interface>\n</node>");

    std::thread::spawn(move || {
        for question in questions {
            question.reply(&arguments![answer.as_str()]);
        }
    });
}

/// The notifications themselves are amane's, which does not say what they can do.
pub fn describe_notifications() {
    const MEMBERS: &str = r#"
    <method name="Notify">
      <arg name="app_name" type="s" direction="in"/>
      <arg name="replaces_id" type="u" direction="in"/>
      <arg name="app_icon" type="s" direction="in"/>
      <arg name="summary" type="s" direction="in"/>
      <arg name="body" type="s" direction="in"/>
      <arg name="actions" type="as" direction="in"/>
      <arg name="hints" type="a{sv}" direction="in"/>
      <arg name="expire_timeout" type="i" direction="in"/>
      <arg name="id" type="u" direction="out"/>
    </method>
    <method name="CloseNotification"><arg name="id" type="u" direction="in"/></method>
    <method name="GetCapabilities"><arg name="capabilities" type="as" direction="out"/></method>
    <method name="GetServerInformation">
      <arg name="name" type="s" direction="out"/>
      <arg name="vendor" type="s" direction="out"/>
      <arg name="version" type="s" direction="out"/>
      <arg name="spec_version" type="s" direction="out"/>
    </method>
    <signal name="NotificationClosed"><arg name="id" type="u"/><arg name="reason" type="u"/></signal>
    <signal name="ActionInvoked"><arg name="id" type="u"/><arg name="action_key" type="s"/></signal>"#;

    describe("/org/freedesktop/Notifications", "org.freedesktop.Notifications", MEMBERS);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_window_finds_its_program() {
        let words = |icon: &str, program: &str, name: &str| [icon, program, name].map(String::from);

        let known = [
            (0, words("foot", "footclient", "foot client")),
            (2, words("foot", "foot", "foot")),
            (3, words("org.example.editor", "gedit", "text editor")),
            (7, words("browser", "chrome", "web")),
        ];

        let found = ["foot", "Foot", "org.example.Editor", "com.other.gedit", "Web", "nothing", ""].map(|name| super::best(&known, name));

        assert_eq!(found, [Some(2), Some(2), Some(3), Some(3), Some(7), None, None]);
    }

    #[test]
    fn quoting_survives_quotes() {
        assert_eq!(super::quote("it's $HOME"), r"'it'\''s $HOME'");
    }
}
