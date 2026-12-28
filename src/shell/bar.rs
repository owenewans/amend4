//! The bar: what sits in it, and the six ways it can meet the edge of the screen.
//!
//! What belongs together is joined into one group of segments, a Material connected button group:
//! round where the group ends, tight where it goes on. A segment lights up under the pointer,
//! and rounds off completely while the panel it opens is there.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};

use amane::{
    Align, Audio, Battery, Bluetooth, Button, Center, Color, Full, Image, Layer, LayerWindow, Link,
    Monitor, Network, Notifications, Padding, Parent, Rectangle, Row, Scroll, Stack, Vertical, Widget,
    Workspaces, Zone, children,
};

use super::{arrange, frame};
use crate::config::{Bar, BarItem, BarStyle, Edge, FrameColor, Numerals, Settings};
use crate::i18n::t;
use crate::services::capture::{self, Recording, Shot};
use crate::services::clock::Clock;
use crate::services::held::held;
use crate::services::layout::{self, Layout};
use crate::services::player::Media;
use crate::services::stats::Stats;
use crate::services::todo::Todo;
use crate::services::track::{Playhead, Track, time_text};
use crate::services::tray::{self, Tray};
use crate::services::visualizer::Visualizer;
use crate::services::weather::{self, Weather};
use crate::services::windows::{Compositor, Windows, compositor};
use crate::services::{app_icon, own_symbol, window_name};
use crate::panels::control;
use crate::plugins::{self, Plugins};
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, Theme, alpha, mix};
use crate::ui::motion::{self, QUICK, STEADY, glide, spring};
use crate::ui::shapes::{Side, inner_corner};
use crate::ui::sky::sky;
use crate::ui::{self, Items, SMALL, icon, icons, lit, small_ring, squeezed, strong, tap, tap_with, text, width_of};
use crate::windows;

/// How far a floating bar stays from the frame.
const FLOAT: f32 = 8.0;

/// The space inside a group.
const JOINT: f32 = 2.0;

/// Room under the bar for the label of what the pointer rests on.
const LABELS: f32 = 72.0;

/// The most and the least the sizes in the settings can be.
pub const SMALLEST: f32 = 26.0;
pub const LARGEST: f32 = 48.0;
pub const WIDEST: f32 = 32.0;

/// The sizes of the bar in whole pixels, since half of one blurs every edge.
#[derive(Clone, Copy)]
pub struct Measures {
    /// The height of a button.
    pub size: f32,
    /// The space over the buttons and under them.
    pub above: f32,
    pub below: f32,
    /// The space at both ends, and between two groups.
    pub sides: f32,
    pub apart: f32,
}

impl Measures {
    pub fn of(bar: &Bar) -> Self {
        let room = |value: f32| value.clamp(0.0, WIDEST).round();

        Self {
            size: bar.size.clamp(SMALLEST, LARGEST).round(),
            above: room(bar.above),
            below: room(bar.below),
            sides: room(bar.sides),
            apart: room(bar.apart).max(JOINT),
        }
    }

    pub fn height(&self) -> f32 {
        self.above + self.size + self.below
    }
}

thread_local! {
    /// How tall the buttons are that are being drawn.
    static SIZE: Cell<f32> = const { Cell::new(32.0) };
}

fn size() -> f32 {
    SIZE.get()
}

/// The size of an icon and of the letters in a button this tall.
fn sign() -> f32 {
    (size() * 0.625).round()
}

fn letters() -> f32 {
    (size() * 0.44).round().clamp(SMALL, 18.0)
}

/// The space the bar takes from its edge, frame included.
pub fn thickness() -> f32 {
    let settings = Settings::read();

    let gap = if settings.config.bar.style == BarStyle::Float { FLOAT } else { 0.0 };

    frame::thickness(&settings.config) + Measures::of(&settings.config.bar).height() + gap
}

