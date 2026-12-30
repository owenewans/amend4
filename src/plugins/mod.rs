//! Plugins written in Lua, from `~/.config/amend4/plugins`.
//!
//! Each one runs in a thread of its own with its own Lua, so one that hangs or fails leaves the
//! shell and the others alone. What it puts on the screen lies here, where the views read it, and
//! what is done to it goes back as an [`Event`].

mod host;
mod node;
pub mod scene;
mod view;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, SystemTime};

use amane::Service;
use inotify::{Inotify, WatchMask};
use serde_json::Value as Json;

pub use node::Icon;
pub use view::{color, panel, picture, sign, widget, widget_height};

use crate::config::{BarItem, Settings, WidgetKind, keep, write_atomically};
use crate::i18n::t;
use crate::paths;
use crate::services::held::shared;
use crate::services::notify::Note;
use crate::state::{Panel, Panels};
use crate::ui::icons;
use node::Node;

#[derive(Default)]
pub struct Plugins {
    pub list: Vec<Plugin>,
    /// Counts the starts, so what an old thread still has to say can be told from the new one.
    runs: u64,
}

#[derive(PartialEq, Clone, Debug)]
pub enum State {
    Off,
    Starting,
    Running,
    Failed,
}

pub struct Plugin {
    /// The name of its file, which is what the settings and the commands know it by.
    pub name: String,
    pub title: String,
    pub icon: Icon,
    pub state: State,
    /// The last thing that went wrong.
    pub error: String,
    pub options: Vec<Choice>,
    pub items: BTreeMap<String, Item>,
    pub commands: Vec<String>,
    /// What it draws over the screen.
    pub scenes: BTreeMap<String, scene::Scene>,
    path: PathBuf,
    changed: Vec<(PathBuf, SystemTime)>,
    launcher: Option<Launcher>,
    found: (String, Vec<Found>),
    listens: Vec<String>,
    sender: Option<Sender<Event>>,
    run: u64,
}

/// What a plugin puts into the bar, or on the desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub text: String,
    pub icon: Icon,
    pub label: String,
    pub color: String,
    pub active: bool,
    pub visible: bool,
    pub progress: Option<f32>,
    /// How wide its panel is, when it has one.
    pub panel: Option<f32>,
    /// It is a widget on the desktop, and its panel is what is seen of it there.
    pub desktop: bool,
    pub clicks: bool,
    pub scrolls: bool,
    node: Option<Node>,
}

impl Default for Item {
    fn default() -> Self {
        Self {
            name: String::new(),
            text: String::new(),
            icon: Icon::None,
            label: String::new(),
            color: String::new(),
            active: false,
            visible: true,
            progress: None,
            panel: None,
            desktop: false,
            clicks: false,
            scrolls: false,
            node: None,
        }
    }
}

/// A setting a plugin has.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub kind: ChoiceKind,
    usual: Json,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChoiceKind {
    Switch,
    Number { least: f64, most: f64, step: f64 },
    Text,
    /// What is saved, and what it is called.
    List(Vec<(String, String)>),
    /// A font of the system by its name, or nothing.
    Font,
}

#[derive(Clone)]
struct Launcher {
    prefix: String,
}

#[derive(Clone)]
pub struct Found {
    pub title: String,
    pub detail: String,
    pub icon: Icon,
}

