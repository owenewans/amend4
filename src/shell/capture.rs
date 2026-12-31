//! Choosing something on the frozen screen: an area, a window or a colour, and drawing on it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use amane::{
    Button, Canvas, Cap, Center, Color, Column, Crosshair, Full, Image, Key, Keyboard, Layer, LayerWindow, Monitor,
    Padding, Path, Point, Rectangle, Row, Service, Shadow, Shape, Stack, Widget, Zone, children,
};

use crate::config::Settings;
use crate::i18n::t;
use crate::services::capture::{Act, Capture, FOUND, Shot, Still, finish, shade, take_color};
use crate::services::frames::Area;
use crate::services::held::held;
use crate::services::marks::{Mark, Tool, smooth, tiles};
use crate::services::window_name;
use crate::theme::{Scheme, Theme, alpha};
use crate::ui::grip::{self, Release};
use crate::ui::motion::{self, QUICK, STEADY, glide, glide_from, spring};
use crate::ui::{self, BODY, Items, SMALL, at, icon, icons, joined, lit, strong, tap, width_of};

const NEW: &str = "cut new";
const MOVE: &str = "cut move";
const DRAW: &str = "cut draw";
const HANDLE: &str = "cut handle ";
const OFFER: &str = "cut offer";

/// Areas smaller than this come from a hand that slipped.
const LEAST: f32 = 6.0;

/// The colours to draw with. They have to stand out on anything, so the theme has no say.
const INKS: [&str; 6] = ["#ff4d4d", "#ffc531", "#35c66b", "#3d8bff", "#ffffff", "#101114"];

fn ink(index: usize) -> Color {
    Color::from(INKS[index % INKS.len()])
}

thread_local! {
    /// When the area was last clicked, to know a second click.
    static CLICKED: Cell<Option<Instant>> = const { Cell::new(None) };

    /// The shade of each monitor.
    static COVERS: RefCell<HashMap<String, Cover>> = RefCell::default();

    /// Whether the pointer is on the toolbar, or on the colours above it.
    static ON_TOOLS: Cell<bool> = const { Cell::new(false) };
}

/// Milliseconds for the circle to close.
const CLOSES: u64 = 640;

/// Milliseconds the circle is behind the pointer that it follows.
const BEHIND: f32 = 70.0;

/// The circle the shade comes in around, and goes away around.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Iris {
    middle: Point,
    radius: f32,
}

impl Iris {
    /// Runs after a point, the faster the further away it is.
    fn chase(&mut self, to: Point, passed: Duration) {
        let left = (-passed.as_secs_f32() * 1000.0 / motion::length(BEHIND).max(0.001)).exp();

        self.middle = Point { x: to.x + (self.middle.x - to.x) * left, y: to.y + (self.middle.y - to.y) * left };
    }

    /// How large it has to be to leave the whole screen free.
    fn reach(middle: Point, (width, height): (f32, f32)) -> f32 {
        middle.x.max(width - middle.x).hypot(middle.y.max(height - middle.y))
    }
}

/// An area the shade leaves free.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Hole {
    area: Area,
    radius: f32,
    /// How much of the shade is gone there.
    light: f32,
}

impl Hole {
    fn none() -> Self {
        Self { area: Area::new(0.0, 0.0, 0.0, 0.0), radius: 0.0, light: 0.0 }
    }

    /// Goes to where it is now. It stays there while its light goes out.
    fn follow(&mut self, area: Option<Area>, still: &Still) {
        if let Some(area) = area {
            self.area = area;
            self.radius = still.corners(&area);
        }
    }
}

/// The shade of a monitor.
#[derive(Clone, Copy)]
struct Shade {
    iris: Iris,
    /// The window under the pointer.
    offered: Hole,
    chosen: Hole,
}

/// The shade as it was drawn last.
struct Cover {
    /// The picture it lies on, which is another one every time.
    still: PathBuf,
    shade: Shade,
    since: Instant,
    /// When it was drawn, which is nothing before the first time.
    drawn: Option<Instant>,
}

impl Cover {
    fn new(still: &Still) -> Self {
        let middle = middle(still.size);

        let iris = Iris { middle, radius: Iris::reach(middle, still.size) };

        Self {
            still: still.path.clone(),
            shade: Shade { iris, offered: Hole::none(), chosen: Hole::none() },
            since: Instant::now(),
            drawn: None,
        }
    }
}

