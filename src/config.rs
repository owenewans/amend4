//! Everything the user can change, kept in one JSON file and reloaded when it is edited by hand.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use amane::Service;
use serde::{Deserialize, Serialize};

use crate::paths;
use crate::plugins::PluginSettings;
use crate::services::held::shared;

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
    Left,
    Right,
}

impl Edge {
    /// Whether what lies along it goes from top to bottom.
    pub fn upright(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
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
    Todo,
    Clipboard,
    Microphone,
    /// One that a plugin brings, as `plugin/item`.
    Plugin(&'static str),
}

impl BarItem {
    /// All the built-in ones, as they are called in the settings file.
    pub const ALL: [(BarItem, &'static str); 24] = [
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
        (BarItem::Todo, "todo"),
        (BarItem::Clipboard, "clipboard"),
        (BarItem::Microphone, "microphone"),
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

/// Which buttons of the bar are one piece with those next to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Join {
    /// All that stand in one part of the bar.
    #[default]
    All,
    /// Those of one kind.
    Kinds,
    Never,
}

/// How the bar tells the keyboard layouts apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LayoutSign {
    #[default]
    Letters,
    Flag,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WidgetKind {
    Clock,
    Media,
    Weather,
    Calendar,
    Resources,
    Todo,
    /// One that a plugin brings, as `plugin/widget`.
    Plugin(&'static str),
}

impl WidgetKind {
    const ALL: [(WidgetKind, &'static str); 6] = [
        (WidgetKind::Clock, "clock"),
        (WidgetKind::Media, "media"),
        (WidgetKind::Weather, "weather"),
        (WidgetKind::Calendar, "calendar"),
        (WidgetKind::Resources, "resources"),
        (WidgetKind::Todo, "todo"),
    ];
}

impl Serialize for WidgetKind {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        match self {
            WidgetKind::Plugin(name) => to.collect_str(&format_args!("plugin:{name}")),
            _ => to.serialize_str(Self::ALL.iter().find(|(kind, _)| kind == self).map_or("", |(_, name)| name)),
        }
    }
}

impl<'de> Deserialize<'de> for WidgetKind {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let name = String::deserialize(from)?;

        if let Some(plugin) = name.strip_prefix("plugin:") {
            return Ok(WidgetKind::Plugin(keep(plugin)));
        }

        Self::ALL
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(kind, _)| *kind)
            .ok_or_else(|| serde::de::Error::custom(format!("no widget is called \"{name}\"")))
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateMode {
    Off,
    #[default]
    Tell,
    Install,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WhenFull {
    Tell,
    Largest,
    #[default]
    Everything,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MemorySettings {
    pub full: WhenFull,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    pub mode: UpdateMode,
    pub branch: String,
}

/// How the load widget draws a share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoadStyle {
    /// The processor with its last minutes, and a line for each of the others.
    // "rings" is what the file says where nobody has ever chosen, from when they were the usual look
    #[default]
    #[serde(alias = "rings")]
    Card,
    /// Rings with a rippling edge.
    #[serde(rename = "wavy-rings")]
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

/// How the launcher looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LauncherLook {
    /// A small card with the programs used most in one row.
    #[default]
    Card,
    /// One wide field, with a list below it as soon as something is typed.
    Line,
    /// Stands at the lower edge, with the field at the bottom and the best result next to it.
    Sheet,
    /// The same, grown out of the bar or the border at that edge.
    Merged,
    /// All programs by name, over most of the screen.
    Drawer,
}

/// Where the launcher comes up, in percent of the room there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherPlace {
    pub across: u8,
    pub down: u8,
}

/// How the clock on the desktop is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockLook {
    /// The digits of the font, which keep their proportions.
    #[default]
    Font,
    /// Drawn digits that can be stretched both ways without getting thicker.
    Stretch,
    /// The same with the hours over the minutes.
    Stacked,
    /// Hands on a Material shape.
    Hands,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockFace {
    pub look: ClockLook,
    /// How thick the drawn digits are, from 1 to 9.
    pub weight: u8,
    /// Two colours as in "#ffd166 #ef476f", "theme" for those of the theme, or nothing for one.
    pub gradient: String,
    /// The colours go from left to right, and not down.
    pub across: bool,
    pub date: bool,
}

/// What the lock screen stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockBack {
    /// The same as the desktop.
    #[default]
    Wallpaper,
    /// A picture of its own.
    Picture,
    Waves,
    Shapes,
    Contours,
}

/// Where things are on the lock screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockPlace {
    /// All of it in the middle, below each other.
    #[default]
    Middle,
    /// The clock at the top and the password at the bottom.
    Edges,
    /// All of it in the lower left.
    Corner,
}

/// What stands for the letters of a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockSigns {
    #[default]
    Shapes,
    Dots,
    /// Nothing, so nobody sees how many there are.
    Hidden,
}

/// How the lock screen comes and goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockMove {
    /// Opens in the shape that the lock lies on.
    #[default]
    Bloom,
    /// Goes up like a curtain.
    Curtain,
    /// Parts in the middle.
    Doors,
    Fade,
    None,
}

/// The shape the lock lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockForm {
    #[default]
    Cookie,
    Clover,
    Sun,
    Circle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockScreen {
    pub back: LockBack,
    /// The picture of its own.
    pub picture: String,
    /// How blurred the picture is, and how much darker, in percent.
    pub blur: u8,
    pub dim: u8,
    pub place: LockPlace,
    pub clock: ClockFace,
    /// How large the clock is, in percent of the usual.
    pub size: u8,
    pub signs: LockSigns,
    pub form: LockForm,
    pub movement: LockMove,
    pub session: String,
    pub weather: bool,
    pub player: bool,
    pub battery: bool,
    /// Which programs have sent something since it was locked.
    pub notifications: bool,
    /// Sleep, restart and shutdown without the password.
    pub power: bool,
    /// Minutes without any input until it locks by itself, 0 for never.
    pub after: u32,
    pub finger: bool,
}

/// How the level of the volume and the brightness shows up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LevelLook {
    /// A thick slider with a handle.
    #[default]
    Slider,
    /// A line that ripples as far as the level goes.
    Wave,
}