pub fn at_bottom() -> bool {
    Settings::read().config.bar.edge == Edge::Bottom
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let c = Theme::colors();
    let settings = Settings::read();

    let config = &settings.config;
    let bar = &config.bar;

    let m = Measures::of(bar);
    let deep = m.height();

    SIZE.set(m.size);

    let (thick, radius) = (frame::thickness(config), frame::radius(config));

    let bottom = bar.edge == Edge::Bottom;
    let width = monitor.width as f32;

    let float = if bar.style == BarStyle::Float { FLOAT } else { 0.0 };

    let reserved = thick + float + deep;
    let height = reserved + radius.max(LABELS);

    let ground = frame::ground(&c, config);

    // a border in the colour of the bar grows out of it, any other one goes around it
    let grown = thick > 0.0 && config.frame.color == FrameColor::Bar;

    // everything is placed for a bar on top, and flipped for one at the bottom
    let place = |x: f32, y: f32, w: f32, h: f32| {
        let y = if bottom { height - y - h } else { y };

        Rectangle::new().width(w).height(h).translate(x, y)
    };

    let side = |top: Side, below: Side| if bottom { below } else { top };

    let corner = |x: f32, y: f32, size: f32, side: Side, color: Color| {
        place(x, y, size, size).child(inner_corner(size, side, color))
    };

    let (from, to) = (thick, width - thick);

    // where the bar itself starts, which covers the border when the two are one piece
    let (outer, top) = if grown { (0.0, 0.0) } else { (from, from) };
    let whole = from + deep - top;

    // while the bar is rearranged, the editor draws what is on it
    let nothing: &[BarItem] = &[];

    let arranged = arrange::on(&monitor.name);

    if arranged {
        forget(&monitor.name);
    }

    let parts: [&[BarItem]; 3] = if arranged { [nothing; 3] } else { [&bar.left, &bar.center, &bar.right] };

    let inset = m.sides + float;
    let ends = (from + inset, to - inset);

    let [left, center, right] = fitting(&c, monitor, parts, ends.1 - ends.0, &m);

    let left = lane(&format!("{} left", monitor.name), left, &m);
    let center = lane(&format!("{} center", monitor.name), center, &m);
    let right = lane(&format!("{} right", monitor.name), right, &m);

    // the middle one stands in the middle for as long as the others leave it the room
    let middle = |left: f32, center: f32, right: f32| {
        let least = if left > 0.0 { ends.0 + left + m.apart } else { ends.0 };
        let most = if right > 0.0 { ends.1 - right - m.apart } else { ends.1 } - center;

        ((width - center) / 2.0).min(most).max(least)
    };

    let starts = [ends.0, middle(left.width, center.width, right.width), ends.1 - right.width];
    let rests = [ends.0, middle(left.rest, center.rest, right.rest), ends.1 - right.rest];

    // where a text ends up on half a pixel it looks washed out
    let even = rests[1].round() - rests[1];

    note_places(&monitor.name, [&left, &center, &right], rests);

    let (left_width, center_width, right_width) = (left.width, center.width, right.width);

    let top_left = || side(Side::TopLeft, Side::BottomLeft);
    let top_right = || side(Side::TopRight, Side::BottomRight);

    let near = if bottom { m.below } else { m.above };

    // what stands outside the shape of a style gets a pill, or it is lost on a bright wallpaper
    let around = m.above.min(m.below).min(3.0);

    let pill = |x: f32, width: f32| {
        (width > 1.0).then(|| {
            let (x, y) = (x - around, from + near - around);

            Box::new(place(x, y, width + around * 2.0, m.size + around * 2.0).radius(Full).fill(ground))
        })
    };

    // a piece that grows out of the edge keeps this much around what is on it
    const ROOM: f32 = 8.0;

    // the strips of the border on this side, for styles that do not cover them
    let mut bordered = !grown;

    let mut layers: Items = Vec::new();

    match bar.style {
        BarStyle::Hug => {
            layers.push(Box::new(place(outer, top, width - outer * 2.0, whole).fill(ground)));
            layers.push(Box::new(corner(from, from + deep, radius, top_left(), ground)));
            layers.push(Box::new(corner(to - radius, from + deep, radius, top_right(), ground)));
        }
        BarStyle::Panel => layers.push(Box::new(place(outer, top, width - outer * 2.0, whole).fill(ground))),
        BarStyle::Float => {
            layers.push(Box::new(place(from + FLOAT, from + FLOAT, to - from - FLOAT * 2.0, deep).radius(Full).fill(ground)));

            bordered = true;
        }
        BarStyle::Islands => {
            for island in [pill(starts[0], left_width), pill(starts[1], center_width), pill(starts[2], right_width)].into_iter().flatten() {
                layers.push(island);
            }

            bordered = true;
        }
        BarStyle::Notch => {
            for island in [pill(starts[0], left_width), pill(starts[2], right_width)].into_iter().flatten() {
                layers.push(island);
            }

            if center_width > 1.0 {
                let (x, wide) = (starts[1] - ROOM, center_width + ROOM * 2.0);

                layers.push(Box::new(hanging(place(x, from, wide, deep), bottom, true, true).fill(ground)));
                layers.push(Box::new(corner(x - radius, from, radius, top_right(), ground)));
                layers.push(Box::new(corner(x + wide, from, radius, top_left(), ground)));
            }

            bordered = true;
        }
        BarStyle::SplitHug => {
            let (left_end, right_start) = (starts[0] + left_width + ROOM, starts[2] - ROOM);

            layers.push(Box::new(hanging(place(outer, top, left_end - outer, whole), bottom, false, true).fill(ground)));
            layers.push(Box::new(corner(left_end, from, radius, top_left(), ground)));
            layers.push(Box::new(corner(from, from + deep, radius, top_left(), ground)));

            layers.push(Box::new(hanging(place(right_start, top, width - outer - right_start, whole), bottom, true, false).fill(ground)));
            layers.push(Box::new(corner(right_start - radius, from, radius, top_right(), ground)));
            layers.push(Box::new(corner(to - radius, from + deep, radius, top_right(), ground)));

            if grown {
                layers.push(Box::new(place(left_end, 0.0, (right_start - left_end).max(1.0), thick).fill(ground)));
            }

            if let Some(island) = pill(starts[1], center_width) {
                layers.push(island);
            }
        }
    }

    // a border of another colour goes over the bar, so its corners round the bar as well
    if bordered && thick > 0.0 {
        let paint = frame::color(&c, config);

        layers.push(Box::new(place(0.0, 0.0, width, thick).fill(paint)));
        layers.push(Box::new(place(0.0, thick, thick, reserved - thick).fill(paint)));
        layers.push(Box::new(place(to, thick, thick, reserved - thick).fill(paint)));

        layers.push(Box::new(corner(from, from, radius, top_left(), paint)));
        layers.push(Box::new(corner(to - radius, from, radius, top_right(), paint)));
    }

    // a right click beside the items is meant for the bar itself
    let output = monitor.name.clone();

    layers.push(Box::new(place(0.0, 0.0, width, reserved).on_click(move |button| {
        if button == Button::Right {
            Panels::show_here(Panel::BarMenu, &output);
        }
    })));

    let line = from + float + near;

    // what is on its way out, and the labels, go last: amane tells the parts of a window apart by
    // their number, and a click is lost when that changes while the button is down
    let (mut gone, mut labels): (Items, Items) = (Vec::new(), Vec::new());

    for (index, (lane, start)) in [left, center, right].into_iter().zip(starts).enumerate() {
        let start = if index == 1 { start + even } else { start };

        for piece in lane.pieces {
            let x = start + piece.x;

            let Some(segment) = piece.segment else {
                let ends = piece.ends.0.max(piece.ends.1);
                let corner = (6.0 + (m.size / 2.0 - 6.0) * ends).min(piece.width / 2.0);

                gone.push(Box::new(
                    place(x, line, piece.width.max(1.0), m.size).radius(corner).fill(alpha(piece.fill, piece.here)),
                ));

                continue;
            };

            let amount = if segment.label.is_empty() || !bar.labels { 0.0 } else { motion::lingers(&segment.id) };

            if amount > 0.0 {
                let label = ui::label(&c, &segment.label);

                let (wide, tall) = (width_of(&label), ui::height_of(&label));

                let x = (x + (piece.width - wide) / 2.0).min(to - wide - 4.0).max(from + 4.0).round();

                labels.push(Box::new(place(x, from + float + deep + 6.0 - 4.0 * (1.0 - amount), wide, tall).opacity(amount).child(label)));
            }

            layers.push(Box::new(place(x, line, piece.width.max(1.0), m.size).child(pill_of(segment, piece.width, piece.ends, piece.here))));
        }
    }

    layers.extend(gone);
    layers.extend(labels);

    let strip = amane::InputArea {
        x: 0,
        y: if bottom { (height - reserved) as i32 } else { 0 },
        width: monitor.width as i32,
        height: reserved as i32,
    };

    LayerWindow::new()
        .width(Full)
        .height(height)
        .anchor_vertical(if bottom { Vertical::Bottom } else { Vertical::Top })
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .reserve(reserved)
        .namespace("amend4-bar")
        .input_region(vec![strip])
        .child(Stack::new(layers).width(Parent).height(Parent))
}

/// Rounds the corners that hang into the screen.
fn hanging(rectangle: Rectangle, bottom: bool, left: bool, right: bool) -> Rectangle {
    const RADIUS: f32 = 20.0;

    let (left, right) = (if left { RADIUS } else { 0.0 }, if right { RADIUS } else { 0.0 });

    if bottom {
        rectangle.radius_top_left(left).radius_top_right(right)
    } else {
        rectangle.radius_bottom_left(left).radius_bottom_right(right)
    }
}

/// Items of one family that stand next to each other are joined.
#[derive(Clone, Copy, PartialEq)]
enum Family {
    Start,
    Window,
    Facts,
    Player,
    Capture,
    Tray,
    System,
    Plugin(&'static str),
}

fn family(item: BarItem) -> Family {
    match item {
        BarItem::Launcher | BarItem::Workspaces => Family::Start,
        BarItem::ActiveWindow => Family::Window,
        BarItem::Weather | BarItem::Resources => Family::Facts,
        BarItem::Media | BarItem::Visualizer => Family::Player,
        BarItem::Screenshot | BarItem::Record | BarItem::Picker | BarItem::Wallpapers => Family::Capture,
        BarItem::Tray => Family::Tray,
        BarItem::Plugin(name) => Family::Plugin(name.split('/').next().unwrap_or(name)),
        _ => Family::System,
    }
}

/// The items that only tell the state of the machine. Together they are one button.
fn is_status(item: BarItem) -> bool {
    matches!(item, BarItem::Network | BarItem::Bluetooth | BarItem::Volume | BarItem::Battery)
}

type Press = Box<dyn Fn(Button)>;

/// One button of a group.
struct Segment {
    id: String,
    width: f32,
    content: Box<dyn Widget>,
    fill: Color,
    ink: Color,
    /// Rounded off, because its panel is open or because it is on.
    round: bool,
    press: Option<Press>,
    scroll: Option<Box<dyn Fn(Scroll)>>,
    label: String,
}

impl Segment {
    fn new(c: &Scheme, id: String, content: impl Widget + 'static) -> Self {
        // one icon makes a segment a little wider than tall, more than that gets room at both ends
        let width = (width_of(&content) + sign()).max(size() + 6.0);

        Self {
            id,
            width,
            content: Box::new(content),
            fill: c.surface_container_high,
            ink: c.on_surface,
            round: false,
            press: None,
            scroll: None,
            label: Default::default(),
        }
    }