/// Has the shade close in on the pointer wherever that goes, and leave free what is offered and what is chosen.
fn cover(output: &str, still: &Still, pointer: Option<Point>, offered: Option<Area>, chosen: Option<Area>) -> Shade {
    /// How far the circle has closed when the window under the pointer begins to light up.
    const LIGHTS: f32 = 0.6;

    /// How long it stays open for the compositor to tell where the pointer is. A touch screen has none.
    const WAITS: Duration = Duration::from_millis(200);

    COVERS.with_borrow_mut(|covers| {
        if covers.get(output).is_none_or(|cover| cover.still != still.path) {
            motion::forget_all(&format!("cut cover {output} "));

            covers.insert(String::from(output), Cover::new(still));
        }

        let Cover { shade, since, drawn, .. } = covers.get_mut(output).expect("it was just put there");

        if drawn.is_none() && pointer.is_none() && since.elapsed() < WAITS {
            amane::request_frame();

            return *shade;
        }

        let closed = if let Some(before) = drawn {
            if let Some(to) = pointer {
                shade.iris.chase(to, before.elapsed());
            }

            glide_from(format!("cut cover {output} iris"), 0.0, 1.0, CLOSES)
        } else {
            // the first frame takes long, with a picture as large as the screen to hand over
            shade.iris.middle = pointer.unwrap_or(shade.iris.middle);

            amane::request_frame();

            0.0
        };

        *drawn = Some(Instant::now());

        shade.iris.radius = Iris::reach(shade.iris.middle, still.size) * (1.0 - closed);

        let light = |name: &str, lit: bool, milliseconds: u64| {
            glide_from(format!("cut cover {output} {name}"), 0.0, f32::from(u8::from(lit)), milliseconds)
        };

        shade.offered.follow(offered, still);
        shade.offered.light = light("offered", offered.is_some() && closed > LIGHTS, STEADY);

        // what is pulled up is there at once
        let left = light("chosen", chosen.is_some(), QUICK);

        shade.chosen.follow(chosen, still);
        shade.chosen.light = if chosen.is_some() { 1.0 } else { left };

        *shade
    })
}

fn middle((width, height): (f32, f32)) -> Point {
    Point { x: width / 2.0, y: height / 2.0 }
}

/// The shade opening again, after the screen was let go of.
fn uncover(monitor: &Monitor, part: Option<f32>) -> LayerWindow {
    let Some(part) = part else {
        COVERS.with_borrow_mut(|covers| covers.remove(&monitor.name));

        return super::away("amend4-capture", Layer::Overlay);
    };

    let size = (monitor.width as f32, monitor.height as f32);

    let Some(mut shade) = COVERS.with_borrow(|covers| covers.get(&monitor.name).map(|cover| cover.shade)) else {
        return super::away("amend4-capture", Layer::Overlay);
    };

    // out of the middle of what was free, unless the circle has not closed yet
    if shade.iris.radius <= 0.0
        && let Some(Hole { area, .. }) = [shade.chosen, shade.offered].into_iter().find(|hole| hole.light > 0.0)
    {
        let middle = Point { x: area.x + area.width / 2.0, y: area.y + area.height / 2.0 };

        shade.iris = Iris { middle, radius: area.width.min(area.height) / 2.0 };
    }

    let Iris { middle, radius } = shade.iris;

    shade.iris.radius = radius + (Iris::reach(middle, size) - radius) * motion::effects(part);

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-capture")
        .keyboard(Keyboard::None)
        .click_through()
        .child(shaded(shade, size))
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let capture = Capture::read();

    let Some(still) = capture.stills.get(&monitor.name) else {
        return uncover(monitor, capture.leaving(&monitor.name));
    };

    let chosen_here = capture.output == monitor.name;

    let window = LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-capture")
        .keyboard(if chosen_here || capture.output.is_empty() { Keyboard::Exclusive } else { Keyboard::None })
        .on_key(key)
        .on_shortcut(shortcut);

    let (width, height) = still.size;

    let ground = format!("cut ground {}", monitor.name);

    let pointer = grip::pointer(&ground);

    if pointer.is_some() {
        FOUND.store(true, Ordering::Relaxed);
    }

    // nothing may change on the screen before the picture of it is there to cover it
    if !Image::loaded(&still.path) {
        // but the pointer is told of already, for the shade to know where to go
        return window.child(grip::ground(&ground, Rectangle::new().width(width).height(height), |_| {}));
    }

    let c = Theme::colors();

    // from when it can be seen: the picture takes a while to be there
    let coming = || glide_from(format!("cut come {}", still.path.display()), 0.0, 1.0, STEADY);

    let mut layers: Items = Vec::new();

    let picture = Rectangle::new().width(width).height(height).fill(Image::stretch(&still.path)).cursor(Crosshair);

    let output = monitor.name.clone();

    if capture.shot == Shot::Color {
        layers.push(Box::new(picture));

        if let Some(point) = pointer {
            layers.push(Box::new(loupe(&c, still, point).opacity(coming())));
        }

        return window.child(
            grip::ground(&ground, Rectangle::new().width(width).height(height), move |release| {
                let (Release::Click { at, .. } | Release::Drop { at, .. }) = release;

                let button = if let Release::Click { button, .. } = release { button } else { Button::Left };

                if button != Button::Left {
                    Capture::cancel();

                    return;
                }

                let color = Capture::read().stills.get(&output).map(|still| still.color_at(at.x, at.y));

                if let Some(color) = color {
                    take_color(color);
                }
            })
            .child(Stack::new(layers)),
        );
    }

    let drawing = capture.tool.is_some();

    layers.push(Box::new(grip::piece(picture, if drawing { DRAW } else { NEW })));

    let area = if chosen_here { current(capture.area, still) } else { pointer.and_then(|_| fresh(still)) };
    let held = grip::held().map(|(id, ..)| id);

    // the buttons take the whole screen, so on them it points at nothing below
    let aim = pointer.filter(|_| !ON_TOOLS.get());

    // the window that a click would take
    let offered = if area.is_none() && held.is_none() && !drawing && !matches!(capture.shot, Shot::Edit) {
        aim.and_then(|point| still.window_at(point.x, point.y))
    } else {
        None
    };

    // what is drawn is under the shade, since only the chosen part of it stays
    if chosen_here {
        for mark in capture.marks.iter().chain(under_way(&capture).as_ref()) {
            layers.push(marked(mark, still));
        }
    }

    // from one window to the next it glides over
    let shown = match offered {
        Some(place) => {
            let part = |name: &str, value: f32| glide(format!("{OFFER} {name}"), value, QUICK);

            let Area { x, y, width, height } = place.area;

            Some(Area { x: part("x", x), y: part("y", y), width: part("width", width), height: part("height", height) })
        }
        None => {
            motion::forget_all(OFFER);

            None
        }
    };

    let shade = cover(&monitor.name, still, pointer, shown, area);

    layers.push(Box::new(shaded(shade, still.size)));

    let Shade { iris, offered: Hole { light, .. }, .. } = shade;

    let come = if iris.radius >= Iris::reach(iris.middle, still.size) { 0.0 } else { coming() };

    match (area, offered.zip(shown)) {
        (Some(area), _) => frame(&mut layers, &c, area, still, !drawing),
        (None, Some((place, area))) => {
            let Area { x, y, width, height } = area;

            layers.push(Box::new(
                Rectangle::new()
                    .width(width)
                    .height(height)
                    .radius(still.corners(&area))
                    .fill(alpha(bright(&c).0, 0.12))
                    .border(3.0, bright(&c).0)
                    .translate(x, y)
                    .opacity(light),
            ));

            layers.push(Box::new(named(&c, place).opacity(light)));
        }
        (None, None) if !drawing => {
            if let Some(point) = aim {
                cross(&mut layers, &c, still, point);
            }
        }
        _ => {}
    }

    // in a stack of its own: amane tells a button that the pointer left by its place among the
    // others, and how many of those there are below changes all the time
    let mut tools: Items = Vec::new();

    // one bar is enough once it is clear which monitor this is about
    if chosen_here || capture.area.is_none() {
        toolbar(&mut tools, &c, &capture, still, pointer, held.is_some(), come);
    }

    let layers = children![Stack::new(layers).width(width).height(height), Stack::new(tools).width(width).height(height)];

    let field = Rectangle::new().width(width).height(height);

    window.child(grip::ground(&ground, field, move |release| let_go(&output, release)).child(Stack::new(layers)))
}

