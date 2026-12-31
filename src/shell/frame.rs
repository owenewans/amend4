//! The border around the screen, as thin strips so it costs almost no memory.
//!
//! The bar draws the part on its own side. Nothing overlaps, or a see-through border would be
//! darker where two pieces meet.

use amane::{Color, Full, Horizontal, Layer, LayerWindow, Monitor, Parent, Rectangle, Stack, Vertical, Zone, children};

use crate::config::{Config, Edge, FrameColor, Settings, on_pixels};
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
    on_pixels(config.frame.width.clamp(0.0, THICKEST))
}

pub fn radius(config: &Config) -> f32 {
    on_pixels(config.frame.radius.clamp(0.0, ROUNDEST))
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

    let edge = config.bar.edge;
    let deep = thick + radius;

    let long = if edge.upright() { monitor.height } else { monitor.width };

    // placed for a strip on top, and turned to the other edges
    let place = |along: f32, across: f32, w: f32, h: f32| {
        let (x, y, w, h) = match edge {
            Edge::Bottom => (along, across, w, h),
            Edge::Top => (along, deep - across - h, w, h),
            Edge::Right => (across, along, h, w),
            Edge::Left => (deep - across - h, along, h, w),
        };

        Rectangle::new().width(w).height(h).translate(x, y)
    };

    let (first, last) = match edge {
        Edge::Bottom => (Side::TopLeft, Side::TopRight),
        Edge::Top => (Side::BottomLeft, Side::BottomRight),
        Edge::Right => (Side::TopLeft, Side::BottomLeft),
        Edge::Left => (Side::TopRight, Side::BottomRight),
    };

    let window = LayerWindow::new();

    let window = match edge {
        Edge::Bottom => window.width(Full).height(deep).anchor_vertical(Vertical::Top),
        Edge::Top => window.width(Full).height(deep).anchor_vertical(Vertical::Bottom),
        Edge::Right => window.width(deep).height(Full).anchor_horizontal(Horizontal::Left),
        Edge::Left => window.width(deep).height(Full).anchor_horizontal(Horizontal::Right),
    };

    window
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .reserve(thick)
        .namespace("amend4-frame")
        .click_through()
        .child(Stack::new(children![
            place(0.0, 0.0, long, thick).fill(paint),
            place(thick, thick, radius, radius).child(inner_corner(radius, first, paint)),
            place(long - thick - radius, thick, radius, radius).child(inner_corner(radius, last, paint)),
        ]))
}

/// The two strips between the bar and the far edge.
pub fn left_edge(_: &Monitor) -> LayerWindow {
    side(true)
}

pub fn right_edge(_: &Monitor) -> LayerWindow {
    side(false)
}

fn side(first: bool) -> LayerWindow {
    let settings = Settings::read();
    let config = &settings.config;

    let thick = thickness(config);

    if thick <= 0.0 {
        return super::away("amend4-frame", Layer::Top);
    }

    let window = LayerWindow::new();

    let window = if config.bar.edge.upright() {
        window.width(Full).height(thick).anchor_vertical(if first { Vertical::Top } else { Vertical::Bottom })
    } else {
        window.width(thick).height(Full).anchor_horizontal(if first { Horizontal::Left } else { Horizontal::Right })
    };

    window
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("amend4-frame")
        .click_through()
        .child(Rectangle::new().width(Parent).height(Parent).fill(color(&Theme::colors(), config)))
}