/// Where an endless wallpaper goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    /// The same way as the workspaces.
    #[default]
    Auto,
    Across,
    Down,
}

/// What the wallpaper does behind the workspaces in the overview of niri.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Behind {
    /// Stays as it is.
    #[default]
    Still,
    /// Gets smaller with the workspaces and goes on around them, so nothing shows where they end.
    Zooms,
    /// A blurred and darker copy.
    Blurred,
}

/// The side of the screen something is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wall {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Level {
    pub look: LevelLook,
    pub wall: Wall,
    /// Whether the level is also written beside it.
    pub number: bool,
}

impl Default for Level {
    fn default() -> Self {
        Self { look: LevelLook::default(), wall: Wall::default(), number: true }
    }
}

/// What moves behind the windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scene {
    /// The picture as it is.
    #[default]
    Picture,
    /// Ridges in the colours of the theme that drift past each other.
    Waves,
    /// Large Material shapes that turn slowly.
    Shapes,
    /// A landscape from above, with one tone for every height.
    Contours,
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

/// What a new notification sounds like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sound {
    Off,
    #[default]
    Bloom,
    Chime,
    Kalimba,
    Wood,
    Glass,
    Pop,
    Knock,
    Message,
    Arrival,
    Complete,
    Information,
    Warning,
    Error,
    Plug,
    Unplug,
    Alarm,
    Bell,
}

/// What the clipboard keeps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clipboard {
    /// The list is still there after a restart.
    pub remember: bool,
    /// The most it holds, apart from what is pinned, and 0 for as much as there is.
    pub most: u32,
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
    /// The size it was pulled to, for the ones that can be stretched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(f32, f32)>,
    /// Light or dark whatever the rest is, or nothing to go along with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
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
    /// How tall the buttons are.
    pub size: f32,
    /// The space over the buttons, and under them.
    pub above: f32,
    pub below: f32,
    pub join: Join,
    /// The space at both ends, and between groups of buttons.
    pub sides: f32,
    pub apart: f32,
    /// The tray is one button until it is pressed.
    pub fold_tray: bool,
    pub layout: LayoutSign,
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