    fn colored(mut self, (fill, ink): (Color, Color)) -> Self {
        (self.fill, self.ink) = (fill, ink);

        self
    }

    fn press(mut self, action: impl Fn(Button) + 'static) -> Self {
        self.press = Some(Box::new(action));

        self
    }

    fn scroll(mut self, action: impl Fn(Scroll) + 'static) -> Self {
        self.scroll = Some(Box::new(action));

        self
    }

    /// The name of something that only shows an icon.
    fn label(mut self, name: impl Into<String>) -> Self {
        self.label = name.into();

        self
    }

    /// Opens a panel, and shows that it is open.
    fn opens(self, c: &Scheme, output: &str, panel: Panel) -> Self {
        let open = is_open(output, panel);

        let target = String::from(output);

        let mut segment = self.press(move |_| Panels::toggle(panel, &target));

        segment.round = open;

        if open {
            segment.fill = c.secondary_container;
        }

        segment
    }
}

fn is_open(output: &str, panel: Panel) -> bool {
    let panels = Panels::read();

    panels.is_open(panel) && (panels.output.is_empty() || panels.output == output)
}

type Groups = Vec<Vec<Segment>>;

/// One item by itself as it looks in the bar, for the editor. Nothing when it has nothing to show.
pub fn sample(c: &Scheme, output: &str, item: BarItem) -> Option<Row> {
    SIZE.set(Measures::of(&Settings::read().config.bar).size);

    let segments: Vec<Segment> =
        if is_status(item) { status(c, output, &[item]).into_iter().collect() } else { build(c, output, item, &Room::LEAST) };

    let last = segments.len().checked_sub(1)?;

    let row = segments.into_iter().enumerate().map(|(index, segment)| {
        let width = segment.width;

        let end = |here: bool| if here { 1.0 } else { 0.0 };

        Box::new(pill_of(segment, width, (end(index == 0), end(index == last)), 1.0)) as Box<dyn Widget>
    });

    Some(Row::new(row.collect()).gap(JOINT).align(Center))
}

pub fn name_of(item: BarItem) -> String {
    let name = match item {
        BarItem::Launcher => t("Search", "Поиск"),
        BarItem::Workspaces => t("Workspaces", "Рабочие столы"),
        BarItem::ActiveWindow => t("Active program", "Активная программа"),
        BarItem::Weather => t("Weather", "Погода"),
        BarItem::Resources => t("Load", "Нагрузка"),
        BarItem::Media => t("Player", "Плеер"),
        BarItem::Visualizer => t("Visualizer", "Визуализатор"),
        BarItem::Screenshot => t("Screenshot", "Снимок экрана"),
        BarItem::Record => t("Record", "Запись экрана"),
        BarItem::Picker => t("Color picker", "Пипетка"),
        BarItem::Wallpapers => t("Wallpapers", "Обои"),
        BarItem::Tray => t("Tray", "Трей"),
        BarItem::Layout => t("Keyboard layout", "Раскладка"),
        BarItem::Volume => t("Volume", "Громкость"),
        BarItem::Network => t("Network", "Сеть"),
        BarItem::Bluetooth => "Bluetooth",
        BarItem::Battery => t("Battery", "Батарея"),
        BarItem::Clock => t("Clock", "Часы"),
        BarItem::Notifications => t("Notifications", "Уведомления"),
        BarItem::Settings => t("Settings", "Настройки"),
        BarItem::Power => t("Power", "Питание"),
        BarItem::Todo => t("To-do", "Дела"),
        BarItem::Clipboard => t("Clipboard", "Буфер обмена"),
        BarItem::Plugin(name) => return plugins::item_name(name),
    };

    String::from(name)
}

pub fn symbol_of(item: BarItem) -> String {
    let symbol = match item {
        BarItem::Launcher => icons::SEARCH,
        BarItem::Workspaces => icons::GRID_VIEW,
        BarItem::ActiveWindow => icons::WEB_ASSET,
        BarItem::Weather => icons::PARTLY_CLOUDY_DAY,
        BarItem::Resources => icons::MEMORY,
        BarItem::Media => icons::MUSIC_NOTE,
        BarItem::Visualizer => icons::GRAPHIC_EQ,
        BarItem::Screenshot => icons::SCREENSHOT_REGION,
        BarItem::Record => icons::VIDEOCAM,
        BarItem::Picker => icons::COLORIZE,
        BarItem::Wallpapers => icons::WALLPAPER,
        BarItem::Tray => icons::WIDGETS,
        BarItem::Layout => icons::LANGUAGE,
        BarItem::Volume => icons::VOLUME_UP,
        BarItem::Network => icons::WIFI,
        BarItem::Bluetooth => icons::BLUETOOTH,
        BarItem::Battery => icons::BATTERY_FULL,
        BarItem::Clock => icons::SCHEDULE,
        BarItem::Notifications => icons::NOTIFICATIONS,
        BarItem::Settings => icons::SETTINGS,
        BarItem::Power => icons::POWER_SETTINGS_NEW,
        BarItem::Todo => icons::CHECKLIST,
        BarItem::Clipboard => icons::CONTENT_PASTE,
        BarItem::Plugin(name) => return plugins::item_symbol(name),
    };

    String::from(symbol)
}

fn plugin(c: &Scheme, output: &str, name: &'static str) -> Option<Segment> {
    let plugins = Plugins::read();

    let item = plugins.item(name).filter(|item| item.visible)?;

    let ink = plugins::color(c, &item.color, c.on_surface);

    let mut row: Items = plugins::sign(c, item, sign(), ink).into_iter().collect();

    if !item.text.is_empty() {
        row.push(Box::new(strong(item.text.as_str(), letters(), ink)));
    }

    if row.is_empty() {
        return None;
    }

    let mut segment = Segment::new(c, format!("{output} plugin {name}"), Row::new(row).gap(6.0).align(Center)).label(item.label.as_str());

    let (has_panel, clicks) = (item.panel.is_some(), item.clicks);

    if has_panel {
        segment = segment.opens(c, output, Panel::Plugin(name));
    }

    if item.active && !segment.round {
        segment.round = true;
        segment.fill = c.secondary_container;
    }

    if has_panel || clicks {
        let target = String::from(output);

        segment = segment.press(move |button| {
            if button == Button::Left && has_panel {
                Panels::toggle(Panel::Plugin(name), &target);
            }

            let called = match button {
                Button::Left => "left",
                Button::Right => "right",
                Button::Middle => "middle",
            };

            if clicks {
                plugins::send(name, |item| plugins::Event::Press(item, called));
            }
        });
    }

    if item.scrolls {
        segment = segment.scroll(move |scroll| plugins::send(name, |item| plugins::Event::Scroll(item, -scroll.y.signum())));
    }

    Some(segment)
}

/// The most room that names of no fixed length may take.
#[derive(Clone, Copy)]
struct Room {
    title: f32,
    /// Nothing leaves the name out.
    artist: f32,
    window: f32,
}

impl Room {
    const MOST: Self = Self { title: 190.0, artist: 130.0, window: 190.0 };
    const LEAST: Self = Self { title: 90.0, artist: 0.0, window: 0.0 };

