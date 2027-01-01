//! Data the views read. Slow work, like the network, always happens outside the locks.

pub mod account;
pub mod awake;
pub mod brightness;
pub mod calc;
pub mod capture;
pub mod casts;
pub mod chooser;
pub mod clipboard;
pub mod clock;
pub mod codes;
pub mod devices;
pub mod digest;
pub mod discord;
pub mod drives;
pub mod emoji;
pub mod files;
pub mod finger;
pub mod held;
pub mod frames;
pub mod glyph;
pub mod greet;
pub mod idle;
pub mod kdl;
pub mod layout;
pub mod locking;
pub mod marks;
pub mod movie;
pub mod network;
pub mod niri;
pub mod notify;
pub mod overview;
pub mod packed;
pub mod password;
pub mod places;
pub mod player;
pub mod pointer;
pub mod portal;
pub mod processes;
pub mod root;
pub mod scenery;
pub mod screens;
pub mod session;
pub mod share;
pub mod sharing;
pub mod snapshots;
pub mod socket;
pub mod sound;
pub mod stats;
pub mod strays;
pub mod timers;
pub mod todo;
pub mod toggles;
pub mod toplevels;
pub mod track;
pub mod tray;
pub mod visualizer;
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
use std::time::{Duration, Instant};

use amane::{Apps, Bus, DesktopApp, arguments};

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
pub fn icon_of(app: &DesktopApp) -> Option<PathBuf> {
    app.icon_path().map(PathBuf::from)
}

/// The program of an id like org.example.Program. Telegram calls itself org.telegram.desktop.
pub fn short_id(id: &str) -> &str {
    id.trim_end_matches(".desktop").rsplit('.').next().unwrap_or(id)
}

/// Whether two ids mean the same program: "org.gnome.Nautilus" and "nautilus" do.
pub fn same_app(first: &str, second: &str) -> bool {
    short_id(first).to_lowercase() == short_id(second).to_lowercase()
}

/// The icon of an installed program that is in the menus.
pub fn menu_icon(apps: &Apps, app_id: &str) -> Option<PathBuf> {
    find_app(apps, app_id).and_then(icon_of)
}

/// The icon of the program a window belongs to.
pub fn app_icon(apps: &Apps, app_id: &str) -> Option<PathBuf> {
    menu_icon(apps, app_id).or_else(|| strays::find(app_id).icon)
}

/// What a program calls itself, for the id its windows carry.
pub fn app_name(apps: &Apps, app_id: &str) -> Option<String> {
    find_app(apps, app_id).map(|app| String::from(app.name())).or_else(|| strays::find(app_id).name)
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

    app_name(apps, app_id).unwrap_or_else(|| {
        let nameless = app_id.is_empty() || app_id.starts_with(STEAM);

        String::from(if nameless && !title.is_empty() { title } else { app_id })
    })
}

/// How the windows of games from Steam begin, before the number of the game. Its icon has the same
/// number, and so does the entry in the menus, if there is one.
const STEAM: &str = "steam_app_";

/// The name of the icon of a game from Steam.
pub fn game_icon(app_id: &str) -> Option<String> {
    app_id.strip_prefix(STEAM).map(|number| format!("steam_icon_{number}"))
}

/// The words every installed program answers to, and what was found with them. The dock and the
/// task manager ask for the same few names again in every frame.
struct Index {
    /// Where the list was that this was made from. A new list is somewhere else.
    list: (*const DesktopApp, usize),
    since: Instant,
    /// The place in the list, and in small letters what it answers to.
    words: Vec<(usize, Words)>,
    found: HashMap<String, Option<usize>>,
}

