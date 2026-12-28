//! The border around the screen, as thin strips so it costs almost no memory.
//!
//! The bar draws the part on its own side. Nothing overlaps, or a see-through border would be
//! darker where two pieces meet.

use amane::{Color, Full, Horizontal, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Stack, Vertical, Zone, children};

use crate::config::{Config, Edge, FrameColor, Settings};
use crate::theme::{Scheme, Theme, alpha};
use crate::ui::shapes::{Side, inner_corner};

/// The thickest border, and the roundest corners, that still make sense.
pub const THICKEST: f32 = 32.0;
pub const ROUNDEST: f32 = 60.0;

/// How thick it is when it is switched on.
pub const USUAL: f32 = 10.0;

/// How much the border takes from each side of the screen.
pub fn width() -> f32 {
    thickness(&Settings::read().config)
}

/// Whole pixels: half of one leaves a blurry line along the screen.
pub fn thickness(config: &Config) -> f32 {
    config.frame.width.clamp(0.0, THICKEST).round()
}

pub fn radius(config: &Config) -> f32 {
    config.frame.radius.clamp(0.0, ROUNDEST).round()
}

/// What the bar stands on.
pub fn ground(c: &Scheme, config: &Config) -> Color {
    alpha(c.surface, f32::from(config.bar.opacity.min(100)) / 100.0)
}

pub fn color(c: &Scheme, config: &Config) -> Color {
    match config.frame.color {
        FrameColor::Bar => ground(c, config),
        FrameColor::Black => Color::BLACK,
        FrameColor::Accent => c.primary,
    }
}

/// The strip across from the bar, with the two corners the bar does not draw.
pub fn far_edge(monitor: &Monitor) -> LayerWindow {
    let settings = Settings::read();
    let config = &settings.config;

    let (thick, radius) = (thickness(config), radius(config));

    if thick <= 0.0 {
        return super::away("amend4-frame", Layer::Top);
    }

    let paint = color(&Theme::colors(), config);

    let top = config.bar.edge == Edge::Bottom;

    let width = monitor.width as f32;

    let (left, right) =
        if top { (Side::TopLeft, Side::TopRight) } else { (Side::BottomLeft, Side::BottomRight) };

    let (strip, corners) = if top { (0.0, thick) } else { (radius, 0.0) };

    let corner = |side, x: f32| {
        Rectangle::new().width(radius).height(radius).translate(x, corners).child(inner_corner(radius, side, paint))
    };

    LayerWindow::new()
        .width(Full)
        .height(thick + radius)
        .anchor_vertical(if top { Vertical::Top } else { Vertical::Bottom })
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .reserve(thick)
        .namespace("amend4-frame")
        .click_through()
        .child(Stack::new(children![
            Rectangle::new().width(Parent).height(thick).fill(paint).translate(0.0, strip),
            corner(left, thick),
            corner(right, width - thick - radius),
        ]))
}

pub fn left_edge(_: &Monitor) -> LayerWindow {
    side(Horizontal::Left)
}

pub fn right_edge(_: &Monitor) -> LayerWindow {
    side(Horizontal::Right)
}

fn side(edge: Horizontal) -> LayerWindow {
    let settings = Settings::read();
    let thick = thickness(&settings.config);

    if thick <= 0.0 {
        return super::away("amend4-frame", Layer::Top);
    }

    LayerWindow::new()
        .width(thick)
        .height(Full)
        .anchor_horizontal(edge)
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("amend4-frame")
        .click_through()
        .child(Rectangle::new().width(Parent).height(Parent).fill(color(&Theme::colors(), &settings.config)))
}
