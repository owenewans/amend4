//! The bar: what sits in it, and the six ways it can meet the edge of the screen.
//!
//! What belongs together is joined into one group of segments, a Material connected button group:
//! round where the group ends, tight where it goes on. A segment lights up under the pointer,
//! and rounds off completely while the panel it opens is there.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use amane::{
    Align, Audio, Battery, Bluetooth, Button, Center, Color, Full, Image, Layer, LayerWindow, Link, Media,
    Monitor, Network, Notifications, Padding, Parent, Rectangle, Row, Scroll, Service, Stack, Vertical, Widget,
    Workspaces, Zone, children,
};

use super::{arrange, frame};
use crate::config::{BarItem, BarStyle, Edge, FrameColor, Numerals, Settings};
use crate::i18n::t;
use crate::services::capture::{self, Recording, Shot};
use crate::services::clock::Clock;
use crate::services::layout::{self, Layout};
use crate::services::stats::Stats;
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
use crate::ui::motion::{self, QUICK, glide, spring};
use crate::ui::shapes::{Side, inner_corner};
use crate::ui::sky::sky;
use crate::ui::{self, BODY, Items, SMALL, icon, icons, joined, lit, small_ring, squeezed, strong, tap, tap_with, text, width_of};
use crate::windows;

pub const HEIGHT: f32 = 44.0;

/// How far a floating bar stays from the frame.
const FLOAT: f32 = 8.0;

/// The height of a segment, and the size of the icons in it.
const SEGMENT: f32 = 32.0;
const ICON: f32 = 20.0;

/// The space inside a group, and between two of them.
const JOINT: f32 = 2.0;
const APART: f32 = 8.0;

/// Room under the bar for the label of what the pointer rests on.
const LABELS: f32 = 72.0;

thread_local! {
    /// How far along the bar the pointer is.
    static POINTER: Cell<f32> = const { Cell::new(0.0) };
}

/// The space the bar takes from its edge, frame included.
pub fn thickness() -> f32 {
    let settings = Settings::read();

    let gap = if settings.config.bar.style == BarStyle::Float { FLOAT } else { 0.0 };

    frame::thickness(&settings.config) + HEIGHT + gap
}