    /// What the names there are now would take.
    fn wished(c: &Scheme) -> Self {
        let long = |text: &str| if text.is_empty() { 0.0 } else { width_of(&strong(text, letters(), c.on_surface)) + 1.0 };

        let media = Media::read();

        Self {
            title: long(media.title()).min(Self::MOST.title),
            artist: long(media.artist()).min(Self::MOST.artist),
            window: long(&focused_name()).min(Self::MOST.window),
        }
    }

    /// Takes this much away, from what is missed the least first.
    fn less(self, mut over: f32) -> Self {
        /// A name shorter than this says nothing, and then it goes as a whole.
        const READABLE: f32 = 56.0;

        let mut room = self;

        for name in [&mut room.artist, &mut room.window] {
            if over <= 0.0 {
                break;
            }

            let before = *name;

            *name = if before - over >= READABLE { before - over } else { 0.0 };

            over -= before - *name;
        }

        if over > 0.0 {
            room.title = (room.title - over).max(Self::LEAST.title);
        }

        room
    }
}

/// The three parts of the bar. When they do not fit, names get shorter first, and only then the
/// least needed things are left out.
fn fitting(c: &Scheme, monitor: &Monitor, parts: [&[BarItem]; 3], width: f32, m: &Measures) -> [Groups; 3] {
    use BarItem::*;

    /// What goes first when there is no room. All of it can still be reached another way.
    const SPARE: [&[BarItem]; 4] = [
        &[],
        &[Visualizer, Resources],
        &[Visualizer, Resources, Wallpapers, Picker, ActiveWindow],
        &[Visualizer, Resources, Wallpapers, Picker, ActiveWindow, Screenshot, Record, Weather, Media],
    ];

    let output = monitor.name.as_str();

    // nobody should be recorded without seeing it, so then the button is there in any case
    let recording = Recording::read().active();
    let missing = recording && !parts.iter().any(|items| items.contains(&Record));

    let build = |spare: &[BarItem], room: &Room| {
        [0, 1, 2].map(|part| {
            let extra = (missing && part == 2).then_some(Record);

            let kept = parts[part].iter().copied().filter(|item| !spare.contains(item) || (recording && *item == Record));

            segments(c, output, &extra.into_iter().chain(kept).collect::<Vec<_>>(), room)
        })
    };

    let over = |parts: &[Groups; 3]| {
        let filled = parts.iter().filter(|groups| !groups.is_empty()).count();

        parts.iter().map(|groups| whole_of(groups, m)).sum::<f32>() + m.apart * filled.saturating_sub(1) as f32 - width
    };

    let mut parts = build(SPARE[0], &Room::MOST);

    if over(&parts) <= 0.0 {
        return parts;
    }

    let wished = Room::wished(c);

    for spare in SPARE {
        if !spare.is_empty() {
            parts = build(spare, &Room::MOST);
        }

        let missing = over(&parts);

        if missing > 0.0 {
            parts = build(spare, &wished.less(missing));
        }

        if over(&parts) <= 0.0 {
            break;
        }
    }

    parts
}

fn segments(c: &Scheme, output: &str, items: &[BarItem], room: &Room) -> Groups {
    let mut groups: Vec<Vec<Segment>> = Vec::new();
    let mut at = 0;

    while at < items.len() {
        let kind = family(items[at]);
        let length = items[at..].iter().take_while(|item| family(**item) == kind).count();

        let mut segments: Vec<Segment> = Vec::new();

        // what tells the state of the machine is one button for as long as nothing stands between
        for run in items[at..at + length].chunk_by(|one, other| is_status(*one) && is_status(*other)) {
            if is_status(run[0]) {
                segments.extend(status(c, output, run));
            } else {
                segments.extend(build(c, output, run[0], room));
            }
        }

        at += length;

        if !segments.is_empty() {
            groups.push(segments);
        }
    }

    groups
}

fn whole_of(groups: &Groups, m: &Measures) -> f32 {
    groups.iter().map(|group| length_of(group)).sum::<f32>() + m.apart * groups.len().saturating_sub(1) as f32
}

fn length_of(group: &[Segment]) -> f32 {
    group.iter().map(|segment| segment.width).sum::<f32>() + JOINT * group.len().saturating_sub(1) as f32
}

/// The middle of every item on the screen, so that a panel opens where its item is.
static PLACES: Mutex<BTreeMap<String, f32>> = Mutex::new(BTreeMap::new());

fn places() -> std::sync::MutexGuard<'static, BTreeMap<String, f32>> {
    PLACES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The button that was pressed last.
static PRESSED: Mutex<String> = Mutex::new(String::new());

fn pressed() -> String {
    PRESSED.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Remembers where something else is that panels open at.
pub fn note_place(output: &str, id: &str, at: f32) {
    places().insert(format!("{id} on {output}"), at);
}

pub fn known_place(output: &str, id: &str) -> Option<f32> {
    places().get(&format!("{id} on {output}")).copied()
}

/// How far along the screen the item is that a panel belongs to.
pub fn place_of(output: &str, panel: Panel) -> Option<f32> {
    let name = match panel {
        Panel::Control => String::from("status"),
        Panel::Notifications => String::from("notifications"),
        Panel::Media => String::from("media"),
        Panel::Calendar => String::from("clock"),
        Panel::Weather => String::from("weather"),
        Panel::Resources => String::from("resources"),
        Panel::Todo => String::from("todo"),
        Panel::Clipboard => String::from("clipboard"),
        Panel::TrayMenu => Tray::read().menu.as_ref().map(|(item, _)| format!("tray {}{}", item.service, item.path))?,
        Panel::Plugin(name) => format!("plugin {name}"),
        _ => return None,
    };

    let id = format!("{output} {name}");

    // the state of the machine can be told in several places, and opens where it was pressed
    let id = if panel == Panel::Control && pressed().starts_with(&id) { pressed() } else { id };

    places().iter().find(|(known, _)| **known == id || (panel == Panel::Control && known.starts_with(&id))).map(|(_, at)| *at)
}

/// A button where it is right now, on its way in, out or to another place.
struct Piece {
    /// From the start of its lane.
    x: f32,
    width: f32,
    /// How much of it is there.
    here: f32,
    /// How far each end is one of its group.
    ends: (f32, f32),
    fill: Color,
    /// Nothing for one that is leaving.
    segment: Option<Segment>,
}

/// One of the three parts of the bar.
struct Lane {
    pieces: Vec<Piece>,
    /// How long it is now, and once everything has come to rest.
    width: f32,
    rest: f32,
    /// The middle of every button once it has come to rest.
    middles: Vec<(String, f32)>,
}

/// What a lane held the last time.
#[derive(Clone)]
struct Known {
    id: String,
    width: f32,
    ends: (bool, bool),
    fill: Color,
}

thread_local! {
    static HELD: RefCell<HashMap<String, Vec<Known>>> = RefCell::new(HashMap::new());
}

/// The next time this bar is drawn, everything on it is just there.
fn forget(output: &str) {
    HELD.with_borrow_mut(|held| held.retain(|lane, _| !lane.starts_with(output)));
}

/// Puts what has left back between what is still there, in the order it was in.
fn with_gone(now: Vec<(Known, Option<Segment>)>, before: &[Known], is_left: impl Fn(&Known) -> bool) -> Vec<(Known, Option<Segment>)> {
    let mut all = now;

    for (index, known) in before.iter().enumerate() {
        if all.iter().any(|(other, _)| other.id == known.id) || !is_left(known) {
            continue;
        }

        let place = before[..index].iter().rev().find_map(|before| all.iter().position(|(other, _)| other.id == before.id));

        all.insert(place.map_or(0, |place| place + 1), (known.clone(), None));
    }

    all
}

/// Lines the buttons up. New ones grow out of nothing and others shrink away, and everything
/// between and behind them moves along.
fn lane(name: &str, groups: Groups, m: &Measures) -> Lane {
    let rest = whole_of(&groups, m);

    let mut middles = Vec::new();
    let mut now = Vec::new();
    let mut at = 0.0;

    for group in groups {
        let last = group.len() - 1;

        for (index, segment) in group.into_iter().enumerate() {
            middles.push((segment.id.clone(), at + segment.width / 2.0));

            at += segment.width + if index == last { m.apart } else { JOINT };

            let known =
                Known { id: segment.id.clone(), width: segment.width, ends: (index == 0, index == last), fill: segment.fill };

            now.push((known, Some(segment)));
        }
    }

    let before = HELD.with_borrow(|held| held.get(name).cloned());

    let place = |id: &str| format!("bar {name} {id}");

    // the first time everything is there at once
    if before.is_none() {
        for (known, _) in &now {
            motion::put(&format!("present {}", place(&known.id)), 1.0);
        }
    }

    let all = with_gone(now, &before.unwrap_or_default(), |known| motion::present(&place(&known.id), false) > 0.0);

    HELD.with_borrow_mut(|held| held.insert(String::from(name), all.iter().map(|(known, _)| known.clone()).collect()));

    let mut pieces = Vec::new();
    let mut at = 0.0;

    // how much there is in front of a button to keep away from
    let mut before = 0.0_f32;

    for (known, segment) in all {
        let id = place(&known.id);

        let here = motion::present(&id, segment.is_some());

        let width = spring(format!("{id} width"), known.width).max(1.0) * here;
        let gap = glide(format!("{id} gap"), if known.ends.0 { m.apart } else { JOINT }, STEADY);

        let end = |which: &str, last: bool| glide(format!("{id} {which}"), if last { 1.0 } else { 0.0 }, STEADY);

        at += gap * here.min(before);

        before = before.max(here);

        pieces.push(Piece { x: at, width, here, ends: (end("first", known.ends.0), end("last", known.ends.1)), fill: known.fill, segment });

        at += width;
    }

    Lane { pieces, width: at, rest, middles }
}

fn note_places(output: &str, lanes: [&Lane; 3], starts: [f32; 3]) {
    let mut known = places();

    known.retain(|id, _| !id.starts_with(output));

    for (lane, start) in lanes.into_iter().zip(starts) {
        known.extend(lane.middles.iter().map(|(id, middle)| (id.clone(), start + middle)));
    }
}

/// Draws a button this wide. Its content keeps the room it will have, so nothing in it moves.
fn pill_of(segment: Segment, width: f32, ends: (f32, f32), here: f32) -> Rectangle {
    let Segment { id, width: room, content, fill, ink, round, press, scroll, .. } = segment;

    let size = size();

    let rounded = spring(format!("bar round {id}"), if round { 1.0 } else { 0.0 });

    let inner = squeezed(&id, 6.0 + (size / 2.0 - 6.0) * rounded, 12.0);
    let outer = squeezed(&id, size / 2.0, 10.0);

    let corner = |end: f32| (inner + (outer - inner) * end).min(width / 2.0).max(0.0);

    let fill = motion::color(&format!("bar fill {id}"), fill);
    let fill = if press.is_some() { lit(&id, fill, ink) } else { fill };

    let content = Rectangle::new()
        .width(room)
        .height(size)
        .align_child(Center, Center)
        .child(Row::new(vec![content]).align(Center));

    let content = if here < 1.0 { content.opacity(here) } else { content };

    let mut body = Rectangle::new()
        .width(width.max(1.0))
        .height(size)
        .radius_top_left(corner(ends.0))
        .radius_bottom_left(corner(ends.0))
        .radius_top_right(corner(ends.1))
        .radius_bottom_right(corner(ends.1))
        .fill(if here < 1.0 { alpha(fill, here) } else { fill })
        .align_child(Center, Center)
        .child(content);

    if width < room - 0.5 {
        body = body.clip();
    }

    if let Some(press) = press {
        let pressed = id.clone();

        body = tap_with(body, &id, move |button| {
            *PRESSED.lock().unwrap_or_else(PoisonError::into_inner) = pressed.clone();

            press(button);
        });
    }

    match scroll {
        Some(scroll) => body.on_scroll(scroll),
        None => body,
    }
}

fn build(c: &Scheme, output: &str, item: BarItem, room: &Room) -> Vec<Segment> {
    let id = |name: &str| format!("{output} {name}");

    let one = |segment: Option<Segment>| segment.into_iter().collect::<Vec<_>>();

    match item {
        BarItem::Launcher => vec![
            Segment::new(c, id("launcher"), icon(icons::SEARCH, sign(), c.on_surface))
                .label(t("Search", "Поиск"))
                .opens(c, output, Panel::Launcher),
        ],
        BarItem::Workspaces => one(workspaces(c, output)),
        BarItem::ActiveWindow => one(active_window(c, output, room)),
        BarItem::Weather => one(weather_item(c, output)),
        BarItem::Resources => vec![resources(c, output)],
        BarItem::Media => media(c, output, room),
        BarItem::Visualizer => one(visualizer(c, output)),
        BarItem::Screenshot => vec![
            Segment::new(c, id("screenshot"), icon(icons::SCREENSHOT_REGION, sign(), c.on_surface))
                .label(t("Screenshot", "Снимок экрана"))
                .press(|button| capture::screenshot(if button == Button::Right { Shot::Screen } else { Shot::Region })),
        ],
        BarItem::Record => vec![record(c, output)],
        BarItem::Picker => vec![
            Segment::new(c, id("picker"), icon(icons::COLORIZE, sign(), c.on_surface))
                .label(t("Color picker", "Пипетка"))
                .press(|_| capture::pick_color()),
        ],
        BarItem::Wallpapers => {
            let target = String::from(output);

            vec![
                Segment::new(c, id("wallpaper"), icon(icons::WALLPAPER, sign(), c.on_surface))
                    .label(t("Wallpapers", "Обои"))
                    .opens(c, output, Panel::Wallpapers)
                    .press(move |button| {
                        if button == Button::Right {
                            crate::services::wallpapers::random();
                        } else {
                            Panels::toggle(Panel::Wallpapers, &target);
                        }
                    }),
            ]
        }
        BarItem::Layout => one(layout(c, output)),
        BarItem::Plugin(name) => one(plugin(c, output, name)),
        BarItem::Tray => tray_items(c, output),
        BarItem::Clock => vec![clock(c, output)],
        BarItem::Notifications => vec![notifications(c, output)],
        BarItem::Settings => vec![
            Segment::new(c, id("settings"), icon(icons::SETTINGS, sign(), c.on_surface))
                .label(t("Settings", "Настройки"))
                .press(|button| {
                    if button == Button::Right { windows::tools::open() } else { windows::settings::open() }
                }),
        ],
        BarItem::Power => vec![
            Segment::new(c, id("power"), icon(icons::POWER_SETTINGS_NEW, sign(), c.on_surface))
                .label(t("Power", "Питание"))
                .opens(c, output, Panel::Power),
        ],
        BarItem::Todo => vec![todo(c, output)],
        BarItem::Clipboard => vec![
            Segment::new(c, id("clipboard"), icon(icons::CONTENT_PASTE, sign(), c.on_surface))
                .label(t("Clipboard", "Буфер обмена"))
                .opens(c, output, Panel::Clipboard),
        ],
        // these are drawn together by `status`
        BarItem::Volume | BarItem::Network | BarItem::Bluetooth | BarItem::Battery => Vec::new(),
    }
}

struct Slot {
    index: u32,
    id: Option<i64>,
    label: String,
    active: bool,
    used: bool,
    urgent: bool,
}

/// The workspaces of this monitor, plus the empty ones that are always shown.
fn slots(output: &str, numerals: Numerals, always: u32) -> Vec<Slot> {
    let workspaces = held::<Workspaces>();

    let here: Vec<_> = workspaces
        .list()
        .iter()
        .filter(|workspace| workspace.output().is_none_or(|name| name == output))
        .collect();

    let several = workspaces.list().iter().any(|workspace| workspace.output().is_some_and(|name| name != output));

    // niri makes workspaces as they are needed, and with several monitors the numbers are shared
    let last = if compositor() == Compositor::Niri || several { 0 } else { always };

    let mut slots: Vec<Slot> = here
        .iter()
        .map(|workspace| Slot {
            index: workspace.index(),
            id: Some(workspace.id()),
            label: workspace.name().filter(|name| name.parse::<u32>().is_err()).map_or_else(
                || numeral(workspace.index(), numerals),
                |name| name.chars().next().map(String::from).unwrap_or_default(),
            ),
            active: workspace.active(),
            used: workspace.windows() > 0,
            urgent: workspace.urgent(),
        })
        .collect();

    for index in 1..=last {
        if !slots.iter().any(|slot| slot.index == index) {
            slots.push(Slot { index, id: None, label: numeral(index, numerals), active: false, used: false, urgent: false });
        }
    }

    slots.sort_by_key(|slot| slot.index);

    slots
}

fn numeral(index: u32, numerals: Numerals) -> String {
    const KANJI: [&str; 10] = ["一", "二", "三", "四", "五", "六", "七", "八", "九", "十"];

    match numerals {
        Numerals::Kanji => KANJI.get(index.wrapping_sub(1) as usize).map_or_else(|| index.to_string(), |sign| String::from(*sign)),
        Numerals::Arabic => index.to_string(),
        Numerals::Dots => String::from("•"),
    }
}

fn go(id: Option<i64>, index: u32) {
    match (id, compositor()) {
        (Some(id), _) => Workspaces::focus(id),
        (None, Compositor::Sway) => amane::spawn(&format!("swaymsg workspace number {index}")),
        (None, _) => Workspaces::focus(i64::from(index)),
    }
}

/// The workspaces, as marks in one segment. The one in use is a wide pill, the ones with windows
/// are numbered, and the empty ones are dots.
fn workspaces(c: &Scheme, output: &str) -> Option<Segment> {
    let cell = size() - 6.0;
    let wide = cell + 14.0;

    let bar = Settings::read().config.bar.clone();

    let slots = slots(output, bar.numerals, bar.workspaces);

    if slots.is_empty() {
        return None;
    }

    let active = slots.iter().position(|slot| slot.active);

    let mut cells: Items = Vec::new();
    let mut total = 0.0;

    for slot in &slots {
        let id = format!("{output} workspace {}", slot.index);

        let chosen = spring(format!("{id} chosen"), if slot.active { 1.0 } else { 0.0 });
        let amount = glide(format!("{id} fill"), if slot.active { 1.0 } else { 0.0 }, QUICK);

        let width = (cell + (wide - cell) * chosen) * motion::present(&id, true);

        total += width;

        let (rest, ink) = match slot {
            Slot { urgent: true, active: false, .. } => (c.error_container, c.on_error_container),
            Slot { used: true, .. } => (c.surface_container_highest, c.on_surface),
            _ => (alpha(c.surface_container_highest, 0.0), c.on_surface_variant),
        };

        let fill = if amount > 0.0 { mix(alpha(rest, 1.0), c.primary, amount) } else { rest };
        let ink = mix(ink, c.on_primary, amount);

        let quiet = !slot.used && !slot.active && !slot.urgent && !motion::is_hovered(&id);

        let mark: Box<dyn Widget> = if quiet || bar.numerals == Numerals::Dots {
            let size = if quiet { 5.0 } else { 7.0 };

            Box::new(Rectangle::new().width(size).height(size).radius(Full).fill(ink))
        } else {
            Box::new(strong(slot.label.as_str(), letters(), ink))
        };

        let (target, index) = (slot.id, slot.index);

        cells.push(Box::new(tap(
            Rectangle::new()
                .width(width)
                .height(cell)
                .padding(Padding { top: 1.0, right: 1.0, bottom: 1.0, left: 1.0 })
                .child(
                    Rectangle::new()
                        .width(Parent)
                        .height(Parent)
                        .radius(squeezed(&id, (cell - 2.0) / 2.0, 6.0))
                        .fill(lit(&id, fill, ink))
                        .align_child(Center, Center)
                        .child(Row::new(vec![mark])),
                ),
            &id,
            move || go(target, index),
        )));
    }

    let order: Vec<(Option<i64>, u32)> = slots.iter().map(|slot| (slot.id, slot.index)).collect();

    let mut segment = Segment::new(c, format!("{output} workspaces"), Row::new(cells)).scroll(move |scroll| {
        let Some(active) = active else {
            return;
        };

        let next = if scroll.y > 0.0 { active + 1 } else { active.wrapping_sub(1) };

        if let Some((id, index)) = order.get(next) {
            go(*id, *index);
        }
    });

    segment.width = total.round() + 6.0;

    Some(segment)
}

/// What the window in use is called in the bar, or nothing.
fn focused_name() -> String {
    let windows = Windows::read();

    windows.focused().map(|window| window_name(&held::<amane::Apps>(), &window.app, &window.title)).unwrap_or_default()
}

fn active_window(c: &Scheme, output: &str, room: &Room) -> Option<Segment> {
    let windows = Windows::read();
    let apps = held::<amane::Apps>();

    let window = windows.focused()?;

    let name = window_name(&apps, &window.app, &window.title);

    if name.is_empty() {
        return None;
    }

    let mut row: Items = Vec::new();

    let known = app_icon(&apps, &window.app).is_some() || own_symbol(&window.app).is_some();

    if known || room.window < 1.0 {
        row.push(Box::new(ui::app(c, &window.app, sign())));
    }

    let id = format!("{output} window");

    if room.window >= 1.0 {
        row.push(Box::new(line(&id, strong(name.as_str(), letters(), c.on_surface), name.as_str(), room.window)));
    }

    Some(
        Segment::new(c, id, Row::new(row).gap(8.0).align(Center))
            .label(clipped(&window.title, 60))
            .opens(c, output, Panel::Windows),
    )
}

/// A name that is cut when it is too long. Another one comes up from below.
fn line(id: &str, words: amane::Text, name: &str, most: f32) -> Rectangle {
    let new = motion::fresh(&format!("bar line {id}"), name);

    let width = (width_of(&words) + 1.0).min(most.round());

    let words = Rectangle::new().width(width).height(sign()).align_child(Align::Start, Center).child(words.elide());

    let words = if new < 1.0 { words.opacity(new).translate(0.0, (1.0 - new) * 8.0) } else { words };

    Rectangle::new().width(width).height(sign()).child(words)
}

/// Titles of web pages have no end.
fn clipped(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return String::from(text);
    }

    let start: String = text.chars().take(most).collect();

    format!("{}…", start.trim_end())
}

fn weather_item(c: &Scheme, output: &str) -> Option<Segment> {
    let weather = Weather::read();
    let now = weather.forecast.as_ref()?;

    let row = Row::new(children![
        sky(c, now.code, now.day, sign() + 2.0),
        strong(weather::degrees(now.temperature), letters(), c.on_surface),
    ])
    .gap(6.0)
    .align(Center);

    Some(
        Segment::new(c, format!("{output} weather"), row)
            .label(weather::describe(now.code))
            .opens(c, output, Panel::Weather),
    )
}

fn resources(c: &Scheme, output: &str) -> Segment {
    let stats = Stats::read();

    let around = size() - 6.0;

    let part = |symbol: &str, value: f32| {
        let front = if value > 0.9 { c.error } else { c.primary };

        let ring = Stack::new(children![
            small_ring(glide(format!("{output} load {symbol}"), value, 600), around, 2.5, front, c.surface_container_highest),
            ui::boxed(around, around, icon(symbol, sign() - 6.0, c.on_surface)),
        ])
        .width(around)
        .height(around);

        let number = Rectangle::new().width(30.0).height(sign()).align_child(Align::Start, Center);

        Row::new(children![ring, number.child(strong(format!("{:.0}%", value * 100.0), SMALL, c.on_surface))])
            .gap(5.0)
            .align(Center)
    };

    let row = Row::new(children![part(icons::MEMORY, stats.cpu), part(icons::MEMORY_ALT, stats.memory())]).gap(6.0);

    let mut segment = Segment::new(c, format!("{output} resources"), row)
        .opens(c, output, Panel::Resources);

    segment.width -= 8.0;

    segment
}

fn media(c: &Scheme, output: &str, room: &Room) -> Vec<Segment> {
    let media = Media::read();

    if media.title().is_empty() {
        return Vec::new();
    }

    let track = Track::read();
    let playhead = Playhead::read();

    let playing = media.playing();

    let around = size() - 4.0;
    let inside = around - 8.0;

    let cover = Rectangle::new().width(inside).height(inside).radius(Full);

    let cover = match &track.cover {
        Some(path) => cover.fill(Image::cover(path).thumbnail(64, 64)),
        None => cover
            .fill(c.surface_container_highest)
            .align_child(Center, Center)
            .child(icon(icons::MUSIC_NOTE, sign() - 6.0, c.on_surface)),
    };

    let part = if playhead.length.is_zero() { 0.0 } else { playhead.position.as_secs_f32() / playhead.length.as_secs_f32() };

    // whole steps: the ring moves too slowly for anything finer to be seen
    let part = (part * 120.0).round() / 120.0;

    let cover = Stack::new(children![
        small_ring(part, around, 2.5, c.primary, c.surface_container_highest),
        ui::boxed(around, around, cover),
    ])
    .width(around)
    .height(around);

    let id = format!("{output} media");

    let mut row: Items = vec![
        Box::new(cover),
        Box::new(line(&id, strong(media.title(), letters(), c.on_surface), media.title(), room.title)),
    ];

    if !media.artist().is_empty() && room.artist >= 1.0 {
        let artist = text(media.artist(), letters(), c.on_surface_variant);

        row.push(Box::new(line(&format!("{id} artist"), artist, media.artist(), room.artist)));
    }

    let mut song = Segment::new(c, id, Row::new(row).gap(8.0).align(Center)).opens(c, output, Panel::Media);

    // the cover sits as close to the end as it does to the top
    song.width -= 6.0;

    let control = |name: &str, symbol: &str, action: fn()| {
        Segment::new(c, format!("{output} {name}"), icon(symbol, sign() + 2.0, c.on_surface)).press(move |_| action())
    };

    let on = glide(format!("{output} playing"), if playing { 1.0 } else { 0.0 }, QUICK);

    let symbol = if playing { icons::PAUSE } else { icons::PLAY_ARROW };

    let mut toggle = control("play", symbol, Media::play_pause);

    toggle.round = playing;
    toggle.fill = if playing { c.primary } else { c.surface_container_high };
    toggle.content = Box::new(icon(symbol, sign() + 2.0, mix(c.on_surface, c.on_primary, on)));

    vec![
        song,
        control("previous", icons::SKIP_PREVIOUS, Media::previous),
        toggle,
        control("next", icons::SKIP_NEXT, Media::next),
    ]
}

/// The sound's bands as upright bars.
fn visualizer(c: &Scheme, output: &str) -> Option<Segment> {
    if !Media::read().playing() {
        return None;
    }

    let bands = Visualizer::read().bands;

    let bars: Items = bands
        .iter()
        .map(|level| {
            let height = 3.0 + level.powf(1.4) * (sign() - 1.0);

            Box::new(Rectangle::new().width(3.0).height(height).radius(1.5).fill(c.primary)) as Box<dyn Widget>
        })
        .collect();

    Some(Segment::new(c, format!("{output} visualizer"), Row::new(bars).gap(3.0).align(Center)))
}

fn record(c: &Scheme, output: &str) -> Segment {
    let recording = Recording::read();

    let id = format!("{output} record");

    if !recording.active() {
        return Segment::new(c, id, icon(icons::VIDEOCAM, sign(), c.on_surface))
            .label(t("Record", "Запись экрана"))
            .press(|button| capture::toggle_recording(button == Button::Right));
    }

    let ink = c.on_error_container;

    let row = Row::new(children![icon(icons::STOP, sign(), ink), strong(time_text(recording.elapsed()), SMALL, ink)])
        .gap(5.0)
        .align(Center);

    let mut segment =
        Segment::new(c, id, row).colored((c.error_container, ink)).press(|_| capture::toggle_recording(false));

    segment.round = true;

    segment
}

fn layout(c: &Scheme, output: &str) -> Option<Segment> {
    let layout = Layout::read();
    let name = layout.name()?;

    let short = strong(layout::short(name), letters(), c.on_surface);

    Some(Segment::new(c, format!("{output} layout"), short).label(name).press(|_| Layout::next()))
}

/// The monitors whose tray is unfolded.
static UNFOLDED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn unfolded(output: &str) -> bool {
    UNFOLDED.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|known| known == output)
}

