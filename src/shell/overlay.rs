//! The surface panels open on. A click beside the panel, or Escape, closes it.

use std::cell::Cell;
use std::time::Instant;

use amane::{Color, Full, Keyboard, Layer, LayerWindow, Monitor, Parent, Rectangle, Stack, Zone, children, window_size};

use super::{bar, frame};
use crate::config::{Edge, Settings};
use crate::panels::{self, Spot, switcher};
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, Theme};
use crate::ui::shapes::{Side, inner_corner};
use crate::ui::{at, height_of, motion, sized, surface, unsized_again, width_of};

/// Milliseconds.
const OPENS: f32 = 420.0;

/// The same for the merged launcher: it goes a long way, and all of it is seen.
const RISES: f32 = 500.0;

/// A panel on its way in or out.
///
/// The way in is counted by the frames that were drawn, and none counts for more than a slow one
/// takes. The first ones are the slowest, with the window still being made and letters and icons
/// drawn for the first time, and by the clock half of the way would be over before anything is seen.
#[derive(Clone, Copy)]
struct Way {
    panel: Panel,
    open: bool,
    /// How often it has been drawn.
    drawn: u32,
    seen: Instant,
    /// When something of it was first seen.
    began: Instant,
    /// How long it has been coming in.
    gone: f32,
    /// How far it is, evenly from 0 to 1, and how far up as the merged launcher.
    now: (f32, f32),
    /// The same when it turned around the last time.
    turn: (f32, f32),
}

thread_local! {
    static WAY: Cell<Option<Way>> = const { Cell::new(None) };
}

fn way(panels: &Panels) -> (f32, f32) {
    // the most a frame counts for, and the one after the first, which took long for sure
    const SLOW: f32 = 40.0;
    const FIRST: f32 = 16.0;

    let current = panels.current;

    let mut way = WAY.get().filter(|way| way.panel == current).unwrap_or(Way {
        panel: current,
        open: panels.open(),
        drawn: 0,
        seen: Instant::now(),
        began: Instant::now(),
        gone: 0.0,
        now: (0.0, 0.0),
        turn: (0.0, 0.0),
    });

    if way.open != panels.open() {
        way = Way { open: panels.open(), turn: way.now, gone: 0.0, began: Instant::now(), ..way };
    }

    let passed = way.seen.elapsed().as_secs_f32() * 1000.0;

    way.seen = Instant::now();

    let (part, up) = way.turn;

    if way.open {
        // the window is one pixel large until the compositor has heard of it
        let ready = !panels.waiting() && window_size().1 > 1.0;

        if ready {
            way.gone += match way.drawn {
                0 => 0.0,
                1 => passed.min(FIRST),
                _ => passed.min(SLOW),
            };

            if way.drawn < 2 {
                way.began = Instant::now();
            }

            // where every frame is slow it still takes no more than a third longer
            way.gone = way.gone.max(way.began.elapsed().as_secs_f32() * 750.0);

            way.drawn += 1;
        }

        let done = |time: f32| if motion::still() { 1.0 } else { (way.gone / motion::length(time)).min(1.0) };

        way.now = (part + (1.0 - part) * done(OPENS), up + (1.0 - up) * motion::large(done(RISES)));

        if done(RISES) < 1.0 {
            amane::request_frame();
        }
    } else {
        let leaving = panels.leaving();

        // slowly at first and then faster, out of sight
        way.now = (part * (1.0 - leaving), up * (1.0 - leaving * leaving));
    }

    WAY.set((way.open || way.now.0 > 0.0).then_some(way));

    way.now
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let panels = Panels::read();

    let current = panels.current;

    // an unknown output means the compositor does not say, and then every monitor would do
    let here = panels.output.is_empty() || panels.output == monitor.name;

    let (progress, risen) = if here { way(&panels) } else { (0.0, 0.0) };

    let shown = here && (panels.open() || progress > 0.0);

    if !shown {
        if !panels.open() {
            unsized_again();
        }

        return super::away("amend4-panel", Layer::Overlay);
    }

    let window = LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-panel")
        .keyboard(if panels.listens() { Keyboard::Exclusive } else { Keyboard::None })
        .on_key(move |key| panels::key(current, key))
        .on_held(switcher::let_go);

    // on its way out it is not in the way of the pointer any more
    let window = if panels.open() { window } else { window.click_through() };

    if panels.waiting() {
        // the compositor says where the pointer is as soon as this can be reached by it
        let ground = Rectangle::new().width(Parent).height(Parent);

        return window.child(if current.at_pointer() { ground.on_move(|point| Panels::found((point.x, point.y))) } else { ground });
    }

    drop(panels);

    let c = Theme::colors();

    let (panel, spot) = sized(current, || panels::build(&c, monitor, current));

    let panel = if let Spot::Grown(_) = spot { panel } else { fitted(monitor, panel) };

    let (x, y) = panels::place(monitor, &panel, &spot);

    // things in the middle of the screen take all the attention, things under the bar do not
    let veil = match current {
        Panel::Power => 0.55,
        Panel::Windows | Panel::Share => 0.35,
        _ => 0.0,
    };

    let clear = (progress / 0.4).min(1.0);
    let grown = motion::size(progress);

    let (width, height) = (width_of(&panel), height_of(&panel));

    let source = |at: f32, start: f32, length: f32| ((at - start) / length.max(1.0)).clamp(0.0, 1.0);

    let from = match spot {
        Spot::Bar(along) => along,
        Spot::Under(at) if bar::edge().upright() => source(at, y, height),
        Spot::Under(at) | Spot::Above(at) => source(at, x, width),
        _ => 0.5,
    };

    // which point of the panel stays where it is while the rest unfolds from it, from 0 to 1
    let (across, along) = match spot {
        Spot::Above(_) => (from, 1.0),
        Spot::Bar(_) | Spot::Under(_) => match bar::edge() {
            Edge::Top => (from, 0.0),
            Edge::Bottom => (from, 1.0),
            Edge::Left => (0.0, from),
            Edge::Right => (1.0, from),
        },
        Spot::High | Spot::Placed(..) => (0.5, 0.0),
        Spot::Low(_) | Spot::Grown(_) => (0.5, 1.0),
        Spot::Side => (0.0, 0.0),
        Spot::Middle => (0.5, 0.5),
        Spot::Point(from_x, from_y) => (if x + 4.0 >= from_x { 0.0 } else { 1.0 }, if y + 4.0 >= from_y { 0.0 } else { 1.0 }),
    };

    if let Spot::Grown(_) = spot {
        return window.child(Stack::new(children![
            Rectangle::new().width(Parent).height(Parent).on_click(|_| Panels::close()),
            merged(&c, panel, (x, y), risen),
        ]));
    }

    let (narrow, low) = match spot {
        Spot::Middle => (0.8, 0.6),
        Spot::Point(..) => (0.5, 0.12),
        Spot::Side => (0.12, 1.0),
        Spot::Bar(_) | Spot::Under(_) if bar::edge().upright() => (0.12, 0.5),
        Spot::Bar(_) | Spot::Under(_) | Spot::Above(_) => (0.5, 0.12),
        _ => (0.86, 0.2),
    };

    // never scaled: amane keeps a picture of every letter at every size it was drawn in, and runs
    // out of room for them in the middle of an animation
    let part = |least: f32| least + (1.0 - least) * motion::size(progress);

    let size = ((width * part(narrow)).round(), (height * part(low)).round());

    let (left, up) = (((width - size.0) * across).round(), ((height - size.1) * along).round());

    // the same pieces also when all of it is there: amane tells what was pressed by its number, and
    // a click that began before the end of the way would be lost
    let whole = size == (width, height);
    let panel = Rectangle::new().width(size.0).height(size.1).child(at(-left, -up, panel));
    let panel = if whole { panel } else { panel.radius(panels::radius(current)).clip() };

    let lift = |from: f32| (1.0 - grown) * 14.0 * (from * 2.0 - 1.0);

    let (x, y) = ((x + left + lift(across)).round(), (y + up + lift(along)).round());

    let place = surface::Spot { x, y, screen: (monitor.width as f32, monitor.height as f32) };

    let panel = surface::mounted(&c, panel, place, panels::radius(current), true).opacity(clear);

    window.child(Stack::new(children![
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .fill(Color::rgba(0, 0, 0, (255.0 * veil * progress) as u8))
            .on_click(|_| Panels::close()),
        at(x, y, panel),
    ]))
}