pub fn at_bottom() -> bool {
    Settings::read().config.bar.edge == Edge::Bottom
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let c = Theme::colors();
    let settings = Settings::read();

    let config = &settings.config;
    let bar = &config.bar;

    let (thick, radius) = (frame::thickness(config), frame::radius(config));

    let bottom = bar.edge == Edge::Bottom;
    let width = monitor.width as f32;

    let reserved = thickness();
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
    let deep = from + HEIGHT - top;

    let mut layers: Items = Vec::new();

    // while the bar is rearranged, the editor draws what is on it
    let nothing: &[BarItem] = &[];

    let parts: [&[BarItem]; 3] = if arrange::on(&monitor.name) { [nothing; 3] } else { [&bar.left, &bar.center, &bar.right] };

    let [left, center, right] = fitting(&c, monitor, parts, width - thick * 2.0);

    let inset = 8.0 + if bar.style == BarStyle::Float { FLOAT } else { 0.0 };
    let ends = (from + inset, to - inset);

    places().retain(|id, _| !id.starts_with(monitor.name.as_str()));

    let left = draw(&c, left, Align::Start, ends, bottom);
    let center = draw(&c, center, Align::Center, ends, bottom);
    let right = draw(&c, right, Align::End, ends, bottom);

    let (left_width, center_width, right_width) =
        (width_of(&left) + 16.0, width_of(&center) + 16.0, width_of(&right) + 16.0);

    let top_left = || side(Side::TopLeft, Side::BottomLeft);
    let top_right = || side(Side::TopRight, Side::BottomRight);

    let float = if bar.style == BarStyle::Float { FLOAT } else { 0.0 };

    // what stands outside the shape of a style gets a pill, or it is lost on a bright wallpaper
    let pill = |x: f32, width: f32| {
        const TALL: f32 = SEGMENT + 6.0;

        (width > 16.0).then(|| {
            let (x, y) = (x + 5.0, from + (HEIGHT - TALL) / 2.0);

            Box::new(place(x, y, width - 10.0, TALL).radius(Full).fill(ground))
        })
    };

    // the content of the parts starts 8 from the border, and so do their pieces
    let (middle, end) = ((width - center_width) / 2.0, to - right_width);

    // the strips of the border on this side, for styles that do not cover them
    let mut bordered = !grown;

    match bar.style {
        BarStyle::Hug => {
            layers.push(Box::new(place(outer, top, width - outer * 2.0, deep).fill(ground)));
            layers.push(Box::new(corner(from, from + HEIGHT, radius, top_left(), ground)));
            layers.push(Box::new(corner(to - radius, from + HEIGHT, radius, top_right(), ground)));
        }
        BarStyle::Panel => layers.push(Box::new(place(outer, top, width - outer * 2.0, deep).fill(ground))),
        BarStyle::Float => {
            layers.push(Box::new(place(from + FLOAT, from + FLOAT, to - from - FLOAT * 2.0, HEIGHT).radius(Full).fill(ground)));

            bordered = true;
        }
        BarStyle::Islands => {
            for island in [pill(from, left_width), pill(middle, center_width), pill(end, right_width)].into_iter().flatten() {
                layers.push(island);
            }

            bordered = true;
        }
        BarStyle::Notch => {
            for island in [pill(from, left_width), pill(end, right_width)].into_iter().flatten() {
                layers.push(island);
            }

            if center_width > 16.0 {
                layers.push(Box::new(hanging(place(middle, from, center_width, HEIGHT), bottom, true, true).fill(ground)));
                layers.push(Box::new(corner(middle - radius, from, radius, top_right(), ground)));
                layers.push(Box::new(corner(middle + center_width, from, radius, top_left(), ground)));
            }

            bordered = true;
        }
        BarStyle::SplitHug => {
            let (left_deep, right_deep) = (from + left_width - outer, from + right_width - outer);

            layers.push(Box::new(hanging(place(outer, top, left_deep, deep), bottom, false, true).fill(ground)));
            layers.push(Box::new(corner(from + left_width, from, radius, top_left(), ground)));
            layers.push(Box::new(corner(from, from + HEIGHT, radius, top_left(), ground)));

            layers.push(Box::new(hanging(place(to - right_width, top, right_deep, deep), bottom, true, false).fill(ground)));
            layers.push(Box::new(corner(to - right_width - radius, from, radius, top_right(), ground)));
            layers.push(Box::new(corner(to - radius, from + HEIGHT, radius, top_right(), ground)));

            if grown {
                let between = to - right_width - from - left_width;

                layers.push(Box::new(place(from + left_width, 0.0, between, thick).fill(ground)));
            }

            if let Some(island) = pill(middle, center_width) {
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
    let screen = monitor.height as f32;

    layers.push(Box::new(
        place(0.0, 0.0, width, reserved).on_move(|point| POINTER.set(point.x)).on_click(move |button| {
            if button != Button::Right {
                return;
            }

            let x = POINTER.get() - thick;
            let y = if bottom { screen - reserved - thick - 6.0 } else { 6.0 };

            Panels::show_at(Panel::BarMenu, &output, (x, y));
        }),
    ));

    for (row, align) in [(left, Align::Start), (center, Align::Center), (right, Align::End)] {
        layers.push(Box::new(
            place(from, from + float, to - from, HEIGHT)
                .padding(Padding { top: 0.0, right: inset, bottom: 0.0, left: inset })
                .align_child(align, Center)
                .child(row),
        ));
    }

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
        let width = (width_of(&content) + 20.0).max(SEGMENT + 6.0);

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
    let segments: Vec<Segment> =
        if is_status(item) { status(c, output, &[item]).into_iter().collect() } else { build(c, output, item, true) };

    (!segments.is_empty()).then(|| connected(c, segments, |_, _| (0.0, 0.0), false))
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
        BarItem::Plugin(name) => return plugins::item_symbol(name),
    };

    String::from(symbol)
}

fn plugin(c: &Scheme, output: &str, name: &'static str) -> Option<Segment> {
    let plugins = Plugins::read();

    let item = plugins.item(name).filter(|item| item.visible)?;

    let ink = plugins::color(c, &item.color, c.on_surface);

    let mut row: Items = plugins::sign(c, item, ICON, ink).into_iter().collect();

    if !item.text.is_empty() {
        row.push(Box::new(strong(item.text.as_str(), 14.0, ink)));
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

/// The three parts of the bar, with the least needed things left out until they do not meet.
fn fitting(c: &Scheme, monitor: &Monitor, parts: [&[BarItem]; 3], width: f32) -> [Groups; 3] {
    use BarItem::*;

    /// What goes first when there is no room. All of it can still be reached another way.
    const SPARE: [&[BarItem]; 4] = [
        &[],
        &[Visualizer, Screenshot, Record, Picker, Wallpapers],
        &[Visualizer, Screenshot, Record, Picker, Wallpapers, ActiveWindow, Resources],
        &[Visualizer, Screenshot, Record, Picker, Wallpapers, ActiveWindow, Resources, Weather, Media],
    ];

    let output = monitor.name.as_str();

    // nobody should be recorded without seeing it, so then the button is there in any case
    let recording = Recording::read().active();
    let missing = recording && !parts.iter().any(|items| items.contains(&Record));

    let build = |spare: &[BarItem], short: bool| {
        [0, 1, 2].map(|part| {
            let extra = (missing && part == 2).then_some(Record);

            let kept = parts[part].iter().copied().filter(|item| !spare.contains(item) || (recording && *item == Record));

            segments(c, output, &extra.into_iter().chain(kept).collect::<Vec<_>>(), short)
        })
    };

    // room at both ends, and between the parts
    let fits = |[left, center, right]: &[Groups; 3]| {
        let side = whole_of(left).max(whole_of(right)) + 24.0;

        if center.is_empty() {
            whole_of(left) + whole_of(right) + 48.0 <= width
        } else {
            side * 2.0 + whole_of(center) + APART * 2.0 <= width
        }
    };

    let mut parts = build(SPARE[0], false);

    for spare in SPARE {
        if fits(&parts) {
            break;
        }

        parts = build(spare, true);
    }

    parts
}

fn segments(c: &Scheme, output: &str, items: &[BarItem], short: bool) -> Groups {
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
                segments.extend(build(c, output, run[0], short));
            }
        }

        at += length;

        if !segments.is_empty() {
            groups.push(segments);
        }
    }

    groups
}

fn whole_of(groups: &Groups) -> f32 {
    groups.iter().map(|group| length_of(group)).sum::<f32>() + APART * groups.len().saturating_sub(1) as f32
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
        Panel::TrayMenu => Tray::read().menu.as_ref().map(|(item, _)| format!("tray {}{}", item.service, item.path))?,
        Panel::Plugin(name) => format!("plugin {name}"),
        _ => return None,
    };

    let id = format!("{output} {name}");

    // the state of the machine can be told in several places, and opens where it was pressed
    let id = if panel == Panel::Control && pressed().starts_with(&id) { pressed() } else { id };

    places().iter().find(|(known, _)| **known == id || (panel == Panel::Control && known.starts_with(&id))).map(|(_, at)| *at)
}

