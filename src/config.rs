//! Everything the user can change, kept in one JSON file and reloaded when it is edited by hand.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use amane::Service;
use serde::{Deserialize, Serialize};

use crate::paths;
use crate::plugins::PluginSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Language {
    /// Follows the system.
    Auto,
    #[default]
    English,
    Russian,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Variant {
    Neutral,
    #[default]
    TonalSpot,
    Content,
    Fidelity,
    Vibrant,
    Expressive,
    FruitSalad,
    Rainbow,
    Monochrome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Edge {
    #[default]
    Top,
    Bottom,
}

/// How the bar meets the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BarStyle {
    /// Full width, with concave corners where it meets the wallpaper.
    #[default]
    Hug,
    /// Full width with a straight edge.
    Panel,
    /// Detached and rounded.
    Float,
    /// Three separate pieces.
    Islands,
    /// Only the middle has a background and hangs from the edge.
    Notch,
    /// Left and right pieces grow out of the corners.
    SplitHug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Numerals {
    Kanji,
    #[default]
    Arabic,
    Dots,
}

/// The same name for as long as the shell runs, which is fine for the few there are.
pub fn keep(name: &str) -> &'static str {
    static KNOWN: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);

    known.get(name).copied().unwrap_or_else(|| {
        let name: &'static str = Box::leak(Box::from(name));

        known.insert(name);

        name
    })
}

/// Something that can stand in the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BarItem {
    Launcher,
    Workspaces,
    ActiveWindow,
    Weather,
    Resources,
    Media,
    Visualizer,
    Screenshot,
    Record,
    Picker,
    Wallpapers,
    Tray,
    Layout,
    Volume,
    Network,
    Bluetooth,
    Battery,
    Clock,
    Notifications,
    Settings,
    Power,
    /// One that a plugin brings, as `plugin/item`.
    Plugin(&'static str),
}

impl BarItem {
    /// All the built-in ones, as they are called in the settings file.
    pub const ALL: [(BarItem, &'static str); 21] = [
        (BarItem::Launcher, "launcher"),
        (BarItem::Workspaces, "workspaces"),
        (BarItem::ActiveWindow, "active-window"),
        (BarItem::Weather, "weather"),
        (BarItem::Resources, "resources"),
        (BarItem::Media, "media"),
        (BarItem::Visualizer, "visualizer"),
        (BarItem::Screenshot, "screenshot"),
        (BarItem::Record, "record"),
        (BarItem::Picker, "picker"),
        (BarItem::Wallpapers, "wallpapers"),
        (BarItem::Tray, "tray"),
        (BarItem::Layout, "layout"),
        (BarItem::Volume, "volume"),
        (BarItem::Network, "network"),
        (BarItem::Bluetooth, "bluetooth"),
        (BarItem::Battery, "battery"),
        (BarItem::Clock, "clock"),
        (BarItem::Notifications, "notifications"),
        (BarItem::Settings, "settings"),
        (BarItem::Power, "power"),
    ];

    pub fn plugin(name: &str) -> Self {
        BarItem::Plugin(keep(name))
    }

    pub fn key(self) -> String {
        match self {
            BarItem::Plugin(name) => format!("plugin:{name}"),
            _ => Self::ALL.iter().find(|(item, _)| *item == self).map(|(_, key)| String::from(*key)).unwrap_or_default(),
        }
    }

    /// What a name in the settings file stands for. Older names can stand for several.
    fn named(key: &str) -> Vec<Self> {
        if let Some(name) = key.strip_prefix("plugin:") {
            return vec![Self::plugin(name)];
        }

        match key {
            "actions" => vec![BarItem::Screenshot, BarItem::Record, BarItem::Picker, BarItem::Wallpapers],
            "tools" => vec![BarItem::Settings],
            _ => Self::ALL.iter().filter(|(_, known)| *known == key).map(|(item, _)| *item).collect(),
        }
    }
}

fn items_to_text<S: serde::Serializer>(items: &[BarItem], to: S) -> Result<S::Ok, S::Error> {
    to.collect_seq(items.iter().map(|item| item.key()))
}

fn items_from_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<BarItem>, D::Error> {
    let keys = Vec::<String>::deserialize(from)?;

    Ok(keys
        .iter()
        .flat_map(|key| {
            let items = BarItem::named(key);

            if items.is_empty() {
                eprintln!("amend4: no bar item is called \"{key}\"");
            }

            items
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Transition {
    #[default]
    Grow,
    Fade,
    Slide,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetKind {
    Clock,
    Media,
    Weather,
    Calendar,
    Resources,
    Todo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    #[default]
    Off,
    Launcher,
    Control,
    Media,
    Wallpapers,
    Notifications,
    Windows,
}

/// What the border around the screen is painted with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrameColor {
    /// The bar and the border are one piece.
    #[default]
    Bar,
    Black,
    Accent,
}

/// How the load widget draws a share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoadStyle {
    /// Rings with a rippling edge.
    #[default]
    Rings,
    /// Cards that fill up like a glass.
    Liquid,
}

/// Where colours run into each other. Everything else is flat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gradients {
    Off,
    /// Only the sky of the weather.
    #[default]
    Weather,
    /// The cards on the desktop and the panels as well.
    Cards,
}

/// How fast things move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pace {
    Slow,
    #[default]
    Normal,
    Fast,
}

/// Where notifications come up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    Left,
    Center,
    #[default]
    Right,
}

/// Where a desktop widget sits, as a distance from the nearest screen corner, so a layout made
/// on one monitor still makes sense on another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub kind: WidgetKind,
    pub shown: bool,
    pub anchor: Anchor,
    pub x: f32,
    pub y: f32,
    #[serde(default = "whole")]
    pub scale: f32,
}