/// The area while it is being pulled up, moved or resized.
fn current(area: Option<Area>, still: &Still) -> Option<Area> {
    let Some((id, from, to)) = grip::held() else {
        return area;
    };

    changed(area, &id, from, to, still)
}

/// The same on a monitor that has nothing chosen yet, while the pointer is there.
fn fresh(still: &Still) -> Option<Area> {
    let (id, from, to) = grip::held()?;

    if id == NEW { changed(None, &id, from, to, still) } else { None }
}

fn changed(area: Option<Area>, id: &str, from: Point, to: Point, still: &Still) -> Option<Area> {
    let (width, height) = still.size;

    if id == NEW {
        let (left, top) = (from.x.min(to.x), from.y.min(to.y));

        return Some(Area::new(left, top, (from.x - to.x).abs(), (from.y - to.y).abs()).within(width, height));
    }

    let area = area?;
    let (by_x, by_y) = (to.x - from.x, to.y - from.y);

    if id == MOVE {
        let x = (area.x + by_x).clamp(0.0, (width - area.width).max(0.0));
        let y = (area.y + by_y).clamp(0.0, (height - area.height).max(0.0));

        return Some(Area { x, y, ..area });
    }

    let Some((across, down)) = id.strip_prefix(HANDLE).and_then(|index| HANDLES.get(index.parse::<usize>().ok()?)) else {
        return Some(area);
    };

    // a side that is pulled past the other one takes its place
    let side = |start: f32, size: f32, part: f32, by: f32| {
        let (mut from, mut to) = (start, start + size);

        if part == 0.0 {
            from += by;
        } else if part == 1.0 {
            to += by;
        }

        (from.min(to), from.max(to))
    };

    let (left, right) = side(area.x, area.width, *across, by_x);
    let (top, bottom) = side(area.y, area.height, *down, by_y);

    Some(Area::new(left, top, right - left, bottom - top).within(width, height))
}