pub enum Event {
    /// A click on an item, with the name of the button.
    Press(String, &'static str),
    Scroll(String, f32),
    /// Something in the panel of an item was used.
    Act(String, usize, Json),
    /// The panel of an item came up.
    Opened,
    /// What a program or an address answered.
    Answer(u64, Vec<Json>),
    Command(Vec<String>, Sender<String>),
    Search(String),
    Chosen(usize),
    Signal(&'static str, Json),
    Stop,
}

pub fn folder() -> PathBuf {
    paths::config_file().with_file_name("plugins")
}

/// The folder as people write it.
pub fn folder_text() -> String {
    let folder = folder();

    folder.strip_prefix(paths::home()).map_or_else(|_| folder.display().to_string(), |inside| format!("~/{}", inside.display()))
}

/// Plugins that come along: the name, the icon, the title and the code.
pub const EXAMPLES: [(&str, &str, &str, &str); 5] = [
    ("2fa", icons::ENCRYPTED, "2FA", include_str!("../../plugins/2fa.lua")),
    ("amneziawg", icons::VPN_KEY, "AmneziaWG", include_str!("../../plugins/amneziawg.lua")),
    ("newyear", icons::CELEBRATION, "New Year", include_str!("../../plugins/newyear.lua")),
    ("pomodoro", icons::TIMER, "Pomodoro", include_str!("../../plugins/pomodoro.lua")),
    ("updates", icons::UPDATE, "Updates", include_str!("../../plugins/updates.lua")),
];

/// Puts one of the plugins that come along into the folder, where it can be changed.
pub fn add(name: &str) {
    let Some((_, _, _, code)) = EXAMPLES.iter().find(|(known, ..)| *known == name) else {
        return;
    };

    let path = folder().join(format!("{name}.lua"));

    if path.exists() {
        return;
    }

    if let Err(error) = write_atomically(&path, code) {
        eprintln!("amend4: could not add the plugin {name}: {error}");
    }

    std::thread::spawn(rescan);
}

/// What the plugins that come along were in earlier versions, by the sums of their code.
const EARLIER: [(&str, u64); 7] = [
    ("2fa", 0x2e3b45a1c7c8002b),
    ("amneziawg", 0x1868fdaa84e5279d),
    ("amneziawg", 0xe6895f230536383b),
    ("newyear", 0x616a0a9bbd6da8a2),
    ("newyear", 0xc89072543cf77d31),
    ("pomodoro", 0x9e309158868c914d),
    ("updates", 0xe662c692151f4e9b),
];

/// A sum that tells one text from another (FNV-1a).
fn sum(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |sum, byte| (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Brings the plugins that were added from here up to date, unless somebody has changed them.
fn renew() {
    for (name, _, _, code) in EXAMPLES {
        let path = folder().join(format!("{name}.lua"));

        let old = fs::read_to_string(&path).is_ok_and(|kept| EARLIER.contains(&(name, sum(&kept))));

        if old && let Err(error) = write_atomically(&path, code) {
            eprintln!("amend4: could not bring the plugin {name} up to date: {error}");
        }
    }
}

shared!(Plugins);

impl Service for Plugins {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        std::thread::spawn(host::watch);

        renew();
        rescan();

        let folder = folder();

        // without a folder there is nothing to watch, and making one is up to the user
        while !folder.is_dir() {
            std::thread::sleep(Duration::from_secs(10));
        }

        rescan();

        loop {
            let Ok(mut inotify) = Inotify::init() else {
                return;
            };

            let mask = WatchMask::CLOSE_WRITE | WatchMask::MOVE | WatchMask::CREATE | WatchMask::DELETE;

            let inside = fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir());

            for watched in std::iter::once(folder.clone()).chain(inside) {
                let _ = inotify.watches().add(watched, mask);
            }

            let mut buffer = [0; 4096];

            if inotify.read_events_blocking(&mut buffer).is_err() {
                return;
            }

            // an editor writes a file in several steps
            std::thread::sleep(Duration::from_millis(250));

            rescan();
        }
    }
}

/// The plugins there are: `name.lua`, or a folder with an `init.lua`.
fn installed() -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();

            let script = if path.is_dir() { path.join("init.lua") } else { path.clone() };

            let name = path.file_stem()?.to_str().map(String::from)?;

            let good = !name.is_empty() && name.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_".contains(letter));

            (good && script.is_file() && script.extension().is_some_and(|kind| kind == "lua")).then_some((name, script))
        })
        .collect();

    found.sort();

    found
}

