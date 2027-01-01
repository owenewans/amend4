//! The bar: what sits in it, and the six ways it can meet the edge of the screen.
//!
//! The buttons are joined into groups, Material connected button groups: round where the group
//! ends, tight where it goes on. A segment lights up under the pointer, and rounds off completely
//! while the panel it opens is there.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};

use amane::{
    Align, Audio, Battery, Bluetooth, Button, Center, Color, Column, Full, Horizontal, Image, Layer, LayerWindow,
    Monitor, Notifications, Padding, Parent, Rectangle, Row, Scroll, Stack, Vertical, Widget,
    Zone, children,
};

use super::{arrange, frame};
use crate::config::{Bar, BarItem, BarStyle, Config, Edge, FrameColor, Join, LayoutSign, Numerals, Settings, on_pixels};
use crate::i18n::t;
use crate::services::capture::{self, Recording, Shot};
use crate::services::casts::Casts;
use crate::services::clock::Clock;
use crate::services::held::held;
use crate::services::layout::{self, Layout};
use crate::services::network::Network;
use crate::services::overview::Overview;
use crate::services::player::Media;
use crate::services::stats::Stats;
use crate::services::todo::Todo;
use crate::services::track::{Playhead, Track, time_text};
use crate::services::tray::{self, Tray};
use crate::services::visualizer::Visualizer;
use crate::services::weather::{self, Weather};
use crate::services::windows::{Compositor, Window, Windows, compositor};
use crate::services::{app_icon, own_symbol, window_name, workspaces};
use crate::panels::control;
use crate::plugins::scene::{self, Ledge};
use crate::plugins::{self, Plugins};
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, Theme, alpha, mix};
use crate::ui::motion::{self, QUICK, STEADY, glide, spring};
use crate::ui::shapes::{Side, inner_corner};
use crate::ui::sky::sky;
use crate::ui::{self, Items, SMALL, height_of, icon, icons, lit, small_ring, squeezed, strong, tap, tap_with, text, width_of};
use crate::windows;

/// How far a floating bar stays from the frame.
const FLOAT: f32 = 8.0;

/// The space inside a group.
const JOINT: f32 = 2.0;

/// Room for the label of what the pointer rests on, under the bar and beside an upright one.
const LABELS: f32 = 72.0;
const BESIDE: f32 = 440.0;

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
        let room = |value: f32| on_pixels(value.clamp(0.0, WIDEST));

        Self {
            size: on_pixels(bar.size.clamp(SMALLEST, LARGEST)),
            above: room(bar.above),
            below: room(bar.below),
            sides: room(bar.sides),
            apart: room(bar.apart).max(JOINT),
        }
    }

}

/// Whether the bar and the border are one piece here.
fn covers(config: &Config) -> bool {
    config.frame.color == FrameColor::Bar && matches!(config.bar.style, BarStyle::Hug | BarStyle::Panel)
}

/// How far from the edge of the screen something is that keeps this much space to it. A border in
/// the way is a part of that space, so the bar looks the same with it and without it.
fn from_edge(config: &Config, space: f32) -> f32 {
    /// What is left between a button and a border it does not lie on.
    const CLEAR: f32 = 6.0;

    let thick = frame::thickness(config);

    match config.bar.style {
        BarStyle::Float => thick + on_pixels(FLOAT) + space,
        _ if thick <= 0.0 || covers(config) => space,
        _ => space.max(thick + on_pixels(CLEAR)),
    }
}

/// Where the buttons begin and where the bar ends, counted from the edge it is at.
pub fn depth(config: &Config) -> (f32, f32) {
    let m = Measures::of(&config.bar);

    let (near, far) = if config.bar.edge == Edge::Bottom { (m.below, m.above) } else { (m.above, m.below) };

    let line = from_edge(config, near);

    (line, (line + m.size + far).max(frame::thickness(config)))
}

