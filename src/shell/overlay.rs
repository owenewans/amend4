//! The surface panels open on. A click beside the panel, or Escape, closes it.

use amane::{Color, Full, Keyboard, Layer, LayerWindow, Monitor, Parent, Rectangle, Stack, Zone, children};

use super::{bar, frame};
use crate::config::{Edge, Settings};
use crate::panels::{self, Spot};
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, Theme};
use crate::ui::shapes::{Side, inner_corner};
use crate::ui::{at, height_of, motion, sized, surface, unsized_again, width_of};

pub fn view(monitor: &Monitor) -> LayerWindow {
    let panels = Panels::read();

    let progress = panels.progress();
    let current = panels.current;

    // an unknown output means the compositor does not say, and then every monitor would do
    let here = panels.output.is_empty() || panels.output == monitor.name;
    let shown = here && (panels.open() || progress > 0.0);

    if !shown {
        if !panels.open() {
            unsized_again();
        }

        return super::away("amend4-panel", Layer::Overlay);
    }

    let tall = monitor.height as f32;

    let window = LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-panel")
        .keyboard(if panels.listens() { Keyboard::Exclusive } else { Keyboard::None })
        .on_key(move |key| panels::key(current, key, tall));

    if panels.waiting() {
        // the compositor says where the pointer is as soon as this can be reached by it
        let ground = Rectangle::new().width(Parent).height(Parent);

        return window.child(if current.at_pointer() { ground.on_move(|point| Panels::found((point.x, point.y))) } else { ground });
    }

    drop(panels);

    let c = Theme::colors();

    let (panel, spot) = sized(current, || panels::build(&c, monitor, current));

    let (x, y) = panels::place(monitor, &panel, &spot);

    // things in the middle of the screen take all the attention, things under the bar do not
    let veil = match current {
        Panel::Power => 0.55,
        Panel::Windows => 0.35,
        _ => 0.0,
    };

    let clear = motion::effects(progress);
    let grown = motion::spatial(progress);

    let (width, height) = (width_of(&panel), height_of(&panel));

    // which point of the panel stays where it is while the rest unfolds from it, from 0 to 1
    let (across, along) = match spot {
        Spot::Above(_) => (0.5, 1.0),
        Spot::Bar(_) | Spot::Under(_) => match bar::edge() {
            Edge::Top => (0.5, 0.0),
            Edge::Bottom => (0.5, 1.0),
            Edge::Left => (0.0, 0.5),
            Edge::Right => (1.0, 0.5),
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
            merged(&c, panel, (x, y), grown.min(1.0)),
        ]));
    }

    let (narrow, low) = match spot {
        Spot::Middle => (0.94, 0.9),
        Spot::Point(..) => (0.8, 0.35),
        Spot::Side => (0.3, 1.0),
        Spot::Bar(_) | Spot::Under(_) if bar::edge().upright() => (0.55, 0.86),
        _ => (0.86, 0.55),
    };

    // never scaled: amane keeps a picture of every letter at every size it was drawn in, and runs
    // out of room for them in the middle of an animation
    let part = |least: f32| (least + (1.0 - least) * grown).min(1.0);

    let size = ((width * part(narrow)).round(), (height * part(low)).round());

    let (left, up) = (((width - size.0) * across).round(), ((height - size.1) * along).round());

    let panel = if size == (width, height) {
        panel
    } else {
        Rectangle::new().width(size.0).height(size.1).radius(panels::radius(current)).clip().child(at(-left, -up, panel))
    };

    // the end of the way is overshot a little, which the size cannot do
    let lift = |from: f32| (1.0 - grown) * 14.0 * (from * 2.0 - 1.0);

    let (x, y) = (x + left + lift(across), y + up + lift(along));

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