/// When each file a plugin is made of was last saved.
fn stamps(script: &Path) -> Vec<(PathBuf, SystemTime)> {
    let time = |path: &Path| fs::metadata(path).and_then(|data| data.modified()).unwrap_or(SystemTime::UNIX_EPOCH);

    if script.file_name().is_none_or(|name| name != "init.lua") {
        return vec![(script.to_path_buf(), time(script))];
    }

    let mut files: Vec<(PathBuf, SystemTime)> = script
        .parent()
        .and_then(|folder| fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "lua" || kind == "wgsl"))
        .map(|path| (path.clone(), time(&path)))
        .collect();

    files.sort();

    files
}

/// Starts what is new, starts again what was edited, and stops what is gone or switched off.
pub fn rescan() {
    let off = Settings::read().config.plugins.off.clone();

    let installed: Vec<_> = installed()
        .into_iter()
        .map(|(name, script)| {
            let stamps = stamps(&script);

            (name, script, stamps)
        })
        .collect();

    let mut plugins = Plugins::write();

    plugins.list.retain(|plugin| {
        let stays = installed.iter().any(|(name, script, _)| *name == plugin.name && *script == plugin.path);

        if !stays {
            plugin.send(Event::Stop);
        }

        stays
    });

    for (name, script, stamps) in installed {
        let wanted = !off.contains(&name);

        let at = plugins.list.iter().position(|plugin| plugin.name == name).unwrap_or_else(|| {
            plugins.list.push(Plugin::new(&name, &script));

            plugins.list.len() - 1
        });

        let known = &plugins.list[at];

        if (known.state != State::Off) == wanted && (!wanted || known.changed == stamps) {
            continue;
        }

        known.send(Event::Stop);

        let mut fresh = Plugin::new(&name, &script);

        // the title stays readable in the settings while the plugin is off
        (fresh.title, fresh.icon) = (known.title.clone(), known.icon.clone());

        if wanted {
            plugins.runs += 1;

            let (sender, events) = channel();

            fresh.state = State::Starting;
            fresh.changed = stamps;
            fresh.run = plugins.runs;
            fresh.sender = Some(sender.clone());

            host::start(name, script, fresh.run, sender, events);
        }

        plugins.list[at] = fresh;
    }

    plugins.list.sort_by(|one, other| one.name.cmp(&other.name));
}

/// Starts every plugin again.
pub fn reload() {
    for plugin in &mut Plugins::write().list {
        plugin.changed.clear();
    }

    std::thread::spawn(rescan);
}

/// Moves a plugin to the trash, and takes what the settings keep about it out of them.
pub fn remove(name: &str) {
    let Some((_, script)) = installed().into_iter().find(|(known, _)| known == name) else {
        return;
    };

    // a folder goes as a whole
    let folder = script.file_name().is_some_and(|file| file == "init.lua").then(|| script.parent()).flatten();

    if let Err(error) = paths::trash(folder.unwrap_or(&script)) {
        Note::new(t("The plugin could not be deleted", "Не удалось удалить плагин"), &error.to_string()).symbol(icons::EXTENSION).send();

        return;
    }

    let name = String::from(name);

    Settings::change(|config| {
        let own = format!("{name}/");

        let stays = |item: &BarItem| !matches!(item, BarItem::Plugin(item) if item.starts_with(&own));

        for items in [&mut config.bar.left, &mut config.bar.center, &mut config.bar.right] {
            items.retain(stays);
        }

        config.widgets.retain(|placement| !matches!(placement.kind, WidgetKind::Plugin(widget) if widget.starts_with(&own)));

        config.plugins.off.retain(|known| *known != name);
        config.plugins.placed.retain(|item| !item.starts_with(&own));
        config.plugins.options.remove(&name);
    });

    std::thread::spawn(rescan);
}

pub fn switch(name: &str, on: bool) {
    let name = String::from(name);

    Settings::change(|config| {
        config.plugins.off.retain(|known| *known != name);

        if !on {
            config.plugins.off.push(name);
        }
    });

    std::thread::spawn(rescan);
}