#[derive(Default)]
struct Words {
    id: String,
    class: String,
    icon: String,
    program: String,
    name: String,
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
            .map(|(index, app)| {
                let words = Words {
                    id: app.id().to_lowercase(),
                    class: app.class().unwrap_or("").to_lowercase(),
                    icon: app.icon().unwrap_or("").to_lowercase(),
                    program: program(app.exec()),
                    name: app.name().to_lowercase(),
                };

                (index, words)
            })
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
fn best(words: &[(usize, Words)], app_id: &str) -> Option<usize> {
    let wanted = game_icon(app_id).unwrap_or_else(|| app_id.to_lowercase());

    if wanted.is_empty() {
        return None;
    }

    // com.example.Editor also answers to "editor"
    let short = short_id(&wanted);

    let rank = |Words { id, class, icon, program, name }: &Words| match () {
        () if *class == wanted => 7,
        () if *id == wanted => 6,
        () if *icon == wanted => 5,
        () if *program == wanted => 4,
        () if *name == wanted => 3,
        () if icon == short || program == short || short_id(id) == short => 2,
        () if name == short => 1,
        () => 0,
    };

    words
        .iter()
        .map(|(index, words)| (rank(words), words.name.len(), *index))
        .filter(|(rank, ..)| *rank > 0)
        // foot and "Foot Server" run the same program; the plain one has the shorter name
        .max_by_key(|(rank, long, _)| (*rank, std::cmp::Reverse(*long)))
        .map(|(.., index)| index)
}

pub fn find_app<'a>(apps: &'a Apps, app_id: &str) -> Option<&'a DesktopApp> {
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

    shell.arg("-c").arg(command).process_group(0);

    // GTK and Qt ask for files through the portal when they are told to
    if sharing::files_lead_here() {
        for (name, value) in [("GTK_USE_PORTAL", "1"), ("QT_QPA_PLATFORMTHEME", "xdgdesktopportal")] {
            if env::var_os(name).is_none() {
                shell.env(name, value);
            }
        }
    }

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

/// How the terminals are told what to run.
const TERMINALS: [&[&str]; 8] = [
    &["kitty"],
    &["alacritty", "-e"],
    &["foot"],
    &["ghostty", "-e"],
    &["wezterm", "start", "--always-new-process", "--"],
    &["konsole", "-e"],
    &["gnome-terminal", "--wait", "--"],
    &["xterm", "-e"],
];

/// The first terminal there is, with the words that come before a command.
pub fn terminal() -> Option<&'static [&'static str]> {
    TERMINALS.into_iter().find(|words| has(words[0]))
}

/// Starts an installed program, one without a window of its own in a terminal.
pub fn open(app: &DesktopApp) {
    match terminal().filter(|_| app.terminal()) {
        Some(words) => start(&format!("{} sh -c {}", words.join(" "), quote(app.exec()))),
        None => start(app.exec()),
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
        let words = |icon: &str, program: &str, name: &str| {
            let [icon, program, name] = [icon, program, name].map(String::from);

            super::Words { icon, program, name, ..super::Words::default() }
        };

        let known = [
            (0, words("foot", "footclient", "foot client")),
            (2, words("foot", "foot", "foot")),
            (3, words("org.example.editor", "gedit", "text editor")),
            (7, words("browser", "chrome", "web")),
            (8, super::Words { id: String::from("chrome-abc-default"), class: String::from("crx_abc"), ..words("abc", "chrome", "a page") }),
            (9, super::Words { id: String::from("telegram"), ..words("chat", "chat-program", "messages") }),
            (12, words("steam_icon_620", "steam", "a game")),
        ];

        let found = |name: &str| super::best(&known, name);

        assert_eq!(["foot", "Foot", "org.example.Editor", "com.other.gedit"].map(found), [Some(2), Some(2), Some(3), Some(3)]);
        assert_eq!(["Web", "chrome", "chrome-abc-Default", "crx_abc"].map(found), [Some(7), Some(7), Some(8), Some(8)]);
        assert_eq!(["org.telegram.desktop", "steam_app_620", "steam_app_621"].map(found), [Some(9), Some(12), None]);
        assert_eq!(["nothing", ""].map(found), [None, None]);
    }

    #[test]
    fn ids_of_the_same_program_are_the_same() {
        assert!(super::same_app("org.gnome.Nautilus", "nautilus"));
        assert!(super::same_app("org.telegram.desktop", "Telegram"));
        assert!(!super::same_app("org.telegram.desktop", "org.example.desktop"));
    }

    #[test]
    fn quoting_survives_quotes() {
        assert_eq!(super::quote("it's $HOME"), r"'it'\''s $HOME'");
    }
}