fn whole() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub edge: Edge,
    pub style: BarStyle,
    /// Background opacity in percent.
    pub opacity: u8,
    pub numerals: Numerals,
    /// Workspaces always shown, even when they do not exist yet.
    pub workspaces: u32,
    /// The date next to the time.
    pub date: bool,
    /// The names that come up when the pointer rests on a button.
    pub labels: bool,
    #[serde(serialize_with = "items_to_text", deserialize_with = "items_from_text")]
    pub left: Vec<BarItem>,
    #[serde(serialize_with = "items_to_text", deserialize_with = "items_from_text")]
    pub center: Vec<BarItem>,
    #[serde(serialize_with = "items_to_text", deserialize_with = "items_from_text")]
    pub right: Vec<BarItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    /// How thick the border around the screen is, 0 for none.
    pub width: f32,
    pub radius: f32,
    pub color: FrameColor,
}

/// What cards and panels are made of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Surface {
    /// In percent.
    pub opacity: u8,
    /// The wallpaper shows through blurred.
    pub blur: bool,
    pub gradients: Gradients,
    pub shadows: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub mode: Mode,
    pub variant: Variant,
    /// A colour to build the palette from instead of the wallpaper.
    pub accent: String,
    /// Which of the colours found in the wallpaper the palette is built from, the first is 0.
    pub pick: usize,
    /// The name of a ready-made scheme, empty to follow the wallpaper.
    pub scheme: String,
    /// Tell GTK and portal apps about light and dark.
    pub sync_apps: bool,
    /// Runs after the palette files are written.
    pub hook: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wallpaper {
    pub path: String,
    pub folder: String,
    pub transition: Transition,
    /// Minutes between random wallpapers, 0 to keep the current one.
    pub rotate: u32,
    /// Off when another program draws the wallpaper.
    pub draw: bool,
    pub favourites: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Weather {
    pub city: String,
    pub fahrenheit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notify {
    pub seconds: u32,
    pub quiet: bool,
    pub side: Side,
}

/// Screenshots and recordings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capture {
    pub folder: String,
    pub videos: String,
    /// Copied screenshots are saved to the folder as well.
    pub keep: bool,
    /// Takes the picture as soon as an area is chosen.
    pub instant: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Corners {
    pub top_left: Corner,
    pub top_right: Corner,
    pub bottom_left: Corner,
    pub bottom_right: Corner,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    pub shown: bool,
    /// Slides away until the pointer comes to the edge.
    pub hide: bool,
    /// A button for the launcher in front of the programs.
    pub launcher: bool,
    /// How large the icons are.
    pub size: f32,
    pub pinned: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Language,
    pub scale: f32,
    pub motion: bool,
    pub pace: Pace,
    /// The load rings and the song line on the desktop ripple for as long as they can be seen.
    pub waves: bool,
    /// They go on when windows cover the desktop.
    pub waves_covered: bool,
    pub load_style: LoadStyle,
    /// Program icons in the colours of the theme.
    pub tint_icons: bool,
    pub surface: Surface,
    pub clock_24h: bool,
    pub monday_first: bool,
    pub search_url: String,
    pub lyrics: bool,
    pub bar: Bar,
    pub frame: Frame,
    pub theme: ThemeConfig,
    pub wallpaper: Wallpaper,
    pub weather: Weather,
    pub notifications: Notify,
    pub capture: Capture,
    pub corners: Corners,
    pub dock: Dock,
    pub plugins: PluginSettings,
    pub widgets: Vec<Placement>,
}

impl Default for Bar {
    fn default() -> Self {
        use BarItem::*;

        Self {
            edge: Edge::Top,
            style: BarStyle::Hug,
            opacity: 100,
            numerals: Numerals::Arabic,
            workspaces: 5,
            date: true,
            labels: true,
            left: vec![Launcher, Workspaces, ActiveWindow],
            center: vec![Media],
            right: vec![
                Resources,
                Screenshot,
                Record,
                Picker,
                Wallpapers,
                Tray,
                Layout,
                Network,
                Bluetooth,
                Volume,
                Battery,
                Clock,
                Notifications,
                Settings,
                Power,
            ],
        }
    }
}

impl Bar {
    /// Takes an item out of wherever it is, and puts it in front of what stands at `place` in one
    /// of the three parts. No part means it is not shown.
    pub fn put(&mut self, item: BarItem, to: Option<(usize, usize)>) {
        for list in [&mut self.left, &mut self.center, &mut self.right] {
            list.retain(|known| *known != item);
        }

        let Some((part, place)) = to else {
            return;
        };

        let list = match part {
            0 => &mut self.left,
            1 => &mut self.center,
            _ => &mut self.right,
        };

        list.insert(place.min(list.len()), item);
    }

    pub fn holds(&self, item: BarItem) -> bool {
        [&self.left, &self.center, &self.right].iter().any(|list| list.contains(&item))
    }
}

impl Default for Surface {
    fn default() -> Self {
        Self { opacity: 100, blur: true, gradients: Gradients::Weather, shadows: true }
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self { width: 0.0, radius: 24.0, color: FrameColor::Bar }
    }
}

impl Default for Wallpaper {
    fn default() -> Self {
        Self {
            path: String::new(),
            folder: String::from("~/Pictures/Wallpapers"),
            transition: Transition::Grow,
            rotate: 0,
            draw: true,
            favourites: Vec::new(),
        }
    }
}

impl Default for Notify {
    fn default() -> Self {
        Self { seconds: 5, quiet: false, side: Side::Right }
    }
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            folder: String::from("~/Pictures/Screenshots"),
            videos: String::from("~/Videos/Recordings"),
            keep: true,
            instant: false,
        }
    }
}