impl Plugin {
    fn new(name: &str, script: &Path) -> Self {
        Self {
            name: String::from(name),
            title: String::from(name),
            icon: Icon::None,
            state: State::Off,
            error: String::new(),
            options: Vec::new(),
            items: BTreeMap::new(),
            commands: Vec::new(),
            scenes: BTreeMap::new(),
            path: script.to_path_buf(),
            changed: Vec::new(),
            launcher: None,
            found: Default::default(),
            listens: Vec::new(),
            sender: None,
            run: 0,
        }
    }

    // a plugin that has ended is not there to be told
    fn send(&self, event: Event) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(event);
        }
    }
}

impl Plugins {
    fn named(&self, name: &str) -> Option<&Plugin> {
        self.list.iter().find(|plugin| plugin.name == name)
    }

    /// A bar item by its whole name, `plugin/item`.
    pub fn item(&self, name: &str) -> Option<&Item> {
        let (plugin, item) = name.split_once('/')?;

        self.named(plugin)?.items.get(item)
    }

    /// The names of all bar items, as the bar knows them.
    pub fn items(&self) -> Vec<BarItem> {
        let names = |plugin: &Plugin| {
            let items = plugin.items.iter().filter(|(_, item)| !item.desktop);

            items.map(|(item, _)| BarItem::plugin(&format!("{}/{item}", plugin.name))).collect()
        };

        self.list.iter().flat_map(|plugin| -> Vec<BarItem> { names(plugin) }).collect()
    }
}

/// Tells the plugin of an item what was done to it.
pub fn send(name: &str, event: impl FnOnce(String) -> Event) {
    let Some((plugin, item)) = name.split_once('/') else {
        return;
    };

    if let Some(plugin) = Plugins::read().named(plugin) {
        plugin.send(event(String::from(item)));
    }
}

pub fn item_name(name: &str) -> String {
    match Plugins::read().item(name) {
        Some(item) if !item.name.is_empty() => item.name.clone(),
        _ => {
            let plugin = name.split('/').next().unwrap_or(name);

            Plugins::read().named(plugin).map_or_else(|| String::from(plugin), |plugin| plugin.title.clone())
        }
    }
}

pub fn item_symbol(name: &str) -> String {
    match Plugins::read().item(name) {
        Some(Item { icon: Icon::Symbol(symbol), .. }) => symbol.clone(),
        _ => String::from(icons::EXTENSION),
    }
}

/// The value of a setting of a plugin.
pub fn option(plugin: &str, choice: &Choice) -> Json {
    let saved = Settings::read().config.plugins.options.get(plugin).and_then(|options| options.get(&choice.id)).cloned();

    // the plugin may have changed its mind about what kind of setting it is
    let fits = |value: &Json| match &choice.kind {
        ChoiceKind::Switch => value.is_boolean(),
        ChoiceKind::Number { .. } => value.is_number(),
        ChoiceKind::Text => value.is_string(),
        ChoiceKind::Font => value.as_str().is_some_and(|name| name.is_empty() || crate::fonts::families().iter().any(|known| known == name)),
        ChoiceKind::List(list) => list.iter().any(|(known, _)| value.as_str() == Some(known)),
    };

    saved.filter(fits).unwrap_or_else(|| choice.usual.clone())
}

pub fn set_option(plugin: &str, id: &str, value: Json) {
    Settings::change(|config| {
        config.plugins.options.entry(String::from(plugin)).or_default().insert(String::from(id), value.clone());
    });

    if let Some(known) = Plugins::read().named(plugin) {
        known.send(Event::Signal("options", serde_json::json!({ "id": id, "value": value })));
    }
}

/// Opens the panel of an item, on the monitor in use when no other is named.
pub fn show_panel(name: &str, open: bool) {
    let name = keep(name);

    if open {
        Panels::show(Panel::Plugin(name), &crate::state::focused_output());
    } else if Panels::read().is_open(Panel::Plugin(name)) {
        Panels::close();
    }
}