/// Where the handles sit on the area, as parts of its width and height.
const HANDLES: [(f32, f32); 8] =
    [(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (1.0, 0.5), (1.0, 1.0), (0.5, 1.0), (0.0, 1.0), (0.0, 0.5)];

fn let_go(output: &str, release: Release) {
    let capture = Capture::read();

    let Some(still) = capture.stills.get(output).cloned() else {
        return;
    };

    let (shot, tool, ink_index, before) = (capture.shot, capture.tool, capture.ink, capture.area);

    drop(capture);

    match release {
        Release::Click { button: Button::Right, .. } => back(),
        Release::Click { button: Button::Left, id, at } if id == NEW => {
            // a click takes the window under it, and beside the windows everything
            let area = still.window_at(at.x, at.y).map_or(still.whole(), |place| place.area);

            choose(output, area, shot);
        }
        Release::Click { button: Button::Left, id, .. } if id == MOVE => {
            let again = CLICKED.replace(Some(Instant::now())).is_some_and(|last| last.elapsed().as_millis() < 400);

            if again {
                finish(usual(shot));
            }
        }
        Release::Drop { id, from, at, trail, .. } => {
            if id == DRAW {
                if let Some(tool) = tool {
                    let points = if matches!(tool, Tool::Pen | Tool::Marker) { trail } else { vec![from, at] };

                    let mut capture = Capture::write();

                    capture.output = String::from(output);
                    capture.marks.push(Mark { tool, color: ink(ink_index), points });
                }

                return;
            }

            let Some(area) = changed(before, &id, from, at, &still).filter(|area| area.width >= LEAST && area.height >= LEAST) else {
                return;
            };

            if id == NEW {
                choose(output, area, shot);
            } else {
                Capture::write().area = Some(area);
            }
        }
        Release::Click { .. } => {}
    }
}

fn choose(output: &str, area: Area, shot: Shot) {
    let instant = Settings::read().config.capture.instant;

    let mut capture = Capture::write();

    if capture.output != output {
        capture.marks.clear();
    }

    capture.output = String::from(output);
    capture.area = Some(area);

    drop(capture);

    // reading and recording need nothing but the area
    if shot == Shot::Code || (instant && shot == Shot::Region) {
        finish(usual(shot));
    }
}

/// What Enter does.
fn usual(shot: Shot) -> Act {
    match shot {
        Shot::Code => Act::Code,
        Shot::Record => Act::Record,
        _ => Act::Copy,
    }
}

/// Takes back the last step: the tool, then the area, then the whole thing.
fn back() {
    let mut capture = Capture::write();

    if capture.tool.is_some() && capture.shot != Shot::Edit {
        capture.tool = None;
    } else if capture.area.is_some() {
        capture.area = None;
    } else {
        drop(capture);

        Capture::cancel();
    }
}

fn key(key: Key) {
    let shot = Capture::read().shot;

    let nudge = |x: f32, y: f32| {
        let mut capture = Capture::write();

        let size = capture.stills.get(&capture.output).map(|still| still.size);

        if let (Some(area), Some((width, height))) = (&mut capture.area, size) {
            area.x = (area.x + x).clamp(0.0, (width - area.width).max(0.0));
            area.y = (area.y + y).clamp(0.0, (height - area.height).max(0.0));
        }
    };

    match key {
        Key::Escape => back(),
        _ if shot == Shot::Color => {}
        Key::Enter | Key::Space => finish(usual(shot)),
        Key::Left => nudge(-1.0, 0.0),
        Key::Right => nudge(1.0, 0.0),
        Key::Up => nudge(0.0, -1.0),
        Key::Down => nudge(0.0, 1.0),
        Key::Backspace => {
            Capture::write().marks.pop();
        }
        _ => {}
    }
}

fn shortcut(letter: char) {
    let shot = Capture::read().shot;

    if letter == 'c' && !matches!(shot, Shot::Color | Shot::Record) {
        finish(usual(shot));
    }
}

/// Darkens everything but what is free.
fn shaded(Shade { iris, offered, chosen }: Shade, (width, height): (f32, f32)) -> Rectangle {
    const DARK: f32 = 0.5;

    let place = |hole: Hole| [hole.area.x, hole.area.y, hole.area.width, hole.area.height];
    let look = |hole: Hole| [hole.radius, hole.light, 0.0, 0.0];

    Rectangle::new().width(width).height(height).shader(shade()).shader_values(vec![
        [iris.middle.x, iris.middle.y, iris.radius, DARK],
        place(offered),
        look(offered),
        place(chosen),
        look(chosen),
    ])
}

/// The accent where it lies on the darkened screen, which is dark in the light theme as well.
fn bright(c: &Scheme) -> (Color, Color) {
    if crate::theme::luminance(c.primary) > 0.3 { (c.primary, c.on_primary) } else { (c.primary_container, c.on_primary_container) }
}

/// The outline of the chosen area, its size, and what it can be pulled by.
fn frame(layers: &mut Items, c: &Scheme, area: Area, still: &Still, movable: bool) {
    let Area { x, y, width, height } = area;

    let (line, inside) = bright(c);

    let radius = still.corners(&area);

    let outline = Rectangle::new().width(width).height(height).radius(radius).border(2.0, line);

    layers.push(Box::new(if movable {
        grip::piece(outline, MOVE).cursor(amane::Move).translate(x, y)
    } else {
        outline.translate(x, y)
    }));

    let (_, _, across, down) = area.times(still.scale());

    let size = strong(format!("{across} × {down}"), SMALL, inside);

    let chip = Rectangle::new()
        .width(width_of(&size) + 20.0)
        .height(28.0)
        .radius(10.0)
        .fill(line)
        .align_child(Center, Center)
        .child(size);

    // above the area, or inside when it begins at the top
    let above = if y >= 44.0 { y - 38.0 } else { y + 12.0 };
    let beside = if y >= 44.0 { x } else { x + 12.0 };

    layers.push(Box::new(at(beside.min(still.size.0 - width_of(&chip) - 4.0), above, chip)));

    if !movable {
        return;
    }

    for (index, (part_x, part_y)) in HANDLES.into_iter().enumerate() {
        let corner = part_x != 0.5 && part_y != 0.5;

        // the ones on the sides need room between the corners
        if !corner && (if part_x == 0.5 { width } else { height }) < 90.0 {
            continue;
        }

        const HOLD: f32 = 30.0;

        let id = format!("{HANDLE}{index}");

        let taken = grip::held().is_some_and(|(held, ..)| held == id);
        let grow = spring(format!("size {id}"), if taken || motion::is_hovered(&id) { 1.0 } else { 0.0 });

        let long = 32.0 + 10.0 * grow;

        // a bar on a side, and on a corner a line that follows it
        let knob = match (corner, part_x == 0.5) {
            (true, _) => ui::space(1.0, 1.0),
            (false, across) => {
                let (wide, tall) = if across { (long, GRIP) } else { (GRIP, long) };

                Rectangle::new().width(wide).height(tall).radius(Full).fill(line)
            }
        };

        if corner {
            let reach = (radius + 10.0 + 6.0 * grow).min(width.min(height) / 2.0);

            layers.push(Box::new(bend(area, (part_x, part_y), radius, reach, line)));
        }

        let cursor = match (part_x, part_y) {
            (0.0, 0.0) => amane::ResizeTopLeft,
            (1.0, 1.0) => amane::ResizeBottomRight,
            (1.0, 0.0) => amane::ResizeTopRight,
            (0.0, 1.0) => amane::ResizeBottomLeft,
            (_, 0.5) => amane::ResizeHorizontal,
            _ => amane::ResizeVertical,
        };

        let name = id.clone();

        let hold = Rectangle::new()
            .width(HOLD)
            .height(HOLD)
            .align_child(Center, Center)
            .cursor(cursor)
            .on_hover(move |inside| motion::set_hovered(&name, inside))
            .child(knob);

        // on the curve, not where the corner would be
        let inward = if corner { radius * (1.0 - std::f32::consts::FRAC_1_SQRT_2) } else { 0.0 };

        let place = |start: f32, size: f32, part: f32| start + size * part + inward * (1.0 - 2.0 * part) - HOLD / 2.0;

        layers.push(Box::new(at(place(x, width, part_x), place(y, height, part_y), grip::piece(hold, &id))));
    }
}

/// How thick the parts are that an area is pulled by.
const GRIP: f32 = 6.0;

/// A thick line along a round corner of an area, going on for a bit on both sides.
fn bend(area: Area, (right, down): (f32, f32), radius: f32, reach: f32, color: Color) -> Rectangle {
    let size = reach + GRIP;

    // drawn for the top left, then mirrored
    let point = |x: f32, y: f32| {
        let turned = |along: f32, part: f32| if part == 0.0 { GRIP + along } else { size - GRIP - along };

        (turned(x, right), turned(y, down))
    };

    // how far a cubic's handles reach to follow a quarter circle
    let near = radius * (1.0 - 0.552_284_8);

    let (start, before, first, second, after, end) =
        (point(0.0, reach), point(0.0, radius), point(0.0, near), point(near, 0.0), point(radius, 0.0), point(reach, 0.0));

    let path = Path::new()
        .move_to(start.0, start.1)
        .line_to(before.0, before.1)
        .cubic_to(first.0, first.1, second.0, second.1, after.0, after.1)
        .line_to(end.0, end.1);

    let x = area.x + area.width * right + if right == 0.0 { -GRIP } else { GRIP - size };
    let y = area.y + area.height * down + if down == 0.0 { -GRIP } else { GRIP - size };

    let line = Canvas::new().width(size).height(size).shapes(vec![Box::new(path.cap(Cap::Round).stroke(GRIP, color)) as Box<dyn Shape>]);

    at(x, y, Rectangle::new().width(size).height(size).child(line))
}

/// Which window a click would take.
fn named(c: &Scheme, place: &crate::services::places::Place) -> Rectangle {
    let apps = held::<amane::Apps>();

    let name = window_name(&apps, &place.app, &place.title);

    let label = strong(name, BODY, c.on_surface);

    let picture = ui::app(c, &place.app, 22.0);

    let width = width_of(&label) + 22.0 + 8.0 + 26.0;

    let chip = Rectangle::new()
        .width(width)
        .height(40.0)
        .radius(14.0)
        .fill(c.surface_container)
        .align_child(Center, Center)
        .child(Row::new(children![picture, label]).gap(8.0).align(Center));

    let area = place.area;

    at(area.x + (area.width - width) / 2.0, area.y + (area.height - 40.0) / 2.0, chip)
}

/// Lines through the pointer, to line the first corner up with something.
fn cross(layers: &mut Items, c: &Scheme, still: &Still, point: Point) {
    let (width, height) = still.size;
    let color = alpha(bright(c).0, 0.5);

    layers.push(Box::new(Rectangle::new().width(width).height(1.0).fill(color).translate(0.0, point.y.round())));
    layers.push(Box::new(Rectangle::new().width(1.0).height(height).fill(color).translate(point.x.round(), 0.0)));
}

fn under_way(capture: &Capture) -> Option<Mark> {
    let (id, from, to) = grip::held()?;

    let tool = capture.tool.filter(|_| id == DRAW)?;

    let points = if matches!(tool, Tool::Pen | Tool::Marker) { grip::trail() } else { vec![from, to] };

    Some(Mark { tool, color: ink(capture.ink), points })
}

fn marked(mark: &Mark, still: &Still) -> Box<dyn Widget> {
    let (width, height) = still.size;

    let (from, to) = mark.ends();

    let line = |points: &[(f32, f32)]| {
        points.iter().enumerate().fold(Path::new(), |path, (index, (x, y))| if index == 0 { path.move_to(*x, *y) } else { path.line_to(*x, *y) })
    };

    let ink = mark.ink();

    let paths: Vec<Path> = match mark.tool {
        Tool::Pen | Tool::Marker => vec![line(&smooth(&mark.points))],
        Tool::Arrow => {
            let [left, right] = mark.tip();

            vec![line(&[(from.x, from.y), (to.x, to.y)]), line(&[(left.x, left.y), (to.x, to.y), (right.x, right.y)])]
        }
        Tool::Box => {
            let area = mark.area();

            let (right, bottom) = (area.x + area.width, area.y + area.height);

            vec![line(&[(area.x, area.y), (right, area.y), (right, bottom), (area.x, bottom)]).close()]
        }
        Tool::Blur => {
            let scale = still.scale();

            let squares = tiles(&still.frame, mark.area().times(scale), scale).into_iter().map(|((x, y, width, height), [red, green, blue])| {
                Box::new(
                    Rectangle::new()
                        .width(width as f32 / scale)
                        .height(height as f32 / scale)
                        .fill(Color::rgb(red, green, blue))
                        .translate(x as f32 / scale, y as f32 / scale),
                ) as Box<dyn Widget>
            });

            return Box::new(Stack::new(squares.collect()));
        }
    };

    let shapes = paths.into_iter().map(|path| Box::new(path.cap(Cap::Round).stroke(mark.width(), ink)) as Box<dyn Shape>);

    Box::new(Canvas::new().width(width).height(height).shapes(shapes.collect()))
}

const BAR: f32 = 64.0;

/// Between the buttons and the edge, the same on every side.
const AROUND: f32 = (BAR - CELL) / 2.0;

/// The height of the row of colours.
const PALETTE: f32 = 48.0;

const CELL: f32 = 48.0;

/// The floating toolbar.
fn toolbar(layers: &mut Items, c: &Scheme, capture: &Capture, still: &Still, pointer: Option<Point>, busy: bool, come: f32) {
    let tools = [
        (Tool::Pen, icons::DRAW, t("Pen", "Карандаш")),
        (Tool::Arrow, icons::ARROW_OUTWARD, t("Arrow", "Стрелка")),
        (Tool::Box, icons::CROP_SQUARE, t("Box", "Рамка")),
        (Tool::Marker, icons::INK_HIGHLIGHTER, t("Marker", "Маркер")),
        (Tool::Blur, icons::BLUR_ON, t("Hide", "Скрыть")),
    ];

    let mut row: Items = Vec::new();
    let mut width = AROUND * 2.0;

    let mut group = |cells: Vec<Rectangle>| {
        if !row.is_empty() {
            row.push(Box::new(ui::space(ui::APART, 1.0)));

            width += ui::APART;
        }

        width += cells.iter().map(|cell| width_of(cell)).sum::<f32>() + ui::ROW_GAP * (cells.len() - 1) as f32;

        let count = cells.len();

        let cells = cells.into_iter().enumerate().map(|(index, cell)| {
            Box::new(joined(cell, (index == 0, index + 1 == count), CELL / 2.0, ui::INNER)) as Box<dyn Widget>
        });

        row.push(Box::new(Row::new(cells.collect()).gap(ui::ROW_GAP)));
    };

    // only one name is up at a time
    let mut label = None;

    let mut cell = |id: &str, symbol: &str, name: &'static str, on: bool, act: Box<dyn Fn()>| {
        let id = format!("cut {id}");

        let amount = glide(format!("on {id}"), if on { 1.0 } else { 0.0 }, QUICK);

        let fill = crate::theme::mix(c.surface_container_highest, c.primary, amount);
        let ink = crate::theme::mix(c.on_surface_variant, c.on_primary, amount);

        let shown = motion::lingers(&id);

        if shown > 0.0 {
            label = Some((name, shown));
        }

        let cell = Rectangle::new()
            .width(CELL)
            .height(CELL)
            .fill(lit(&id, fill, ink))
            .align_child(Center, Center)
            .child(if symbol == icons::CROP_SQUARE { ui::line_icon(symbol, 22.0, ink) } else { icon(symbol, 22.0, ink) });

        tap(cell, &id, act)
    };

    let mut draw: Vec<Rectangle> = tools
        .into_iter()
        .map(|(tool, symbol, name)| {
            let on = capture.tool == Some(tool);

            cell(symbol, symbol, name, on, Box::new(move || Capture::write().tool = if on { None } else { Some(tool) }))
        })
        .collect();

    // always there, so that nothing moves away under the pointer
    let undo = cell("undo", icons::UNDO, t("Undo", "Отменить"), false, Box::new(|| {
        if !Capture::read().marks.is_empty() {
            Capture::write().marks.pop();
        }
    }));

    draw.push(undo.opacity(if capture.marks.is_empty() { 0.38 } else { 1.0 }));

    let read = vec![
        cell("code", icons::QR_CODE_SCANNER, t("Read code", "Прочитать код"), capture.shot == Shot::Code, Box::new(|| finish(Act::Code))),
        cell("record", icons::VIDEOCAM, t("Record", "Записать"), capture.shot == Shot::Record, Box::new(|| finish(Act::Record))),
    ];

    let save = cell("save", icons::SAVE, t("Save", "Сохранить"), false, Box::new(|| finish(Act::Save)));

    let close = cell("close", icons::CLOSE, t("Close", "Закрыть"), false, Box::new(Capture::cancel));

    let (fill, ink_color) = (c.primary, c.on_primary);

    let words = strong(t("Copy", "Копировать"), BODY, ink_color);

    let copy = Rectangle::new()
        .width(width_of(&words) + 22.0 + 8.0 + 44.0)
        .height(CELL)
        .fill(lit("cut copy", fill, ink_color))
        .align_child(Center, Center)
        .child(Row::new(children![icon(icons::CONTENT_COPY, 22.0, ink_color), words]).gap(8.0).align(Center));

    let copy = tap(copy, "cut copy", || finish(Act::Copy));

    group(draw);
    group(read);
    group(vec![save, copy]);
    group(vec![close]);

    // out of the way while something is being pulled
    let away = glide("cut away", if busy { 1.0 } else { 0.0 }, STEADY);

    let left = (still.size.0 - width) / 2.0;
    let top = still.size.1 - BAR - 28.0 + (BAR + 60.0) * (1.0 - come).max(away);

    let shadow = || Shadow::drop(Color::BLACK).opacity(0.4).blur(20.0).offset(0.0, 4.0);

    let bar = Rectangle::new()
        .width(width)
        .height(BAR)
        .radius(Full)
        .fill(c.surface_container)
        .shadow(shadow())
        .padding(Padding { left: AROUND, right: AROUND, ..Default::default() })
        .align_child(amane::Start, Center)
        .name("cut bar")
        .on_click(|_| {})
        .on_drag(|_| {})
        .on_hover(on_tools)
        .cursor(amane::Default)
        .child(Row::new(row).align(Center));

    // the colours only matter while something is drawn with them
    let colored = glide("cut inks", if capture.tool.is_some_and(|tool| tool != Tool::Blur) { 1.0 } else { 0.0 }, STEADY);

    if colored > 0.0 {
        let inks = inks(c, capture.ink);
        let wide = width_of(&inks) + 16.0;

        let palette = Rectangle::new()
            .width(wide)
            .height(PALETTE)
            .radius(Full)
            .fill(c.surface_container)
            .shadow(shadow())
            .align_child(Center, Center)
            .opacity(colored)
            .name("cut palette")
            .on_click(|_| {})
            .on_drag(|_| {})
            .on_hover(on_tools)
            .cursor(amane::Default)
            .child(inks);

        layers.push(Box::new(at(left, top - (PALETTE + 8.0) * colored, palette)));
    } else {
        layers.push(Box::new(ui::space(0.0, 0.0)));
    }

    layers.push(Box::new(at(left, top, bar)));

    if let Some((name, shown)) = label {
        let label = ui::label(c, name);

        // in the middle above the pointer, which is on the button it names
        if let Some(point) = pointer {
            let x = (point.x - width_of(&label) / 2.0).clamp(8.0, still.size.0 - width_of(&label) - 8.0);

            layers.push(Box::new(at(x, top - 40.0 - (PALETTE + 8.0) * colored, label.opacity(shown))));
        }
    }
}