fn fold(output: &str) {
    let mut unfolded = UNFOLDED.lock().unwrap_or_else(PoisonError::into_inner);

    match unfolded.iter().position(|known| known == output) {
        Some(index) => drop(unfolded.swap_remove(index)),
        None => unfolded.push(String::from(output)),
    }
}

fn tray_items(c: &Scheme, output: &str) -> Vec<Segment> {
    let tray = Tray::read();

    let folds = Settings::read().config.bar.fold_tray;
    let open = !folds || unfolded(output);

    let mut segments = Vec::new();

    for item in tray.items.iter().filter(|_| open) {
        let id = format!("{output} tray {}{}", item.service, item.path);

        let picture: Box<dyn Widget> = match &item.icon {
            Some(path) => Box::new(ui::tint::picture(c, path, sign())),
            None => Box::new(icon(icons::APPS_OUTAGE, sign(), c.on_surface)),
        };

        let (item, target) = (item.clone(), String::from(output));

        let title = item.title.clone();
        let wants = item.wants_attention;

        let segment = Segment::new(c, id, Row::new(vec![picture])).label(title).press(move |button| {
            if button == Button::Left && !item.only_menu {
                tray::activate(&item);
            } else if !item.menu.is_empty() {
                tray::open_menu(&item);
                Panels::toggle(Panel::TrayMenu, &target);
            }
        });

        segments.push(if wants { segment.colored((c.tertiary_container, c.on_tertiary_container)) } else { segment });
    }

    if folds && !tray.items.is_empty() {
        // it points to where the icons come out, and back once they are there
        let turn = spring(format!("{output} tray turn"), if open { 180.0 } else { 0.0 });

        let calls = !open && tray.items.iter().any(|item| item.wants_attention);

        let (fill, ink) = if calls { (c.tertiary_container, c.on_tertiary_container) } else { (c.surface_container_high, c.on_surface) };

        let arrow = ui::boxed(sign(), sign(), icon(icons::CHEVRON_LEFT, sign(), ink)).rotate(turn);

        let target = String::from(output);

        segments.push(
            Segment::new(c, format!("{output} fold"), arrow)
                .colored((fill, ink))
                .label(t("Tray", "Трей"))
                .press(move |_| fold(&target)),
        );
    }

    segments
}

