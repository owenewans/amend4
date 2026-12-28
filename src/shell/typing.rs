//! Typing in the overview of niri goes to the launcher.
//!
//! No window has the keyboard there, so a pixel that nobody can see takes it. The keys niri itself
//! uses in the overview are handed back to it.

use amane::{Key, Keyboard, Layer, LayerWindow, Monitor, Rectangle, Service, Zone};

use crate::config::Settings;
use crate::panels::launcher;
use crate::services::held::shared;
use crate::services::windows::{Compositor, compositor};
use crate::state::{Panel, Panels, focused_output};

#[derive(Default)]
pub struct Overview {
    open: bool,
}

shared!(Overview);

impl Service for Overview {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        if compositor() != Compositor::Niri {
            return;
        }

        for event in amane::lines("niri msg -j event-stream") {
            if event.starts_with("{\"OverviewOpenedOrClosed\"") {
                Self::write().open = event.contains("true");
            }
        }

        panic!("the compositor's event stream ended");
    }
}

/// Leaves the overview, once something has been chosen that opens in front of it.
pub fn leave_overview() {
    if compositor() == Compositor::Niri && Settings::read().config.overview_typing && Overview::read().open {
        amane::spawn("niri msg action close-overview");
    }
}

pub fn view(_: &Monitor) -> LayerWindow {
    const NAME: &str = "amend4-typing";

    if compositor() != Compositor::Niri || !Settings::read().config.overview_typing || !Overview::read().open {
        return super::away(NAME, Layer::Overlay);
    }

    let panels = Panels::read();

    // until the launcher is there and has the keyboard itself, what is typed still comes here
    let takes = !panels.open() || (panels.is_open(Panel::Launcher) && panels.progress() < 1.0);

    LayerWindow::new()
        .width(1.0)
        .height(1.0)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace(NAME)
        .click_through()
        .keyboard(if takes { Keyboard::Exclusive } else { Keyboard::None })
        .on_key(pressed)
        .child(Rectangle::new().width(1.0).height(1.0))
}

fn pressed(key: Key) {
    let open = Panels::read().is_open(Panel::Launcher);

    let niri = |action: &str| amane::spawn(&format!("niri msg action {action}"));

    match key {
        Key::Character(letter) if open => launcher::add(letter),
        Key::Character(letter) => {
            Panels::show(Panel::Launcher, &focused_output());

            launcher::open_with(&letter.to_string());
        }
        Key::Space | Key::Backspace | Key::Enter if open => launcher::key(key),
        Key::Escape | Key::Enter => niri("close-overview"),
        Key::Left => niri("focus-column-left"),
        Key::Right => niri("focus-column-right"),
        Key::Up => niri("focus-window-or-workspace-up"),
        Key::Down => niri("focus-window-or-workspace-down"),
        _ => {}
    }
}