fn on_tools(inside: bool) {
    ON_TOOLS.set(inside);

    motion::set_hovered("", true);
}

fn inks(c: &Scheme, chosen: usize) -> Rectangle {
    const DOT: f32 = 32.0;

    let dots = (0..INKS.len()).map(|index| {
        let id = format!("cut ink {index}");

        let on = spring(format!("on {id}"), if index == chosen { 1.0 } else { 0.0 }).max(0.0);

        let size = 22.0 + 4.0 * motion::hover(&id) - 6.0 * on;

        let dot = Rectangle::new().width(size).height(size).radius(Full).fill(ink(index)).border(1.0, alpha(c.outline, 0.6));

        let ring = Rectangle::new()
            .width(DOT)
            .height(CELL)
            .align_child(Center, Center)
            .child(ui::boxed(28.0, 28.0, dot).radius(Full).border(2.0, alpha(c.primary, on.min(1.0))));

        Box::new(tap(ring, &id, move || Capture::write().ink = index)) as Box<dyn Widget>
    });

    Rectangle::new().width(DOT * INKS.len() as f32).height(CELL).child(Row::new(dots.collect()))
}

/// The pixels around the pointer, large enough to tell them apart, and the colour of the middle one.
fn loupe(c: &Scheme, still: &Still, point: Point) -> Rectangle {
    const CELLS: i32 = 11;
    const SIZE: f32 = 13.0;

    const WHOLE: f32 = CELLS as f32 * SIZE;
    const RIM: f32 = 6.0;

    let scale = still.scale();

    let color = still.color_at(point.x, point.y);

    let mut squares: Items = Vec::new();

    for row in 0..CELLS {
        for column in 0..CELLS {
            let near = |at: f32, step: i32| at + (step - CELLS / 2) as f32 / scale;

            let (x, y) = (near(point.x, column), near(point.y, row));

            let inside = x >= 0.0 && y >= 0.0 && x < still.size.0 && y < still.size.1;

            let fill = if inside { still.color_at(x, y) } else { c.surface };

            // a hair larger, so no gaps show between them
            squares.push(Box::new(
                Rectangle::new().width(SIZE + 0.5).height(SIZE + 0.5).fill(fill).translate(column as f32 * SIZE, row as f32 * SIZE),
            ));
        }
    }

    let middle = (CELLS / 2) as f32 * SIZE;

    let contrast = if crate::theme::luminance(color) > 0.35 { Color::BLACK } else { Color::WHITE };

    squares.push(Box::new(
        Rectangle::new().width(SIZE).height(SIZE).radius(3.0).border(2.0, contrast).translate(middle, middle),
    ));

    let glass = Rectangle::new().width(WHOLE).height(WHOLE).radius(Full).clip().child(Stack::new(squares));

    let lens = Rectangle::new()
        .width(WHOLE + RIM * 2.0)
        .height(WHOLE + RIM * 2.0)
        .radius(Full)
        .fill(color)
        .border(2.0, c.surface_container_highest)
        .shadow(Shadow::drop(Color::BLACK).opacity(0.45).blur(18.0).offset(0.0, 4.0))
        .align_child(Center, Center)
        .child(glass);

    let name = strong(color.hex(), BODY, c.on_surface);

    let chip = Rectangle::new()
        .width(width_of(&name) + 28.0)
        .height(36.0)
        .radius(12.0)
        .fill(c.surface_container)
        .align_child(Center, Center)
        .child(name);

    let (width, height) = (WHOLE + RIM * 2.0, WHOLE + RIM * 2.0 + 44.0);

    // on the other side of the pointer where there is no room
    let x = if point.x + 28.0 + width > still.size.0 { point.x - 28.0 - width } else { point.x + 28.0 };
    let y = if point.y + 28.0 + height > still.size.1 { point.y - 28.0 - height } else { point.y + 28.0 };

    at(x, y, Rectangle::new().width(width).height(height).child(Column::new(children![lens, chip]).gap(8.0).align(Center).width(width)))
}