impl Default for Dock {
    fn default() -> Self {
        let pinned = ["kitty", "firefox", "org.gnome.Nautilus"];

        Self { shown: false, hide: false, launcher: true, size: 40.0, pinned: pinned.map(String::from).to_vec() }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: Language::English,
            scale: 1.0,
            motion: true,
            pace: Pace::Normal,
            waves: true,
            waves_covered: false,
            load_style: LoadStyle::Rings,
            tint_icons: false,
            surface: Surface::default(),
            clock_24h: true,
            monday_first: true,
            search_url: String::from("https://duckduckgo.com/?q="),
            lyrics: true,
            bar: Bar::default(),
            frame: Frame::default(),
            theme: ThemeConfig::default(),
            wallpaper: Wallpaper::default(),
            weather: Weather::default(),
            notifications: Notify::default(),
            capture: Capture::default(),
            corners: Corners::default(),
            dock: Dock::default(),
            plugins: PluginSettings::default(),
            widgets: default_widgets(),
        }
    }
}

pub fn default_widgets() -> Vec<Placement> {
    let place = |kind, shown, anchor, x, y| Placement { kind, shown, anchor, x, y, scale: 1.0 };

    vec![
        place(WidgetKind::Weather, true, Anchor::TopRight, 24.0, 24.0),
        place(WidgetKind::Calendar, false, Anchor::TopRight, 24.0, 300.0),
        place(WidgetKind::Resources, true, Anchor::BottomRight, 24.0, 24.0),
        place(WidgetKind::Clock, true, Anchor::BottomLeft, 32.0, 268.0),
        place(WidgetKind::Media, true, Anchor::BottomLeft, 24.0, 24.0),
        place(WidgetKind::Todo, false, Anchor::TopLeft, 24.0, 24.0),
    ]
}

/// The settings in use. Read it in a view, change it with [`Settings::change`].
pub struct Settings {
    pub config: Config,

    // what the file last held, so our own save does not come back as an edit
    saved: String,
}

impl Service for Settings {
    fn new() -> Self {
        let path = paths::config_file();

        let saved = fs::read_to_string(&path).unwrap_or_default();

        let config = parse(&saved, &path).unwrap_or_else(|| {
            // the next change saves over the file, and it may hold an hour of somebody's work
            let kept = path.with_extension("json.broken");

            if fs::copy(&path, &kept).is_ok() {
                eprintln!("amend4: starting with the defaults, your file is kept as {}", kept.display());
            }

            Config::default()
        });

        Self { config, saved }
    }