/// Where panels stand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelRoom {
    /// The space to the bar and to the sides of the screen.
    pub distance: f32,
    /// The space inside a panel, around everything in it.
    pub padding: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    pub dolphin: bool,
    pub qt: bool,
    pub gtk: bool,
    pub icons: bool,
    pub prism: bool,
    pub thunderbird: bool,
    pub programs: bool,
    pub without: Vec<String>,
    pub opened: Vec<String>,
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
    /// What is drawn instead of the picture. The palette still comes from the picture.
    pub scene: Scene,
    /// The picture goes along with the workspaces and never ends.
    pub endless: bool,
    /// How far it goes for one workspace, in percent of the screen.
    pub step: u8,
    pub way: Way,
    /// Scenes and videos move, unless windows cover them.
    pub play: bool,
    /// The wallpaper lies behind the workspaces in the overview of niri as well.
    pub backdrop: bool,
    pub behind: Behind,
    /// How much of the light the copy loses, in percent.
    pub dim: u8,
    /// How blurred it is, in percent, 0 for a sharp one.
    pub blur: u8,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Weather {
    pub city: String,
    /// Asks a server where the address of this computer is, and takes that city.
    pub by_address: bool,
    pub fahrenheit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notify {
    pub seconds: u32,
    pub quiet: bool,
    pub side: Side,
    pub sound: Sound,
    pub drives: bool,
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
    /// How round the corners of the chosen area are.
    pub radius: f32,
    /// The picture gets these corners too.
    pub round: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Polkit {
    pub agent: bool,
    pub fill: bool,
    pub entry: String,
    pub source: Source,
    pub keepass: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    #[default]
    Keepass,
    Bitwarden,
    Pass,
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
    /// The space to the edge of the screen.
    pub distance: f32,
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
    pub clock: ClockFace,
    pub lock: LockScreen,
    pub level: Level,
    pub launcher: LauncherLook,
    pub launcher_place: LauncherPlace,
    /// The font emoji are drawn with, empty for the one the system prefers.
    pub emoji_font: String,
    /// Typing in the overview of niri opens the launcher.
    pub overview_typing: bool,
    /// Program icons in the colours of the theme.
    pub tint_icons: bool,
    pub surface: Surface,
    pub panels: PanelRoom,
    pub clock_24h: bool,
    pub monday_first: bool,
    pub search_url: String,
    pub lyrics: bool,
    /// The player takes its colours from the cover, and shows it blurred behind everything.
    pub cover_colors: bool,
    pub cover_back: bool,
    pub bar: Bar,
    pub frame: Frame,
    pub theme: ThemeConfig,
    pub wallpaper: Wallpaper,
    pub weather: Weather,
    pub notifications: Notify,
    pub capture: Capture,
    pub clipboard: Clipboard,
    pub polkit: Polkit,
    pub updates: UpdateSettings,
    pub memory: MemorySettings,
    pub count_usage: bool,
    pub file_window: bool,
    pub corners: Corners,
    pub dock: Dock,
    pub plugins: PluginSettings,
    pub widgets: Vec<Placement>,
    pub widget_grid: Grid,
}

/// The lines widgets are put on while they are arranged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grid {
    pub on: bool,
    /// From one line to the next. The screen is divided evenly, so it comes out a little different.
    pub step: f32,
}

impl Default for Grid {
    fn default() -> Self {
        Self { on: true, step: 48.0 }
    }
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
            size: 32.0,
            above: 4.0,
            below: 4.0,
            join: Join::All,
            sides: 6.0,
            apart: 6.0,
            fold_tray: false,
            layout: LayoutSign::Letters,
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
                Todo,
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

impl Default for PanelRoom {
    fn default() -> Self {
        Self { distance: 8.0, padding: 12.0 }
    }
}

impl Default for LauncherPlace {
    fn default() -> Self {
        Self { across: 50, down: 20 }
    }
}

impl Default for ClockFace {
    fn default() -> Self {
        Self { look: ClockLook::Font, weight: 5, gradient: String::new(), across: false, date: true }
    }
}

impl Default for LockScreen {
    fn default() -> Self {
        Self {
            back: LockBack::Wallpaper,
            picture: String::new(),
            blur: 45,
            dim: 45,
            place: LockPlace::Middle,
            clock: ClockFace::default(),
            size: 100,
            signs: LockSigns::Shapes,
            form: LockForm::Cookie,
            movement: LockMove::Bloom,
            session: String::new(),
            weather: true,
            player: true,
            battery: true,
            notifications: true,
            power: true,
            after: 0,
            finger: true,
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
            scene: Scene::Picture,
            endless: false,
            step: 40,
            way: Way::Auto,
            play: true,
            backdrop: true,
            behind: Behind::Still,
            dim: 25,
            blur: 50,
        }
    }
}

impl Default for Notify {
    fn default() -> Self {
        Self { seconds: 5, quiet: false, side: Side::Right, sound: Sound::default(), drives: true }
    }
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            folder: String::from("~/Pictures/Screenshots"),
            videos: String::from("~/Videos/Recordings"),
            keep: true,
            instant: false,
            radius: 24.0,
            round: false,
        }
    }
}