/// Network, Bluetooth, sound and battery: one button that opens the switches for all of them.
fn status(c: &Scheme, output: &str, items: &[BarItem]) -> Option<Segment> {
    let audio = held::<Audio>();
    let network = held::<Network>();
    let bluetooth = held::<Bluetooth>();
    let battery = held::<Battery>();

    let mut row: Items = Vec::new();
    let mut says: Vec<String> = Vec::new();

    for item in items {
        match item {
            BarItem::Network => {
                let (symbol, name) = match network.link() {
                    Link::Wifi => (ui::wifi_icon(network.strength()), network.ssid()),
                    Link::Wired => (icons::LAN, t("Wired", "Кабель")),
                    Link::Other => (icons::VPN_KEY, t("Connected", "Есть сеть")),
                    Link::Offline => (icons::WIFI_OFF, t("Offline", "Нет сети")),
                };

                row.push(Box::new(icon(symbol, sign(), if network.connected() { c.on_surface } else { c.on_surface_variant })));
                says.push(String::from(name));
            }
            BarItem::Bluetooth if bluetooth.powered() => {
                let device = bluetooth.devices().iter().find(|device| device.connected());

                let symbol = if device.is_some() { icons::BLUETOOTH_CONNECTED } else { icons::BLUETOOTH };

                row.push(Box::new(icon(symbol, sign(), c.on_surface)));
                says.extend(device.map(|device| String::from(device.name())));
            }
            BarItem::Volume => {
                row.push(Box::new(icon(ui::volume_icon(audio.volume(), audio.muted()), sign(), c.on_surface)));

                says.push(if audio.muted() {
                    String::from(t("Muted", "Без звука"))
                } else {
                    format!("{} {}%", t("Volume", "Громкость"), audio.volume())
                });
            }
            BarItem::Battery if battery.present() => {
                let low = battery.percent() <= 15 && !battery.charging();

                let ink = if low { c.error } else { c.on_surface };

                row.push(Box::new(
                    Row::new(children![
                        icon(ui::battery_icon(battery.percent(), battery.charging()), sign(), ink),
                        strong(format!("{}%", battery.percent()), SMALL, ink),
                    ])
                    .gap(3.0)
                    .align(Center),
                ));
            }
            _ => {}
        }
    }

    if row.is_empty() {
        return None;
    }

    let target = String::from(output);

    // one that stands by itself is about nothing else
    let page = match items {
        [BarItem::Volume] => control::Page::Sound,
        [BarItem::Bluetooth] => control::Page::Bluetooth,
        _ => control::Page::Main,
    };

    let id = format!("{output} status {}", items[0].key());

    let mut segment = Segment::new(c, id.clone(), Row::new(row).gap(10.0).align(Center)).label(clipped(&says.join(", "), 60));

    if !pressed().starts_with(&format!("{output} status")) || pressed() == id {
        segment = segment.opens(c, output, Panel::Control);
    }

    let segment = segment.press(move |button| {
        if button != Button::Left {
            return Audio::toggle_mute();
        }

        Panels::toggle(Panel::Control, &target);

        if Panels::read().is_open(Panel::Control) {
            control::go(page);
        }
    });

    Some(if items.contains(&BarItem::Volume) {
        segment.scroll(|scroll: Scroll| {
            let step = if scroll.y < 0.0 { 5 } else { -5 };

            Audio::set_volume((i32::from(held::<Audio>().volume()) + step).clamp(0, 100) as u8);
        })
    } else {
        segment
    })
}