    fn listen() {
        let path = paths::config_file();

        for () in amane::watch_file(&path.to_string_lossy()) {
            let Ok(mut text) = fs::read_to_string(&path) else {
                continue;
            };

            // some editors empty a file before they write it, which is not a wish for the defaults
            if text.trim().is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(300));

                text = fs::read_to_string(&path).unwrap_or_default();
            }

            if text == Self::read().saved {
                continue;
            }

            let Some(config) = parse(&text, &path) else {
                continue;
            };

            let mut settings = Self::write();

            settings.config = config;
            settings.saved = text;

            settings.apply();

            drop(settings);

            crate::theme::refresh();
        }
    }
}

impl Settings {
    /// Changes the settings, saves them and redraws whatever shows them. Never call it in a view.
    pub fn change(edit: impl FnOnce(&mut Config)) {
        let path = paths::config_file();

        let mut settings = Self::write();

        // somebody may have saved the file a moment ago, and that must not be written over
        if let Some(edited) = fs::read_to_string(&path).ok().filter(|text| *text != settings.saved && !text.trim().is_empty())
            && let Ok(config) = serde_json::from_str(&edited)
        {
            settings.config = config;
        }

        edit(&mut settings.config);

        let text = serde_json::to_string_pretty(&settings.config).expect("config is plain data");

        if let Err(error) = write_atomically(&path, &text) {
            eprintln!("amend4: could not save settings: {error}");
        }

        settings.saved = text;

        settings.apply();

        drop(settings);

        crate::theme::refresh();
    }

    /// Hands on the settings that are kept outside of here, because every view needs them.
    pub fn apply(&self) {
        crate::i18n::choose(self.config.language);
        crate::ui::motion::set_still(!self.config.motion);
        crate::ui::motion::set_pace(self.config.pace);
        crate::ui::tint::set_on(self.config.tint_icons);
        crate::ui::surface::set(&self.config.surface);
    }

    pub fn wallpaper_folder(&self) -> PathBuf {
        paths::expand(&self.config.wallpaper.folder)
    }
}

/// How much larger than usual everything is drawn.
pub fn scale() -> f32 {
    let scale = Settings::read().config.scale;

    if scale.is_finite() { scale.clamp(0.5, 3.0) } else { 1.0 }
}

// a broken file keeps the settings already in use instead of resetting them
fn parse(text: &str, path: &Path) -> Option<Config> {
    if text.trim().is_empty() {
        return Some(Config::default());
    }

    match serde_json::from_str(text) {
        Ok(config) => Some(config),
        Err(error) => {
            eprintln!("amend4: {}: {error}", path.display());

            None
        }
    }
}

pub fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }

    let temporary = path.with_extension("tmp");

    fs::write(&temporary, text)?;

    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let mut config = Config::default();

        config.bar.style = BarStyle::SplitHug;
        config.weather.city = String::from("Казань");

        let text = serde_json::to_string(&config).unwrap();

        assert_eq!(parse(&text, Path::new("test")), Some(config));
    }

    #[test]
    fn a_partial_file_fills_in_defaults() {
        let config = parse(r#"{"bar":{"opacity":40}}"#, Path::new("test")).unwrap();

        assert_eq!(config.bar.opacity, 40);
        assert_eq!(config.bar.left, Bar::default().left);

        let config = parse(r#"{"widgets":[{"kind":"clock","shown":true,"anchor":"top-left","x":1,"y":2}]}"#, Path::new("test"));

        assert_eq!(config.unwrap().widgets[0].scale, 1.0);
    }

    #[test]
    fn bar_items_keep_their_names() {
        let config = parse(r#"{"bar":{"left":["plugin:clock/zones","actions","tools","nonsense"]}}"#, Path::new("test")).unwrap();

        let left = [
            BarItem::plugin("clock/zones"),
            BarItem::Screenshot,
            BarItem::Record,
            BarItem::Picker,
            BarItem::Wallpapers,
            BarItem::Settings,
        ];

        assert_eq!(config.bar.left, left);

        let text = serde_json::to_string(&config).unwrap();

        assert_eq!(parse(&text, Path::new("test")), Some(config));
    }

    #[test]
    fn moving_a_bar_item_leaves_one_of_it() {
        let mut bar = Bar { left: vec![BarItem::Launcher, BarItem::Clock], center: vec![BarItem::Media], ..Bar::default() };

        bar.put(BarItem::Clock, Some((1, 9)));

        assert_eq!((bar.left.as_slice(), bar.center.as_slice()), (&[BarItem::Launcher][..], &[BarItem::Media, BarItem::Clock][..]));

        bar.put(BarItem::Clock, None);

        assert!(!bar.holds(BarItem::Clock));
    }

    #[test]
    fn a_broken_file_is_refused() {
        assert_eq!(parse("{", Path::new("test")), None);
    }
}