/// Draws a part of the bar that takes the room between `from` and `to`.
fn draw(c: &Scheme, groups: Groups, side: Align, (from, to): (f32, f32), bottom: bool) -> Row {
    let whole = whole_of(&groups);

    let mut at = match side {
        Align::Start => from,
        Align::End => to - whole,
        _ => (from + to - whole) / 2.0,
    };

    let mut known = places();

    for group in &groups {
        for segment in group {
            known.insert(segment.id.clone(), at + segment.width / 2.0);

            at += segment.width + JOINT;
        }

        at += APART - JOINT;
    }

    drop(known);

    let mut before = 0.0;

    let groups = groups.into_iter().map(|group| {
        let from = before;

        before += length_of(&group) + APART;

        // how far a label may stick out to each side before it leaves the screen
        let room = |at: f32, width: f32| match side {
            Align::Start => (from + at, f32::INFINITY),
            Align::End => (f32::INFINITY, whole - from - at - width),
            _ => (f32::INFINITY, f32::INFINITY),
        };

        Box::new(connected(c, group, room, bottom)) as Box<dyn Widget>
    });

    Row::new(groups.collect()).gap(APART).align(Center)
}

fn length_of(group: &[Segment]) -> f32 {
    group.iter().map(|segment| segment.width).sum::<f32>() + JOINT * group.len().saturating_sub(1) as f32
}

