//! The black frame around the screen, as thin strips so it costs almost no memory.

use amane::{Color, Full, Horizontal, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Stack, Vertical, Zone, children};

use crate::config::{Edge, Settings};
use crate::ui::shapes::{Side, inner_corner};

/// The strip across from the bar, with the two corners the bar does not draw.
pub fn far_edge(monitor: &Monitor) -> LayerWindow {
    let settings = Settings::read();
    let frame = &settings.config.frame;

    if frame.width + frame.radius <= 0.0 {
        return super::away("amend4-frame", Layer::Top);
    }

    let top = settings.config.bar.edge == Edge::Bottom;

    let (width, height) = (monitor.width as f32, frame.width + frame.radius);

    let (left, right) =
        if top { (Side::TopLeft, Side::TopRight) } else { (Side::BottomLeft, Side::BottomRight) };

    let strip = if top { 0.0 } else { frame.radius };
    let corners = if top { frame.width } else { 0.0 };

    let corner = |side, x: f32| {
        Rectangle::new()
            .width(frame.radius)
            .height(frame.radius)
            .translate(x, corners)
            .child(inner_corner(frame.radius, side, Color::BLACK))
    };

    LayerWindow::new()
        .width(Full)
        .height(height)
        .anchor_vertical(if top { Vertical::Top } else { Vertical::Bottom })
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .reserve(frame.width)
        .namespace("amend4-frame")
        .click_through()
        .child(Stack::new(children![
            Rectangle::new().width(Parent).height(frame.width).fill(Color::BLACK).translate(0.0, strip),
            Rectangle::new().width(frame.width).height(Parent).fill(Color::BLACK),
            Rectangle::new().width(frame.width).height(Parent).fill(Color::BLACK).translate(width - frame.width, 0.0),
            corner(left, frame.width),
            corner(right, width - frame.width - frame.radius),
        ]))
}

pub fn left_edge(_: &Monitor) -> LayerWindow {
    side(Horizontal::Left)
}

pub fn right_edge(_: &Monitor) -> LayerWindow {
    side(Horizontal::Right)
}

fn side(edge: Horizontal) -> LayerWindow {
    let width = Settings::read().config.frame.width;

    if width <= 0.0 {
        return super::away("amend4-frame", Layer::Top);
    }

    LayerWindow::new()
        .width(width)
        .height(Full)
        .anchor_horizontal(edge)
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("amend4-frame")
        .click_through()
        .child(Rectangle::new().width(Parent).height(Parent).fill(Color::BLACK))
}
