//! Everything the user can change, kept in one JSON file and reloaded when it is edited by hand.

use std::fs;
use std::path::{Path, PathBuf};

use amane::Service;
use serde::{Deserialize, Serialize};

use crate::paths;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BarItem {
    Launcher,
    Workspaces,
    ActiveWindow,
    Weather,
    Resources,
    Media,
    Visualizer,
    Actions,
    Tray,
    Volume,
    Network,
    Bluetooth,
    Battery,
    Clock,
    Notifications,
    Tools,
    Settings,
    Power,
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
    pub left: Vec<BarItem>,
    pub center: Vec<BarItem>,
    pub right: Vec<BarItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    pub width: f32,
    pub radius: f32,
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
    pub corners: Corners,
    pub dock: Dock,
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
                Actions,
                Tray,
                Network,
                Bluetooth,
                Volume,
                Battery,
                Clock,
                Notifications,
                Tools,
                Power,
            ],
        }
    }
}

impl Default for Surface {
    fn default() -> Self {
        Self { opacity: 100, blur: true, gradients: Gradients::Weather, shadows: true }
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self { width: 4.0, radius: 22.0 }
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

impl Default for Dock {
    fn default() -> Self {
        let pinned = ["kitty", "firefox", "org.gnome.Nautilus"];

        Self { shown: false, pinned: pinned.map(String::from).to_vec() }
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
            corners: Corners::default(),
            dock: Dock::default(),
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
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };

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
        let mut settings = Self::write();

        edit(&mut settings.config);

        let text = serde_json::to_string_pretty(&settings.config).expect("config is plain data");

        if let Err(error) = write_atomically(&paths::config_file(), &text) {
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
    fn a_broken_file_is_refused() {
        assert_eq!(parse("{", Path::new("test")), None);
    }
}