/// A panel that is larger than the screen leaves room for is drawn smaller, so all of it is seen.
fn fitted(monitor: &Monitor, panel: Rectangle) -> Rectangle {
    let (around, gap) = (bar::around(), panels::distance() * 2.0);

    let room = (
        monitor.width as f32 - around.left - around.right - gap,
        monitor.height as f32 - around.top - around.bottom - gap,
    );

    let (width, height) = (width_of(&panel), height_of(&panel));

    let part = (room.0 / width).min(room.1 / height);

    if part >= 1.0 {
        return panel;
    }

    // in steps: every letter is kept at every size it was drawn in, and a panel can grow slowly
    let part = ((part * 40.0).floor() / 40.0).max(0.4);

    let small = ((width * part).round(), (height * part).round());

    // it gets smaller around its middle
    let panel = panel.scale(part);

    Rectangle::new().width(small.0).height(small.1).child(at((small.0 - width) / 2.0, (small.1 - height) / 2.0, panel))
}

/// A panel that is one piece with what is at the lower edge: it comes up out of it, and the edge
/// goes up to it in a curve on both sides.
fn merged(c: &Scheme, panel: Rectangle, (x, y): (f32, f32), part: f32) -> Rectangle {
    const TOP: f32 = 28.0;

    let ground = frame::ground(c, &Settings::read().config);

    let (width, height) = (width_of(&panel), height_of(&panel));

    let tall = (height * part).round().max(1.0);
    let bend = frame::radius(&Settings::read().config).clamp(16.0, 28.0).min(tall);

    let round = TOP.min(tall);

    let body = Rectangle::new()
        .width(width)
        .height(tall)
        .radius_top_left(round)
        .radius_top_right(round)
        .fill(ground)
        .clip()
        .child(at(0.0, 0.0, panel));

    let corner = |side| Rectangle::new().width(bend).height(bend).child(inner_corner(bend, side, ground));

    // whole pixels, or a line shows where the pieces meet
    let place = Rectangle::new().width(width + bend * 2.0).height(tall).translate((x - bend).round(), (y + height - tall).round());

    place.child(Stack::new(children![
        at(0.0, tall - bend, corner(Side::BottomRight)),
        at(bend, 0.0, body),
        at(bend + width, tall - bend, corner(Side::BottomLeft)),
    ]))
}