fn connected(c: &Scheme, segments: Vec<Segment>, room: impl Fn(f32, f32) -> (f32, f32), bottom: bool) -> Row {
    let last = segments.len() - 1;

    let labels = Settings::read().config.bar.labels;

    let mut before = 0.0;

    let row = segments.into_iter().enumerate().map(|(index, segment)| {
        let Segment { id, width, content, fill, ink, round, press, scroll, label } = segment;

        let (to_left, to_right) = room(before, width);

        before += width + JOINT;

        // the width springs, so neighbours make room instead of jumping
        let width = spring(format!("bar width {id}"), width);
        let rounded = spring(format!("bar round {id}"), if round { 1.0 } else { 0.0 });

        let inner = squeezed(&id, 6.0 + 10.0 * rounded, 12.0);
        let outer = squeezed(&id, SEGMENT / 2.0, 10.0);

        let body = Rectangle::new()
            .width(width)
            .height(SEGMENT)
            .fill(if press.is_some() { lit(&id, fill, ink) } else { fill })
            .align_child(Center, Center)
            .child(Row::new(vec![content]).align(Center));

        let mut body = joined(body, (index == 0, index == last), outer, inner);

        if let Some(press) = press {
            let pressed = id.clone();

            body = tap_with(body, &id, move |button| {
                *PRESSED.lock().unwrap_or_else(PoisonError::into_inner) = pressed.clone();

                press(button);
            });
        }

        if let Some(scroll) = scroll {
            body = body.on_scroll(scroll);
        }

        let amount = if label.is_empty() || !labels { 0.0 } else { motion::lingers(&id) };

        if amount <= 0.0 {
            return Box::new(body) as Box<dyn Widget>;
        }

        let label = ui::label(c, &label);

        let (wide, tall) = (width_of(&label), ui::height_of(&label));

        let out = (wide - width) / 2.0;

        let x = if out > to_left { -to_left } else { -out.max(wide - width - to_right) };

        let gap = (HEIGHT - SEGMENT) / 2.0 + 8.0 - 4.0 * (1.0 - amount);

        let y = if bottom { -gap - tall } else { SEGMENT + gap };

        let label = Rectangle::new().width(wide).height(tall).translate(x, y).opacity(amount).child(label);

        Box::new(Stack::new(children![body, label]).width(width).height(SEGMENT)) as Box<dyn Widget>
    });

    Row::new(row.collect()).gap(JOINT).align(Center)
}