/// What the bar and the border take from every side of the screen.
#[derive(Clone, Copy)]
pub struct Around {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

pub fn around() -> Around {
    let settings = Settings::read();
    let config = &settings.config;

    let thick = frame::thickness(config);
    let (_, deep) = depth(config);

    let side = |edge: Edge| if config.bar.edge == edge { deep } else { thick };

    Around { left: side(Edge::Left), top: side(Edge::Top), right: side(Edge::Right), bottom: side(Edge::Bottom) }
}

pub fn edge() -> Edge {
    Settings::read().config.bar.edge
}

thread_local! {
    /// How tall the buttons are that are being drawn.
    static SIZE: Cell<f32> = const { Cell::new(32.0) };

    /// Whether they stand on top of each other.
    static UPRIGHT: Cell<bool> = const { Cell::new(false) };
}

fn upright() -> bool {
    UPRIGHT.get()
}

/// Puts what is in one button in a line, along the bar.
fn strung(items: Items, gap: f32) -> Row {
    if upright() {
        Row::new(vec![Box::new(Column::new(items).gap(gap / 2.0).align(Center))])
    } else {
        Row::new(items).gap(gap).align(Center)
    }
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

/// Tells the plugins that draw over the screen where the bar ends: each piece as where it begins,
/// how far it reaches into the screen, how long it is and how round.
fn note_ledges(output: &str, config: &Config, screen: (f32, f32), pieces: &[Option<(f32, f32, f32, f32)>; 3]) {
    let ledges = pieces.iter().flatten().filter_map(|&(x, end, width, radius)| {
        Some(match config.bar.edge {
            Edge::Top => Ledge { x, y: end, width, radius, hangs: true },
            // the lower edge of the screen is told by the shell itself
            Edge::Bottom if radius > 0.0 => Ledge { x, y: screen.1 - end, width, radius, hangs: false },
            _ => return None,
        })
    });

    scene::note(output, "bar", ledges.collect());
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let c = Theme::colors();
    let settings = Settings::read();

    let config = &settings.config;
    let bar = &config.bar;

    let m = Measures::of(bar);

    SIZE.set(m.size);
    UPRIGHT.set(bar.edge.upright());

    let (thick, radius) = (frame::thickness(config), frame::radius(config));

    let edge = bar.edge;
    let screen = (monitor.width, monitor.height);

    // the bar goes along this, wherever it is
    let width = if edge.upright() { screen.1 } else { screen.0 };

    // where the buttons are, and where the bar ends
    let (line, reserved) = depth(config);

    let height = reserved + radius.max(on_pixels(if edge.upright() { BESIDE } else { LABELS }));

    let ground = frame::ground(&c, config);

    // a border in the colour of the bar grows out of it, any other one goes around it
    let grown = thick > 0.0 && config.frame.color == FrameColor::Bar;

    // everything is placed for a bar on top, and turned for the other edges
    let place = |x: f32, y: f32, w: f32, h: f32| {
        let (x, y, w, h) = match edge {
            Edge::Top => (x, y, w, h),
            Edge::Bottom => (x, height - y - h, w, h),
            Edge::Left => (y, x, h, w),
            Edge::Right => (height - y - h, x, h, w),
        };

        Rectangle::new().width(w).height(h).translate(x, y)
    };

    let corner = |x: f32, y: f32, size: f32, side: Side, color: Color| {
        place(x, y, size, size).child(inner_corner(size, turned(side, edge), color))
    };

    let (from, to) = (thick, width - thick);

    // where the bar itself starts, which covers the border when the two are one piece
    let (outer, top) = if grown { (0.0, 0.0) } else { (from, from) };
    let whole = reserved - top;

    // while the bar is rearranged, the editor draws what is on it
    let nothing: &[BarItem] = &[];

    let arranged = arrange::on(&monitor.name);

    if arranged {
        forget(&monitor.name);
    }

    let parts: [&[BarItem]; 3] = if arranged { [nothing; 3] } else { [&bar.left, &bar.center, &bar.right] };

    let inset = from_edge(config, m.sides);
    let ends = (inset, width - inset);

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

    // what stands outside the shape of a style gets a pill, or it is lost on a bright wallpaper
    let around = on_pixels(m.above.min(m.below).min(3.0));

    let pill = |x: f32, width: f32| {
        (width > 1.0).then(|| {
            let (x, y) = (x - around, line - around);

            Box::new(place(x, y, width + around * 2.0, m.size + around * 2.0).radius(Full).fill(ground))
        })
    };

    // a piece that grows out of the edge keeps this much around what is on it
    const ROOM: f32 = 8.0;

    // the strips of the border on this side, for styles that do not cover them
    let mut bordered = !grown;

    let mut layers: Items = Vec::new();

    note_ledges(&monitor.name, config, screen, &{
        let end = line + m.size + around;

        let pills = [(starts[0], left_width), (starts[1], center_width), (starts[2], right_width)].map(|(x, wide)| {
            (wide > 1.0).then_some((x - around, end, wide + around * 2.0, m.size / 2.0 + around))
        });

        let hung = |x: f32, wide: f32| Some((x, reserved, wide, 20.0));

        match bar.style {
            BarStyle::Hug => [Some((from + radius, reserved, to - from - radius * 2.0, 0.0)), None, None],
            BarStyle::Panel => [Some((from, reserved, to - from, 0.0)), None, None],
            BarStyle::Float => [Some((from + FLOAT, reserved, to - from - FLOAT * 2.0, (reserved - from - FLOAT) / 2.0)), None, None],
            BarStyle::Islands => pills,
            BarStyle::Notch => [pills[0], pills[1].and_then(|_| hung(starts[1] - ROOM, center_width + ROOM * 2.0)), pills[2]],
            BarStyle::SplitHug => {
                let (left_end, right_start) = (starts[0] + left_width + ROOM, starts[2] - ROOM);

                [hung(from + radius, left_end - from - radius), pills[1], hung(right_start, to - radius - right_start)]
            }
        }
    });

    match bar.style {
        BarStyle::Hug => {
            layers.push(Box::new(place(outer, top, width - outer * 2.0, whole).fill(ground)));
            layers.push(Box::new(corner(from, reserved, radius, Side::TopLeft, ground)));
            layers.push(Box::new(corner(to - radius, reserved, radius, Side::TopRight, ground)));
        }
        BarStyle::Panel => layers.push(Box::new(place(outer, top, width - outer * 2.0, whole).fill(ground))),
        BarStyle::Float => {
            layers.push(Box::new(place(from + FLOAT, from + FLOAT, to - from - FLOAT * 2.0, reserved - from - FLOAT).radius(Full).fill(ground)));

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
                let (x, wide) = (on_pixels(starts[1] - ROOM), on_pixels(center_width + ROOM * 2.0));

                layers.push(Box::new(hanging(place(x, from, wide, reserved - from), edge, true, true).fill(ground)));
                layers.push(Box::new(corner(x - radius, from, radius, Side::TopRight, ground)));
                layers.push(Box::new(corner(x + wide, from, radius, Side::TopLeft, ground)));
            }

            bordered = true;
        }
        BarStyle::SplitHug => {
            let (left_end, right_start) = (on_pixels(starts[0] + left_width + ROOM), on_pixels(starts[2] - ROOM));

            layers.push(Box::new(hanging(place(outer, top, left_end - outer, whole), edge, false, true).fill(ground)));
            layers.push(Box::new(corner(left_end, from, radius, Side::TopLeft, ground)));
            layers.push(Box::new(corner(from, reserved, radius, Side::TopLeft, ground)));

            layers.push(Box::new(hanging(place(right_start, top, width - outer - right_start, whole), edge, true, false).fill(ground)));
            layers.push(Box::new(corner(right_start - radius, from, radius, Side::TopRight, ground)));
            layers.push(Box::new(corner(to - radius, reserved, radius, Side::TopRight, ground)));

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

        layers.push(Box::new(corner(from, from, radius, Side::TopLeft, paint)));
        layers.push(Box::new(corner(to - radius, from, radius, Side::TopRight, paint)));
    }

    // a right click beside the items is meant for the bar itself
    let output = monitor.name.clone();

    layers.push(Box::new(place(0.0, 0.0, width, reserved).on_click(move |button| {
        if button == Button::Right {
            Panels::show_here(Panel::BarMenu, &output);
        }
    })));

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

                // along the bar and away from it, whichever way the bar goes
                let (long, deep) = if edge.upright() { (tall, wide) } else { (wide, tall) };

                let x = (x + (piece.width - long) / 2.0).min(to - long - 4.0).max(from + 4.0).round();

                labels.push(Box::new(place(x, reserved + 6.0 - 4.0 * (1.0 - amount), long, deep).opacity(amount).child(label)));
            }

            layers.push(Box::new(place(x, line, piece.width.max(1.0), m.size).child(pill_of(segment, piece.width, piece.ends, piece.here))));
        }
    }

    layers.extend(gone);
    layers.extend(labels);

    let far = (height - reserved) as i32;

    let (x, y) = match edge {
        Edge::Top | Edge::Left => (0, 0),
        Edge::Bottom => (0, far),
        Edge::Right => (far, 0),
    };

    let (along, across) = (width as i32, reserved as i32);

    let strip = if edge.upright() {
        amane::InputArea { x, y, width: across, height: along }
    } else {
        amane::InputArea { x, y, width: along, height: across }
    };

    let window = LayerWindow::new();

    let window = match edge {
        Edge::Top => window.width(Full).height(height).anchor_vertical(Vertical::Top),
        Edge::Bottom => window.width(Full).height(height).anchor_vertical(Vertical::Bottom),
        Edge::Left => window.width(height).height(Full).anchor_horizontal(Horizontal::Left),
        Edge::Right => window.width(height).height(Full).anchor_horizontal(Horizontal::Right),
    };

    window
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .reserve(reserved)
        .namespace("amend4-bar")
        .input_region(vec![strip])
        .child(Stack::new(layers).width(Parent).height(Parent))
}

