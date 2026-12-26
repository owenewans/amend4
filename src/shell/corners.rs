//! Screen corners that open a panel when the pointer is pushed into them.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use amane::{Horizontal, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Vertical, Zone};

use crate::config::{Corner, Settings};
use crate::state::{Panel, Panels};

thread_local! {
    static LAST: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

pub fn top_left(monitor: &Monitor) -> LayerWindow {
    view(monitor, Vertical::Top, Horizontal::Left, Settings::read().config.corners.top_left)
}

pub fn top_right(monitor: &Monitor) -> LayerWindow {
    view(monitor, Vertical::Top, Horizontal::Right, Settings::read().config.corners.top_right)
}

pub fn bottom_left(monitor: &Monitor) -> LayerWindow {
    view(monitor, Vertical::Bottom, Horizontal::Left, Settings::read().config.corners.bottom_left)
}

pub fn bottom_right(monitor: &Monitor) -> LayerWindow {
    view(monitor, Vertical::Bottom, Horizontal::Right, Settings::read().config.corners.bottom_right)
}

fn view(monitor: &Monitor, vertical: Vertical, horizontal: Horizontal, corner: Corner) -> LayerWindow {
    if corner == Corner::Off {
        return super::away("amend4-corner", Layer::Overlay);
    }

    let output = monitor.name.clone();

    LayerWindow::new()
        .width(2.0)
        .height(2.0)
        .anchor_vertical(vertical)
        .anchor_horizontal(horizontal)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-corner")
        .child(Rectangle::new().width(Parent).height(Parent).on_hover(move |inside| {
            if inside {
                run(corner, &output);
            }
        }))
}

fn run(corner: Corner, output: &str) {
    // the pointer shakes in the corner, which must not close what it just opened
    let recent = LAST.with_borrow(|last| last.is_some_and(|last| last.elapsed() < Duration::from_millis(600)));

    if recent {
        return;
    }

    LAST.set(Some(Instant::now()));

    let panel = match corner {
        Corner::Off => return,
        Corner::Launcher => Panel::Launcher,
        Corner::Control => Panel::Control,
        Corner::Media => Panel::Media,
        Corner::Wallpapers => Panel::Wallpapers,
        Corner::Notifications => Panel::Notifications,
        Corner::Windows => Panel::Windows,
    };

    Panels::toggle(panel, output);
}