impl Default for Clipboard {
    fn default() -> Self {
        Self { remember: true, most: 200 }
    }
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            variant: Variant::default(),
            accent: String::new(),
            pick: 0,
            scheme: String::new(),
            sync_apps: false,
            dolphin: true,
            qt: false,
            gtk: false,
            icons: false,
            prism: true,
            thunderbird: true,
            programs: false,
            without: Vec::new(),
            opened: Vec::new(),
            hook: String::new(),
        }
    }
}

impl Default for Polkit {
    fn default() -> Self {
        Self { agent: true, fill: true, entry: String::from("amend4"), source: Source::default(), keepass: true }
    }
}

impl Default for Dock {
    fn default() -> Self {
        let pinned = ["kitty", "firefox", "org.gnome.Nautilus"];

        Self { shown: false, hide: false, launcher: true, size: 40.0, distance: 8.0, pinned: pinned.map(String::from).to_vec() }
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
            load_style: LoadStyle::Card,
            clock: ClockFace::default(),
            lock: LockScreen::default(),
            level: Level::default(),
            launcher: LauncherLook::Card,
            launcher_place: LauncherPlace::default(),
            emoji_font: String::new(),
            overview_typing: true,
            tint_icons: false,
            surface: Surface::default(),
            panels: PanelRoom::default(),
            clock_24h: true,
            monday_first: true,
            search_url: String::from("https://duckduckgo.com/?q="),
            lyrics: true,
            cover_colors: true,
            cover_back: true,
            bar: Bar::default(),
            frame: Frame::default(),
            theme: ThemeConfig::default(),
            wallpaper: Wallpaper::default(),
            weather: Weather::default(),
            notifications: Notify::default(),
            capture: Capture::default(),
            clipboard: Clipboard::default(),
            polkit: Polkit::default(),
            updates: UpdateSettings::default(),
            memory: MemorySettings::default(),
            count_usage: true,
            file_window: true,
            corners: Corners::default(),
            dock: Dock::default(),
            plugins: PluginSettings::default(),
            widgets: default_widgets(),
            widget_grid: Grid::default(),
        }
    }
}

pub fn default_widgets() -> Vec<Placement> {
    let place = |kind, shown, anchor, x, y| Placement { kind, shown, anchor, x, y, scale: 1.0, size: None, mode: None };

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
}

/// What the file last held, so our own save does not come back as an edit.
static SAVED: Mutex<String> = Mutex::new(String::new());