/// A corner of a bar on top, where it is once the bar is at this edge.
fn turned(side: Side, edge: Edge) -> Side {
    match (edge, side) {
        (Edge::Top, side) => side,
        (Edge::Bottom, Side::TopLeft) | (Edge::Left, Side::TopRight) => Side::BottomLeft,
        (Edge::Bottom, Side::TopRight) | (Edge::Right, Side::TopRight) => Side::BottomRight,
        (Edge::Bottom, Side::BottomLeft) | (Edge::Left, Side::TopLeft) => Side::TopLeft,
        (Edge::Bottom, Side::BottomRight) | (Edge::Left, Side::BottomLeft) | (Edge::Right, Side::TopLeft) => Side::TopRight,
        (Edge::Left, Side::BottomRight) => Side::BottomRight,
        (Edge::Right, Side::BottomLeft) => Side::TopLeft,
        (Edge::Right, Side::BottomRight) => Side::BottomLeft,
    }
}

/// Rounds the corners that hang into the screen, at the beginning and at the end.
fn hanging(rectangle: Rectangle, edge: Edge, first: bool, last: bool) -> Rectangle {
    const RADIUS: f32 = 20.0;

    let (first, last) = (if first { RADIUS } else { 0.0 }, if last { RADIUS } else { 0.0 });

    match edge {
        Edge::Top => rectangle.radius_bottom_left(first).radius_bottom_right(last),
        Edge::Bottom => rectangle.radius_top_left(first).radius_top_right(last),
        Edge::Left => rectangle.radius_top_right(first).radius_bottom_right(last),
        Edge::Right => rectangle.radius_top_left(first).radius_bottom_left(last),
    }
}

