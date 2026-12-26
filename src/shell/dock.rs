//! An optional dock: pinned programs first, then whatever else is open.

use std::path::PathBuf;

use amane::{
    Apps, Button, Center, Column, Full, Layer, LayerWindow, Margin, Monitor, Rectangle, Row, Service, Vertical,
    Zone, children,
};

use crate::config::{Edge, Settings};
use crate::services::{app_icon, window_name};
use crate::services::windows::{Windows, focus};
use crate::ui::surface;
use crate::theme::Theme;
use crate::ui::{Items, lit, tap_with};

const ICON: f32 = 38.0;
const CELL: f32 = 54.0;
const HEIGHT: f32 = 66.0;

struct Slot {
    app: String,
    name: String,
    icon: Option<PathBuf>,
    windows: Vec<String>,
    focused: bool,
}

fn same(first: &str, second: &str) -> bool {
    let short = |name: &str| name.to_lowercase().rsplit('.').next().map(String::from).unwrap_or_default();

    short(first) == short(second)
}

fn slots() -> Vec<Slot> {
    let settings = Settings::read();
    let windows = Windows::read();
    let apps = Apps::read();

    let mut names: Vec<String> = settings.config.dock.pinned.clone();

    // in the order they were opened would need history, by name at least never jumps around
    let mut open: Vec<String> = windows.list.iter().map(|window| window.app.clone()).filter(|app| !app.is_empty()).collect();

    open.sort();

    for app in open {
        if !names.iter().any(|name| same(name, &app)) {
            names.push(app);
        }
    }

    names
        .into_iter()
        .map(|app| {
            let mine: Vec<_> = windows.list.iter().filter(|window| same(&window.app, &app)).collect();

            Slot {
                icon: app_icon(&apps, &app),
                name: mine.first().map_or_else(|| app.clone(), |window| window_name(&apps, &window.app, &window.title)),
                windows: mine.iter().map(|window| window.id.clone()).collect(),
                focused: mine.iter().any(|window| window.focused),
                app,
            }
        })
        .filter(|slot| slot.icon.is_some() || !slot.windows.is_empty())
        .collect()
}

fn launch(app: &str) {
    let apps = Apps::read();

    let icon = app_icon(&apps, app);

    if let Some(found) = apps.list().iter().find(|known| icon.is_some() && known.icon_path() == icon.as_deref()) {
        found.launch();
    }
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let c = Theme::colors();
    let settings = Settings::read();

    let shown = settings.config.dock.shown && settings.config.bar.edge != Edge::Bottom;

    let slots = if shown { slots() } else { Vec::new() };

    if !shown || slots.is_empty() {
        return super::away("amend4-dock", Layer::Top);
    }

    let width = slots.len() as f32 * CELL + 16.0;

    let mut row: Items = Vec::new();

    for slot in slots {
        let id = format!("dock {}", slot.app);

        let picture = match &slot.icon {
            Some(path) => crate::ui::tint::picture(&c, path, ICON),
            None => crate::ui::initial(&c, crate::ui::letter(&slot.name), ICON),
        };

        let (dot, ink) = match (slot.windows.is_empty(), slot.focused) {
            (true, _) => (0.0, c.primary),
            (false, true) => (18.0, c.primary),
            (false, false) => (5.0, c.on_surface_variant),
        };

        let dot = crate::ui::motion::glide(format!("dot {id}"), dot, 200);

        let cell = Rectangle::new()
            .width(CELL)
            .height(CELL)
            .radius(crate::ui::squeezed(&id, 16.0, 12.0))
            .fill(lit(&id, amane::Color::TRANSPARENT, c.on_surface))
            .align_child(Center, Center)
            .child(
                Column::new(children![picture, Rectangle::new().width(dot).height(4.0).radius(Full).fill(ink)])
                    .gap(3.0)
                    .align(Center),
            );

        let focused = slot.focused;

        // a click goes to the program, and on to its next window when it is there already
        row.push(Box::new(tap_with(cell, &id, move |button| match (button, slot.windows.as_slice()) {
            (Button::Right, _) => pin(&slot.app),
            (Button::Middle, _) | (_, []) => launch(&slot.app),
            (_, [only]) => focus(only),
            (_, [first, .., last]) => focus(if focused { last } else { first }),
        })));
    }

    let (across, down) = (monitor.width as f32, monitor.height as f32);

    let spot = surface::Spot { x: (across - width) / 2.0, y: down - HEIGHT - 8.0, screen: (across, down) };

    LayerWindow::new()
        .width(width)
        .height(HEIGHT)
        .anchor_vertical(Vertical::Bottom)
        .margin(Margin { top: 0, right: 0, bottom: 8, left: 0 })
        .layer(Layer::Top)
        .space(Zone::Reserve)
        .namespace("amend4-dock")
        .child(surface::mounted(
            &c,
            Rectangle::new()
                .width(width)
                .height(HEIGHT)
                .radius(24.0)
                .fill(surface::paint(&c, c.surface_container))
                .align_child(Center, Center)
                .child(Row::new(row)),
            spot,
            24.0,
            false,
        ))
}

fn pin(app: &str) {
    let app = String::from(app);

    Settings::change(|config| {
        let pinned = &mut config.dock.pinned;

        match pinned.iter().position(|name| same(name, &app)) {
            Some(at) => {
                pinned.remove(at);
            }
            None => pinned.push(app),
        }
    });
}