shared!(Settings);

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

        *SAVED.lock().unwrap_or_else(PoisonError::into_inner) = saved;

        Self { config }
    }

    fn listen() {
        let path = paths::config_file();

        // the folder is what is watched, and on the first start there is none
        if let Some(Err(error)) = path.parent().map(fs::create_dir_all) {
            eprintln!("amend4: changes to {} are not noticed: {error}", path.display());

            return;
        }

        for () in amane::watch_file(&path.to_string_lossy()) {
            let Ok(mut text) = fs::read_to_string(&path) else {
                continue;
            };

            // some editors empty a file before they write it, which is not a wish for the defaults
            if text.trim().is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(300));

                text = fs::read_to_string(&path).unwrap_or_default();
            }

            if text == *SAVED.lock().unwrap_or_else(PoisonError::into_inner) {
                continue;
            }

            let Some(config) = parse(&text, &path) else {
                continue;
            };

            *SAVED.lock().unwrap_or_else(PoisonError::into_inner) = text;

            let mut settings = Self::write();

            settings.config = config;

            settings.apply();

            drop(settings);

            crate::theme::refresh();
        }
    }
}

/// Whether a change waits to be saved, and what wakes the thread that does it.
static UNSAVED: Mutex<bool> = Mutex::new(false);
static CHANGED: Condvar = Condvar::new();

type Edit = Box<dyn FnOnce(&mut Config) + Send>;

/// The last thing a slider asked for, while the one before it is still being shown.
static NEXT: Mutex<Option<Edit>> = Mutex::new(None);
static ASKED: Condvar = Condvar::new();

impl Settings {
    /// Changes the settings, redraws whatever shows them and saves them soon. Never call it in a view.
    pub fn change(edit: impl FnOnce(&mut Config)) {
        // one at a time, since the settings are let go between looking at them and changing them
        static ONE: Mutex<()> = Mutex::new(());

        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);

        let waits = *UNSAVED.lock().unwrap_or_else(PoisonError::into_inner);

        let before = Self::read().config.clone();

        let mut config = before.clone();

        // somebody may have saved the file a moment ago, and that must not be written over
        if !waits
            && let Ok(edited) = fs::read_to_string(paths::config_file())
            && edited != *SAVED.lock().unwrap_or_else(PoisonError::into_inner)
            && !edited.trim().is_empty()
            && let Ok(edited) = serde_json::from_str(&edited)
        {
            config = edited;
        }

        edit(&mut config);

        // every window would be drawn again for nothing
        if config == before {
            return;
        }

        let mut settings = Self::write();

        settings.config = config;

        settings.apply();

        drop(settings);
        drop(one);

        crate::theme::refresh();

        *UNSAVED.lock().unwrap_or_else(PoisonError::into_inner) = true;

        CHANGED.notify_one();
    }

    /// For sliders, which ask many times a second. Each change redraws the whole screen, so only as
    /// many are made as there is time for, and always the last one.
    pub fn slide(edit: impl FnOnce(&mut Config) + Send + 'static) {
        *NEXT.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(edit));

        ASKED.notify_one();
    }

    /// The threads that save changes and follow sliders.
    pub fn serve() {
        const REST: Duration = Duration::from_millis(400);
        const EACH: Duration = Duration::from_millis(45);

        std::thread::spawn(|| {
            loop {
                let unsaved = UNSAVED.lock().unwrap_or_else(PoisonError::into_inner);

                drop(CHANGED.wait_while(unsaved, |unsaved| !*unsaved));

                // several changes in a row are saved once
                std::thread::sleep(REST);

                Self::save();
            }
        });

        std::thread::spawn(|| {
            loop {
                let next = NEXT.lock().unwrap_or_else(PoisonError::into_inner);

                let mut next = ASKED.wait_while(next, |next| next.is_none()).unwrap_or_else(PoisonError::into_inner);

                let edit = next.take();

                drop(next);

                if let Some(edit) = edit {
                    Self::change(edit);
                }

                std::thread::sleep(EACH);
            }
        });
    }

    /// Saves what has changed. The shell does this by itself, except when it is about to end.
    pub fn save() {
        let mut unsaved = UNSAVED.lock().unwrap_or_else(PoisonError::into_inner);

        if !std::mem::take(&mut *unsaved) {
            return;
        }

        let text = serde_json::to_string_pretty(&Self::read().config).expect("config is plain data");

        // known before it is there, or our own save would look like somebody else's
        *SAVED.lock().unwrap_or_else(PoisonError::into_inner) = text.clone();

        if let Err(error) = write_atomically(&paths::config_file(), &text) {
            eprintln!("amend4: could not save settings: {error}");
        }
    }

    /// Hands on the settings that are kept outside of here, because every view needs them.
    pub fn apply(&self) {
        crate::i18n::choose(self.config.language);
        crate::ui::motion::set_still(!self.config.motion);
        crate::ui::motion::set_pace(self.config.pace);
        crate::ui::tint::set_on(self.config.tint_icons);
        crate::ui::surface::set(&self.config.surface);
        crate::services::clipboard::set(&self.config.clipboard);
        crate::services::polkit::set(self.config.polkit.agent);
        amane::set_scale_factor(usable(self.config.scale));
    }

    pub fn wallpaper_folder(&self) -> PathBuf {
        paths::expand(&self.config.wallpaper.folder)
    }
}