fn clock(c: &Scheme, output: &str) -> Segment {
    let clock = Clock::read();

    let mut row: Items = vec![Box::new(strong(clock.time(), letters() + 1.0, c.on_surface))];

    if Settings::read().config.bar.date {
        row.push(Box::new(text(clock.short_date(), letters(), c.on_surface_variant)));
    }

    let row = Row::new(row).gap(8.0).align(Center);

    Segment::new(c, format!("{output} clock"), row)
        .opens(c, output, Panel::Calendar)
}

fn todo(c: &Scheme, output: &str) -> Segment {
    // read so that something that becomes late shows it
    let _now = Clock::read();

    let (open, late) = Todo::read().open();

    let (fill, ink) = if late { (c.error_container, c.on_error_container) } else { (c.surface_container_high, c.on_surface) };

    let mut row: Items = vec![Box::new(icon(icons::CHECKLIST, sign(), ink))];

    if open > 0 {
        row.push(Box::new(strong(open.to_string(), SMALL, ink)));
    }

    Segment::new(c, format!("{output} todo"), Row::new(row).gap(5.0).align(Center))
        .colored((fill, ink))
        .label(t("To-do", "Дела"))
        .opens(c, output, Panel::Todo)
}

fn notifications(c: &Scheme, output: &str) -> Segment {
    let waiting = held::<Notifications>().list().len();
    let quiet = Settings::read().config.notifications.quiet;

    let symbol = if quiet { icons::NOTIFICATIONS_OFF } else { icons::NOTIFICATIONS };

    let (fill, ink) =
        if waiting > 0 && !quiet { (c.tertiary_container, c.on_tertiary_container) } else { (c.surface_container_high, c.on_surface) };

    let mut row: Items = vec![Box::new(icon(symbol, sign(), ink))];

    if waiting > 0 {
        row.push(Box::new(strong(waiting.to_string(), SMALL, ink)));
    }

    let target = String::from(output);

    Segment::new(c, format!("{output} notifications"), Row::new(row).gap(5.0).align(Center))
        .colored((fill, ink))
        .label(t("Notifications", "Уведомления"))
        .opens(c, output, Panel::Notifications)
        // a right click turns do not disturb on and off
        .press(move |button| {
            if button == Button::Right {
                Settings::change(|config| config.notifications.quiet = !config.notifications.quiet);
            } else {
                Panels::toggle(Panel::Notifications, &target);
            }
        })
}