/// Runs a command of a plugin and waits for what it says.
pub fn command(name: &str, words: &[String]) -> String {
    let answer = {
        let plugins = Plugins::read();

        let Some(plugin) = plugins.named(name) else {
            let names: Vec<&str> = plugins.list.iter().map(|plugin| plugin.name.as_str()).collect();

            return format!("no such plugin, there are: {}", names.join(", "));
        };

        if words.first().is_none_or(|word| !plugin.commands.contains(word)) {
            return format!("no such command, there are: {}", plugin.commands.join(", "));
        }

        let (sender, answer) = channel();

        plugin.send(Event::Command(words.to_vec(), sender));

        answer
    };

    answer.recv_timeout(Duration::from_secs(1)).unwrap_or_else(|_| String::from("the plugin does not answer"))
}

/// One line for each plugin, for the terminal.
pub fn told() -> String {
    let plugins = Plugins::read();

    if plugins.list.is_empty() {
        return format!("no plugins in {}", folder().display());
    }

    let lines = plugins.list.iter().map(|plugin| {
        let state = match plugin.state {
            State::Off => "off",
            State::Starting => "starting",
            State::Running => "on",
            State::Failed => "failed",
        };

        let error = if plugin.error.is_empty() { String::new() } else { format!("  {}", plugin.error) };

        format!("{:<20} {state}{error}", plugin.name)
    });

    lines.collect::<Vec<_>>().join("\n")
}

/// Asks the plugins that take part in the launcher for what fits.
pub fn search(query: &str) {
    for plugin in &Plugins::read().list {
        if let Some(asked) = plugin.asked(query) {
            plugin.send(Event::Search(asked));
        }
    }
}

impl Plugin {
    /// What a query means for this plugin: all of it, or what comes after its own word.
    fn asked(&self, query: &str) -> Option<String> {
        let launcher = self.launcher.as_ref()?;

        if launcher.prefix.is_empty() {
            return (!query.trim().is_empty()).then(|| String::from(query.trim()));
        }

        let rest = query.trim_start().strip_prefix(launcher.prefix.as_str())?;

        (rest.is_empty() || rest.starts_with(' ')).then(|| String::from(rest.trim()))
    }
}

/// What the plugins found for a query. The flag says that one of them was asked by its own word.
pub fn found(query: &str) -> (bool, Vec<(String, usize, Found)>) {
    let mut alone = false;
    let mut all = Vec::new();

    for plugin in &Plugins::read().list {
        let Some(asked) = plugin.asked(query) else {
            continue;
        };

        alone |= plugin.launcher.as_ref().is_some_and(|launcher| !launcher.prefix.is_empty());

        // while more is typed, the last answer stays until the next one is there
        if asked.starts_with(&plugin.found.0) || plugin.found.0.starts_with(&asked) {
            all.extend(plugin.found.1.iter().enumerate().map(|(index, found)| (plugin.name.clone(), index, found.clone())));
        }
    }

    (alone, all)
}

pub fn choose(plugin: &str, index: usize) {
    if let Some(plugin) = Plugins::read().named(plugin) {
        plugin.send(Event::Chosen(index));
    }
}

/// Tells every plugin that listens for it that something has changed.
fn tell(signal: &'static str, value: &Json) {
    for plugin in &Plugins::read().list {
        if plugin.listens.iter().any(|known| known == signal) {
            plugin.send(Event::Signal(signal, value.clone()));
        }
    }
}

/// What the settings file keeps about the plugins.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PluginSettings {
    pub off: Vec<String>,
    /// Bar items that have been put into the bar once. After that their place is up to the user.
    pub placed: Vec<String>,
    pub options: BTreeMap<String, BTreeMap<String, Json>>,
}

type Values = HashMap<&'static str, Json>;