/// How much larger than usual everything is drawn.
pub fn scale() -> f32 {
    usable(Settings::read().config.scale)
}

/// The smallest and the largest scale at which the settings can still be used to leave it again.
pub const SCALES: (f32, f32) = (0.5, 2.5);

fn usable(scale: f32) -> f32 {
    if scale.is_finite() { scale.clamp(SCALES.0, SCALES.1) } else { 1.0 }
}

/// Makes everything larger or smaller, in steps that can be read as whole percents.
pub fn set_scale(scale: f32) {
    Settings::change(|config| config.scale = usable((scale * 100.0).round() / 100.0));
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
    write_as(path, text.as_bytes(), 0o666)
}

/// The same for what nobody else on this computer should read.
pub fn write_privately(path: &Path, text: &str) -> std::io::Result<()> {
    write_as(path, text.as_bytes(), 0o600)
}

pub fn write_as(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }

    let temporary = path.with_extension("tmp");

    // one that was left behind would keep the mode it has
    let _ = fs::remove_file(&temporary);

    fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&temporary)?.write_all(bytes)?;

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
    fn the_lock_screen_keeps_what_is_not_named() {
        let config = parse(r#"{"lock":{"back":"waves","clock":{"look":"hands"}}}"#, Path::new("test")).unwrap();

        assert_eq!((config.lock.back, config.lock.clock.look), (LockBack::Waves, ClockLook::Hands));
        assert_eq!(LockScreen { back: LockBack::Wallpaper, clock: ClockFace::default(), ..config.lock }, LockScreen::default());

        // and a file from before it had settings has none of them
        assert_eq!(parse("{}", Path::new("test")).unwrap().lock, LockScreen::default());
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

    #[test]
    fn every_widget_can_be_light_or_dark() {
        let mode = |more: &str| {
            let text = format!(r#"{{"widgets":[{{"kind":"clock","shown":true,"anchor":"top-left","x":1,"y":1{more}}}]}}"#);

            parse(&text, Path::new("test")).unwrap().widgets[0].mode
        };

        assert_eq!(mode(""), None);
        assert_eq!(mode(r#","mode":"light""#), Some(Mode::Light));
        assert_eq!(mode(r#","mode":"dark""#), Some(Mode::Dark));
    }

    #[test]
    fn the_card_takes_the_place_of_rings_nobody_chose() {
        let style = |name: &str| parse(&format!(r#"{{"load_style":"{name}"}}"#), Path::new("test")).unwrap().load_style;

        assert_eq!(style("rings"), LoadStyle::Card);
        assert_eq!(style("liquid"), LoadStyle::Liquid);

        // one that is chosen now stays
        let saved = serde_json::to_value(LoadStyle::Rings).unwrap();

        assert_eq!(style(saved.as_str().unwrap()), LoadStyle::Rings);
    }
}