/// What kind of thing an item is.
#[derive(Clone, Copy, PartialEq)]
enum Family {
    Start,
    Window,
    Facts,
    Player,
    Capture,
    Tray,
    System,
}

fn family(item: BarItem) -> Family {
    match item {
        BarItem::Launcher | BarItem::Workspaces => Family::Start,
        BarItem::ActiveWindow => Family::Window,
        BarItem::Weather | BarItem::Resources => Family::Facts,
        BarItem::Media | BarItem::Visualizer => Family::Player,
        BarItem::Screenshot | BarItem::Record | BarItem::Picker | BarItem::Wallpapers => Family::Capture,
        BarItem::Tray => Family::Tray,
        // what plugins put there are small tools and signs as well
        _ => Family::System,
    }
}

/// The items that only tell the state of the machine. Together they are one button.
fn is_status(item: BarItem) -> bool {
    matches!(item, BarItem::Network | BarItem::Bluetooth | BarItem::Volume | BarItem::Battery)
}

/// Whether two items are one piece when they stand next to each other.
fn are_joined(join: Join, one: BarItem, other: BarItem) -> bool {
    match join {
        Join::All => true,
        Join::Kinds => family(one) == family(other),
        Join::Never => is_status(one) && is_status(other),
    }
}

type Press = Box<dyn Fn(Button)>;

/// One button of a group.
struct Segment {
    id: String,
    /// How long it is along the bar.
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
        // one icon makes a segment a little longer than deep, more than that gets room at both ends
        let width = if upright() { height_of(&content) + sign() * 0.7 } else { width_of(&content) + sign() };
        let width = width.max(size() + if upright() { 2.0 } else { 6.0 }).round();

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
    let bar = Settings::read().config.bar.clone();