fn build(c: &Scheme, output: &str, item: BarItem, short: bool) -> Vec<Segment> {
    let id = |name: &str| format!("{output} {name}");

    let one = |segment: Option<Segment>| segment.into_iter().collect::<Vec<_>>();

    match item {
        BarItem::Launcher => vec![
            Segment::new(c, id("launcher"), icon(icons::SEARCH, ICON, c.on_surface))
                .label(t("Search", "Поиск"))
                .opens(c, output, Panel::Launcher),
        ],
        BarItem::Workspaces => one(workspaces(c, output)),
        BarItem::ActiveWindow => one(active_window(c, output)),
        BarItem::Weather => one(weather_item(c, output)),
        BarItem::Resources => vec![resources(c, output)],
        BarItem::Media => media(c, output, short),
        BarItem::Visualizer => one(visualizer(c, output)),
        BarItem::Screenshot => vec![
            Segment::new(c, id("screenshot"), icon(icons::SCREENSHOT_REGION, ICON, c.on_surface))
                .label(t("Screenshot", "Снимок экрана"))
                .press(|button| capture::screenshot(if button == Button::Right { Shot::Screen } else { Shot::Region })),
        ],
        BarItem::Record => vec![record(c, output)],
        BarItem::Picker => vec![
            Segment::new(c, id("picker"), icon(icons::COLORIZE, ICON, c.on_surface))
                .label(t("Color picker", "Пипетка"))
                .press(|_| capture::pick_color()),
        ],
        BarItem::Wallpapers => {
            let target = String::from(output);

            vec![
                Segment::new(c, id("wallpaper"), icon(icons::WALLPAPER, ICON, c.on_surface))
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
            Segment::new(c, id("settings"), icon(icons::SETTINGS, ICON, c.on_surface))
                .label(t("Settings", "Настройки"))
                .press(|button| {
                    if button == Button::Right { windows::tools::open() } else { windows::settings::open() }
                }),
        ],
        BarItem::Power => vec![
            Segment::new(c, id("power"), icon(icons::POWER_SETTINGS_NEW, ICON, c.on_surface))
                .label(t("Power", "Питание"))
                .opens(c, output, Panel::Power),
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
    let workspaces = Workspaces::read();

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
    const CELL: f32 = 26.0;
    const WIDE: f32 = 40.0;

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

        let width = CELL + (WIDE - CELL) * chosen;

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
            Box::new(strong(slot.label.as_str(), 14.0, ink))
        };

        let (target, index) = (slot.id, slot.index);

        cells.push(Box::new(tap(
            Rectangle::new()
                .width(width)
                .height(CELL)
                .padding(Padding { top: 1.0, right: 1.0, bottom: 1.0, left: 1.0 })
                .child(
                    Rectangle::new()
                        .width(Parent)
                        .height(Parent)
                        .radius(squeezed(&id, (CELL - 2.0) / 2.0, 6.0))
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

    segment.width = total + 6.0;

    Some(segment)
}

fn active_window(c: &Scheme, output: &str) -> Option<Segment> {
    let windows = Windows::read();
    let apps = amane::Apps::read();

    let window = windows.focused()?;

    let name = window_name(&apps, &window.app, &window.title);

    if name.is_empty() {
        return None;
    }

    let mut row: Items = Vec::new();

    if app_icon(&apps, &window.app).is_some() || own_symbol(&window.app).is_some() {
        row.push(Box::new(ui::app(c, &window.app, ICON)));
    }

    let label = strong(name.as_str(), 14.0, c.on_surface);
    let width = (width_of(&label) + 1.0).min(180.0);

    row.push(Box::new(Rectangle::new().width(width).height(ICON).align_child(Align::Start, Center).child(label.elide())));

    let id = format!("{output} window");

    Some(
        Segment::new(c, id, Row::new(row).gap(8.0).align(Center))
            .label(clipped(&window.title, 60))
            .opens(c, output, Panel::Windows),
    )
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
        sky(c, now.code, now.day, 22.0),
        strong(weather::degrees(now.temperature), 14.0, c.on_surface),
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

    let part = |symbol: &str, value: f32| {
        let front = if value > 0.9 { c.error } else { c.primary };

        let ring = Stack::new(children![
            small_ring(value, 26.0, 2.5, front, c.surface_container_highest),
            ui::boxed(26.0, 26.0, icon(symbol, 14.0, c.on_surface)),
        ])
        .width(26.0)
        .height(26.0);

        let number = Rectangle::new().width(30.0).height(ICON).align_child(Align::Start, Center);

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

fn media(c: &Scheme, output: &str, short: bool) -> Vec<Segment> {
    let media = Media::read();

    if media.title().is_empty() {
        return Vec::new();
    }

    let track = Track::read();
    let playhead = Playhead::read();

    let playing = media.playing();

    let cover = Rectangle::new().width(20.0).height(20.0).radius(Full);

    let cover = match &track.cover {
        Some(path) => cover.fill(Image::cover(path).thumbnail(64, 64)),
        None => cover
            .fill(c.surface_container_highest)
            .align_child(Center, Center)
            .child(icon(icons::MUSIC_NOTE, 14.0, c.on_surface)),
    };

    let part = if playhead.length.is_zero() { 0.0 } else { playhead.position.as_secs_f32() / playhead.length.as_secs_f32() };

    // whole steps: the ring moves too slowly for anything finer to be seen
    let part = (part * 120.0).round() / 120.0;

    let cover = Stack::new(children![
        small_ring(part, 28.0, 2.5, c.primary, c.surface_container_highest),
        ui::boxed(28.0, 28.0, cover),
    ])
    .width(28.0)
    .height(28.0);

    let title = strong(media.title(), 14.0, c.on_surface);
    let title_width = (width_of(&title) + 1.0).min(170.0);

    let mut row: Items = vec![
        Box::new(cover),
        Box::new(Rectangle::new().width(title_width).height(ICON).align_child(Align::Start, Center).child(title.elide())),
    ];

    if !media.artist().is_empty() && !short {
        let artist = text(media.artist(), 14.0, c.on_surface_variant);
        let width = (width_of(&artist) + 1.0).min(130.0);

        row.push(Box::new(Rectangle::new().width(width).height(ICON).align_child(Align::Start, Center).child(artist.elide())));
    }

    let mut song = Segment::new(c, format!("{output} media"), Row::new(row).gap(8.0).align(Center))
        .opens(c, output, Panel::Media);

    // the cover sits as close to the end as it does to the top
    song.width -= 6.0;

    let control = |name: &str, symbol: &str, action: fn()| {
        Segment::new(c, format!("{output} {name}"), icon(symbol, 22.0, c.on_surface)).press(move |_| action())
    };

    let symbol = if playing { icons::PAUSE } else { icons::PLAY_ARROW };

    let mut toggle = control("play", symbol, Media::play_pause);

    toggle.round = playing;

    if playing {
        toggle = toggle.colored((c.primary, c.on_primary));

        toggle.content = Box::new(icon(symbol, 22.0, c.on_primary));
    }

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
            let height = 3.0 + level.powf(1.4) * 19.0;

            Box::new(Rectangle::new().width(3.0).height(height).radius(1.5).fill(c.primary)) as Box<dyn Widget>
        })
        .collect();

    Some(Segment::new(c, format!("{output} visualizer"), Row::new(bars).gap(3.0).align(Center)))
}

fn record(c: &Scheme, output: &str) -> Segment {
    let recording = Recording::read();

    let id = format!("{output} record");

    if !recording.active() {
        return Segment::new(c, id, icon(icons::VIDEOCAM, ICON, c.on_surface))
            .label(t("Record", "Запись экрана"))
            .press(|button| capture::toggle_recording(button == Button::Right));
    }

    let ink = c.on_error_container;

    let row = Row::new(children![icon(icons::STOP, ICON, ink), strong(time_text(recording.elapsed()), SMALL, ink)])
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

    let sign = strong(layout::short(name), 14.0, c.on_surface);

    Some(Segment::new(c, format!("{output} layout"), sign).label(name).press(|_| Layout::next()))
}

fn tray_items(c: &Scheme, output: &str) -> Vec<Segment> {
    let tray = Tray::read();

    let mut segments = Vec::new();

    for item in &tray.items {
        let id = format!("{output} tray {}{}", item.service, item.path);

        let picture: Box<dyn Widget> = match &item.icon {
            Some(path) => Box::new(ui::tint::picture(c, path, ICON)),
            None => Box::new(icon(icons::APPS_OUTAGE, ICON, c.on_surface)),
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

    segments
}

/// Network, Bluetooth, sound and battery: one button that opens the switches for all of them.
fn status(c: &Scheme, output: &str, items: &[BarItem]) -> Option<Segment> {
    let audio = Audio::read();
    let network = Network::read();
    let bluetooth = Bluetooth::read();
    let battery = Battery::read();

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

                row.push(Box::new(icon(symbol, ICON, if network.connected() { c.on_surface } else { c.on_surface_variant })));
                says.push(String::from(name));
            }
            BarItem::Bluetooth if bluetooth.powered() => {
                let device = bluetooth.devices().iter().find(|device| device.connected());

                let symbol = if device.is_some() { icons::BLUETOOTH_CONNECTED } else { icons::BLUETOOTH };

                row.push(Box::new(icon(symbol, ICON, c.on_surface)));
                says.extend(device.map(|device| String::from(device.name())));
            }
            BarItem::Volume => {
                row.push(Box::new(icon(ui::volume_icon(audio.volume(), audio.muted()), ICON, c.on_surface)));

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
                        icon(ui::battery_icon(battery.percent(), battery.charging()), ICON, ink),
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

            Audio::set_volume((i32::from(Audio::read().volume()) + step).clamp(0, 100) as u8);
        })
    } else {
        segment
    })
}

fn clock(c: &Scheme, output: &str) -> Segment {
    let clock = Clock::read();

    let mut row: Items = vec![Box::new(strong(clock.time(), BODY, c.on_surface))];

    if Settings::read().config.bar.date {
        row.push(Box::new(text(clock.short_date(), 14.0, c.on_surface_variant)));
    }

    let row = Row::new(row).gap(8.0).align(Center);

    Segment::new(c, format!("{output} clock"), row)
        .opens(c, output, Panel::Calendar)
}

fn notifications(c: &Scheme, output: &str) -> Segment {
    let waiting = Notifications::read().list().len();
    let quiet = Settings::read().config.notifications.quiet;

    let symbol = if quiet { icons::NOTIFICATIONS_OFF } else { icons::NOTIFICATIONS };

    let (fill, ink) =
        if waiting > 0 && !quiet { (c.tertiary_container, c.on_tertiary_container) } else { (c.surface_container_high, c.on_surface) };

    let mut row: Items = vec![Box::new(icon(symbol, ICON, ink))];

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