    SIZE.set(Measures::of(&bar).size);
    UPRIGHT.set(bar.edge.upright());

    let segments: Vec<Segment> =
        if is_status(item) { status(c, output, &[item]).into_iter().collect() } else { build(c, output, item, &Room::LEAST) };

    let last = segments.len().checked_sub(1)?;

    let row = segments.into_iter().enumerate().map(|(index, segment)| {
        let width = segment.width;

        let end = |here: bool| if here { 1.0 } else { 0.0 };

        Box::new(pill_of(segment, width, (end(index == 0), end(index == last)), 1.0)) as Box<dyn Widget>
    });

    let row = row.collect();

    Some(if upright() { Row::new(vec![Box::new(Column::new(row).gap(JOINT))]) } else { Row::new(row).gap(JOINT).align(Center) })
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
        BarItem::Microphone => t("Microphone", "Микрофон"),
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
        BarItem::Microphone => icons::MIC,
        BarItem::Plugin(name) => return plugins::item_symbol(name),
    };

    String::from(symbol)
}

fn plugin(c: &Scheme, output: &str, name: &'static str) -> Option<Segment> {
    let plugins = Plugins::read();

    let item = plugins.item(name).filter(|item| item.visible)?;

    let ink = plugins::color(c, &item.color, c.on_surface);

    let mut row: Items = plugins::sign(c, item, sign(), ink).into_iter().collect();

    let mut label = item.label.clone();

    if !item.text.is_empty() {
        let words = strong(item.text.as_str(), letters(), ink);

        if !upright() || width_of(&words) <= size() - 4.0 {
            row.push(Box::new(words));
        } else if row.is_empty() {
            row.push(Box::new(on_its_side(words)));
        } else if !label.contains(&item.text) {
            // the sign stands for it, and the label says the rest
            label = if label.is_empty() { item.text.clone() } else { format!("{label}: {}", item.text) };
        }
    }

    if row.is_empty() {
        return None;
    }

    let mut segment = Segment::new(c, format!("{output} plugin {name}"), strung(row, 6.0)).label(label);

    let (has_panel, clicks) = (item.panel.is_some(), item.clicks);

    if has_panel {
        segment = segment.opens(c, output, Panel::Plugin(name));
    }

    // this can be for hours, like a tunnel that is up, so it stays a part of what is around it
    if item.active {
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

/// Words that go up along an upright bar.
fn on_its_side(words: amane::Text) -> Rectangle {
    let (wide, tall) = (width_of(&words).ceil(), height_of(&words));

    // it is turned around its middle
    let lying = Rectangle::new().width(wide).height(tall).child(words).rotate(-90.0).translate((tall - wide) / 2.0, (wide - tall) / 2.0);

    Rectangle::new().width(tall).height(wide).child(Stack::new(children![lying]))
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
    let recording = Recording::read().active() || !Casts::read().list.is_empty();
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
    let join = Settings::read().config.bar.join;

    let groups = items.chunk_by(|one, other| are_joined(join, *one, *other)).map(|group| {
        let mut segments: Vec<Segment> = Vec::new();

        // what tells the state of the machine is one button for as long as nothing stands between
        for run in group.chunk_by(|one, other| is_status(*one) && is_status(*other)) {
            if is_status(run[0]) {
                segments.extend(status(c, output, run));
            } else {
                for item in run {
                    segments.extend(build(c, output, *item, room));
                }
            }
        }

        segments
    });

    groups.filter(|segments| !segments.is_empty()).collect()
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

    let holder = if upright() { Rectangle::new().width(size).height(room) } else { Rectangle::new().width(room).height(size) };

    let holder = holder.align_child(Center, Center).child(Row::new(vec![content]).align(Center));

    let content = if here < 1.0 { holder.opacity(here) } else { holder };

    let (first, last) = (corner(ends.0), corner(ends.1));

    let body = if upright() {
        let body = Rectangle::new().width(size).height(width.max(1.0));

        body.radius_top_left(first).radius_top_right(first).radius_bottom_left(last).radius_bottom_right(last)
    } else {
        let body = Rectangle::new().width(width.max(1.0)).height(size);

        body.radius_top_left(first).radius_bottom_left(first).radius_top_right(last).radius_bottom_right(last)
    };

    let mut body = body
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
        BarItem::Workspaces => one(spaces(c, output)),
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
        // has a volume of its own, so it is no part of the button for the others
        BarItem::Microphone => one(status(c, output, &[item])),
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
    let (here, others): (Vec<_>, Vec<_>) = workspaces::list().into_iter().partition(|workspace| workspace.is_on(output));

    let several = !others.is_empty();

    // niri makes workspaces as they are needed, and with several monitors the numbers are shared
    let last = if compositor() == Compositor::Niri || several { 0 } else { always };

    let mut slots: Vec<Slot> = here
        .iter()
        .map(|workspace| Slot {
            index: workspace.index,
            id: Some(workspace.id),
            label: workspace.name.as_ref().filter(|name| name.parse::<u32>().is_err()).map_or_else(
                || numeral(workspace.index, numerals),
                |name| name.chars().next().map(String::from).unwrap_or_default(),
            ),
            active: workspace.active,
            used: workspace.windows > 0,
            urgent: workspace.urgent,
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

/// The workspaces, as marks in one segment. The one in use is a wide pill, the ones with windows
/// are numbered, and the empty ones are dots.
fn spaces(c: &Scheme, output: &str) -> Option<Segment> {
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

        let (target, index, monitor) = (slot.id, slot.index, String::from(output));

        let (across, down) = if upright() { (cell, width) } else { (width, cell) };

        cells.push(Box::new(tap(
            Rectangle::new()
                .width(across)
                .height(down)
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
            move || workspaces::go(target, index, &monitor),
        )));
    }

    let order: Vec<(Option<i64>, u32)> = slots.iter().map(|slot| (slot.id, slot.index)).collect();

    let monitor = String::from(output);

    let mut segment = Segment::new(c, format!("{output} workspaces"), strung(cells, 0.0)).scroll(move |scroll| {
        let Some(active) = active else {
            return;
        };

        let next = if scroll.y > 0.0 { active + 1 } else { active.wrapping_sub(1) };

        if let Some((id, index)) = order.get(next) {
            workspaces::go(*id, *index, &monitor);
        }
    });

    segment.width = total.round() + 6.0;

    Some(segment)
}

/// The window in use. niri says that there is none while a panel of the shell has the keyboard, and
/// everything on the bar would move each time one opens.
fn front(windows: &Windows) -> Option<&Window> {
    windows.focused().or_else(|| {
        let last = windows.list.first()?;

        let covered = Panels::read().covers() || Overview::read().covers();
        let here = |workspace: &workspaces::Workspace| workspace.focused && workspace.id.to_string() == last.workspace;

        (covered && workspaces::list().iter().any(here)).then_some(last)
    })
}

/// What the window in use is called in the bar, or nothing.
fn focused_name() -> String {
    let windows = Windows::read();

    front(&windows).map(|window| window_name(&held::<amane::Apps>(), &window.app, &window.title)).unwrap_or_default()
}

fn active_window(c: &Scheme, output: &str, room: &Room) -> Option<Segment> {
    let windows = Windows::read();
    let apps = held::<amane::Apps>();

    let window = front(&windows)?;

    let name = window_name(&apps, &window.app, &window.title);

    if name.is_empty() {
        return None;
    }

    let mut row: Items = Vec::new();

    let known = app_icon(&apps, &window.app).is_some() || own_symbol(&window.app).is_some();

    if known || room.window < 1.0 || upright() {
        row.push(Box::new(ui::app_sign(c, &window.app, sign(), c.on_surface)));
    }

    let id = format!("{output} window");

    if room.window >= 1.0 && !upright() {
        row.push(Box::new(line(&id, strong(name.as_str(), letters(), c.on_surface), name.as_str(), room.window)));
    }

    Some(
        Segment::new(c, id, strung(row, 8.0))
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

    let row = strung(
        children![sky(c, now.code, now.day, sign() + 2.0), strong(weather::degrees(now.temperature), letters(), c.on_surface)],
        6.0,
    );

    Some(
        Segment::new(c, format!("{output} weather"), row)
            .label(weather::describe(now.code))
            .opens(c, output, Panel::Weather),
    )
}

fn resources(c: &Scheme, output: &str) -> Segment {
    let stats = Stats::read();

    let around = size() - 6.0;

    let part = |symbol: &str, value: f32| -> Box<dyn Widget> {
        let front = if value > 0.9 { c.error } else { c.primary };

        let ring = Stack::new(children![
            small_ring(motion::level(format!("{output} load {symbol}"), value, 600, around * std::f32::consts::PI), around, 2.5, front, c.surface_container_highest),
            ui::boxed(around, around, icon(symbol, sign() - 6.0, c.on_surface)),
        ])
        .width(around)
        .height(around);

        if upright() {
            return Box::new(ring);
        }

        let number = Rectangle::new().width(30.0).height(sign()).align_child(Align::Start, Center);

        Box::new(
            Row::new(children![ring, number.child(strong(format!("{:.0}%", value * 100.0), SMALL, c.on_surface))])
                .gap(5.0)
                .align(Center),
        )
    };

    let row = strung(vec![part(icons::MEMORY, stats.cpu), part(icons::MEMORY_ALT, stats.memory())], 6.0);

    let mut segment = Segment::new(c, format!("{output} resources"), row)
        .opens(c, output, Panel::Resources);

    segment.width -= 8.0;

    if upright() {
        segment = segment.label(format!("{:.0}%, {:.0}%", stats.cpu * 100.0, stats.memory() * 100.0));
    }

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

    let mut row: Items = vec![Box::new(cover)];

    if !upright() {
        row.push(Box::new(line(&id, strong(media.title(), letters(), c.on_surface), media.title(), room.title)));
    }

    if !media.artist().is_empty() && room.artist >= 1.0 && !upright() {
        let artist = text(media.artist(), letters(), c.on_surface_variant);

        row.push(Box::new(line(&format!("{id} artist"), artist, media.artist(), room.artist)));
    }

    let mut song = Segment::new(c, id, strung(row, 8.0)).opens(c, output, Panel::Media);

    // the cover sits as close to the end as it does to the top
    song.width = if upright() { around + 4.0 } else { song.width - 6.0 };

    if upright() {
        song = song.label(clipped(&[media.title(), media.artist()].iter().filter(|part| !part.is_empty()).map(|part| part.to_string()).collect::<Vec<_>>().join(", "), 60));
    }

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
            let long = 3.0 + level.powf(1.4) * (sign() - 1.0);

            let (width, height) = if upright() { (long, 3.0) } else { (3.0, long) };

            Box::new(Rectangle::new().width(width).height(height).radius(1.5).fill(c.primary)) as Box<dyn Widget>
        })
        .collect();

    Some(Segment::new(c, format!("{output} visualizer"), strung(bars, if upright() { 6.0 } else { 3.0 })))
}

fn record(c: &Scheme, output: &str) -> Segment {
    let recording = Recording::read();

    let id = format!("{output} record");

    let casts = !Casts::read().list.is_empty();

    if !recording.active() && casts {
        let ink = c.on_error_container;

        let mut segment = Segment::new(c, id, icon(icons::SCREEN_SHARE, sign(), ink))
            .label(t("Stop sharing the screen", "Прекратить показ экрана"))
            .colored((c.error_container, ink))
            .press(|_| Casts::stop());

        segment.round = true;

        return segment;
    }

    if !recording.active() {
        return Segment::new(c, id, icon(icons::VIDEOCAM, sign(), c.on_surface))
            .label(t("Record", "Запись экрана"))
            .press(|button| capture::toggle_recording(button == Button::Right));
    }

    let ink = c.on_error_container;

    let mut row: Items = vec![Box::new(icon(icons::STOP, sign(), ink))];

    row.extend(in_lines(&time_text(recording.elapsed())).into_iter().map(|part| Box::new(strong(part, SMALL, ink)) as Box<dyn Widget>));

    let row = strung(row, 5.0);

    let mut segment =
        Segment::new(c, id, row).colored((c.error_container, ink)).press(|_| capture::toggle_recording(false));

    segment.round = true;

    segment
}

fn layout(c: &Scheme, output: &str) -> Option<Segment> {
    let layout = Layout::read();
    let name = layout.name()?;

    let flag = if Settings::read().config.bar.layout == LayoutSign::Flag { ui::flags::of(name) } else { None };

    let content: Box<dyn Widget> = match flag {
        Some(flag) => Box::new(ui::tint::boxed(sign() + 2.0, &flag)),
        None => Box::new(strong(layout::short(name), letters(), c.on_surface)),
    };

    Some(Segment::new(c, format!("{output} layout"), Row::new(vec![content])).label(name).press(|_| Layout::next()))
}

/// A time as it is, or on an upright bar one part of it over the other.
fn in_lines(time: &str) -> Vec<String> {
    if upright() { time.split([':', ' ']).map(String::from).collect() } else { vec![String::from(time)] }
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

        let ink = if item.wants_attention { c.on_tertiary_container } else { c.on_surface };

        let picture: Box<dyn Widget> = match &item.icon {
            Some(path) => Box::new(ui::tint::sign_after(path, item.before.as_deref(), sign(), ink)),
            None => Box::new(icon(icons::APPS_OUTAGE, sign(), ink)),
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
        let turn = spring(format!("{output} tray turn"), if open { 180.0 } else { 0.0 }) + if upright() { 90.0 } else { 0.0 };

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
    let network = Network::now();
    let bluetooth = held::<Bluetooth>();
    let battery = held::<Battery>();

    let mut row: Items = Vec::new();
    let mut says: Vec<String> = Vec::new();

    for item in items {
        match item {
            BarItem::Network => {
                let (symbol, name) = network.looks();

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
            BarItem::Microphone => {
                let (muted, ink) = if audio.microphone_muted() { (true, c.on_surface_variant) } else { (false, c.on_surface) };

                row.push(Box::new(icon(ui::microphone_icon(muted), sign(), ink)));

                says.push(if muted {
                    String::from(t("Microphone off", "Микрофон выключен"))
                } else {
                    format!("{} {}%", t("Microphone", "Микрофон"), audio.microphone_volume())
                });
            }
            BarItem::Battery if battery.present() => {
                let low = battery.percent() <= 15 && !battery.charging();

                let ink = if low { c.error } else { c.on_surface };

                // a hundred and the sign after it are wider than an upright bar
                let share = if upright() { battery.percent().to_string() } else { format!("{}%", battery.percent()) };

                row.push(Box::new(strung(
                    children![icon(ui::battery_icon(battery.percent(), battery.charging()), sign(), ink), strong(share, SMALL, ink)],
                    3.0,
                )));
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
        [BarItem::Volume | BarItem::Microphone] => control::Page::Sound,
        [BarItem::Bluetooth] => control::Page::Bluetooth,
        _ => control::Page::Main,
    };

    let id = format!("{output} status {}", items[0].key());

    let mut segment = Segment::new(c, id.clone(), strung(row, 10.0)).label(clipped(&says.join(", "), 60));

    if !pressed().starts_with(&format!("{output} status")) || pressed() == id {
        segment = segment.opens(c, output, Panel::Control);
    }

    let microphone = items == [BarItem::Microphone];

    let segment = segment.press(move |button| {
        if button != Button::Left {
            return if microphone { Audio::toggle_microphone_mute() } else { Audio::toggle_mute() };
        }

        Panels::toggle(Panel::Control, &target);

        if Panels::read().is_open(Panel::Control) {
            control::go(page);
        }
    });

    Some(if microphone || items.contains(&BarItem::Volume) {
        segment.scroll(move |scroll: Scroll| {
            let step = if scroll.y < 0.0 { 5 } else { -5 };

            let louder = |now: u8| (i32::from(now) + step).clamp(0, 100) as u8;

            let audio = held::<Audio>();

            if microphone {
                Audio::set_microphone_volume(louder(audio.microphone_volume()));
            } else {
                Audio::set_volume(louder(audio.volume()));
            }
        })
    } else {
        segment
    })
}

fn clock(c: &Scheme, output: &str) -> Segment {
    let clock = Clock::read();

    let mut row: Items = in_lines(&clock.time())
        .into_iter()
        .map(|part| Box::new(strong(part, letters() + if upright() { 3.0 } else { 1.0 }, c.on_surface)) as Box<dyn Widget>)
        .collect();

    let dated = Settings::read().config.bar.date;

    if dated && !upright() {
        row.push(Box::new(text(clock.short_date(), letters(), c.on_surface_variant)));
    }

    let segment = Segment::new(c, format!("{output} clock"), strung(row, if upright() { 0.0 } else { 8.0 })).opens(c, output, Panel::Calendar);

    if dated && upright() { segment.label(clock.long_date()) } else { segment }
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

    Segment::new(c, format!("{output} todo"), strung(row, 5.0))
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

    Segment::new(c, format!("{output} notifications"), strung(row, 5.0))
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
