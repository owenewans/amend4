//! Everything that opens over the desktop, one at a time.

pub mod calendar;
pub mod control;
pub mod launcher;
pub mod media;
pub mod menus;
pub mod notifications;
pub mod power;
pub mod resources;
pub mod switcher;
pub mod wallpapers;
pub mod weather;

use amane::{Key, Monitor, Rectangle, Service};

use crate::config::{Edge, Settings};
use crate::shell::bar;
use crate::state::{Panel, Panels};
use crate::theme::Scheme;
use crate::ui::{height_of, width_of};

/// Where a panel sits.
pub enum Spot {
    /// Under the bar: 0 at the left end, 0.5 in the middle, 1 at the right end.
    Bar(f32),
    Middle,
    /// In the middle across, near the top, for things that change their height while in use.
    High,
    /// With its corner at this point, turned around where it would leave the screen.
    Point(f32, f32),
}

/// Gets a panel ready before it is shown.
pub fn prepare(panel: Panel) {
    match panel {
        Panel::Launcher => launcher::reset(),
        Panel::Control => control::reset(),
        Panel::Windows => switcher::reset(),
        Panel::Wallpapers => wallpapers::reset(),
        Panel::Power => power::reset(),
        Panel::Calendar => calendar::reset(),
        _ => {}
    }
}

pub fn build(c: &Scheme, monitor: &Monitor, panel: Panel) -> (Rectangle, Spot) {
    let (width, height) = (monitor.width as f32, monitor.height as f32);

    let room = height - bar::thickness() - 32.0;

    match panel {
        Panel::Launcher => (launcher::view(c), Spot::High),
        Panel::Control => (control::view(c, room), Spot::Bar(1.0)),
        Panel::Notifications => (notifications::view(c, room), Spot::Bar(1.0)),
        Panel::Media => (media::view(c), Spot::Bar(0.5)),
        Panel::Calendar => (calendar::view(c), Spot::Bar(1.0)),
        Panel::Weather => (weather::view(c), Spot::Bar(1.0)),
        Panel::Resources => (resources::view(c), Spot::Bar(1.0)),
        Panel::Power => (power::view(c), Spot::Middle),
        Panel::Windows => (switcher::view(c), Spot::Middle),
        Panel::Wallpapers => (wallpapers::view(c, width, room), Spot::Bar(0.5)),
        Panel::TrayMenu => (menus::tray(c), Spot::Bar(1.0)),
        Panel::DesktopMenu => {
            let (x, y) = Panels::read().point;

            (menus::desktop(c, &monitor.name), Spot::Point(x, y))
        }
    }
}

/// The top left corner of a panel on its monitor.
pub fn place(monitor: &Monitor, panel: &Rectangle, spot: &Spot) -> (f32, f32) {
    let (screen_width, screen_height) = (monitor.width as f32, monitor.height as f32);
    let (width, height) = (width_of(panel), height_of(panel));

    let settings = Settings::read();
    let margin = settings.config.frame.width + 12.0;
    let bottom = settings.config.bar.edge == Edge::Bottom;

    drop(settings);

    let bar = bar::thickness();

    match *spot {
        Spot::Bar(along) => {
            let x = margin + (screen_width - width - margin * 2.0) * along;
            let y = if bottom { screen_height - bar - 12.0 - height } else { bar + 12.0 };

            (x, y)
        }
        Spot::Middle => ((screen_width - width) / 2.0, (screen_height - height) / 2.0),
        Spot::High => {
            let y = (screen_height * 0.16).min((screen_height - height) / 2.0).max(if bottom { margin } else { bar + 12.0 });

            ((screen_width - width) / 2.0, y)
        }
        Spot::Point(x, y) => {
            // the desktop starts after the bar and the frame
            let (x, y) = (x + margin - 12.0, y + if bottom { margin - 12.0 } else { bar });

            let turn = |at: f32, size: f32, end: f32| if at + size > end { (at - size).max(margin) } else { at };

            (turn(x, width, screen_width - margin), turn(y, height, screen_height - margin))
        }
    }
}

pub fn key(panel: Panel, key: Key) {
    if key == Key::Escape {
        let handled = match panel {
            Panel::Control => control::back(),
            Panel::TrayMenu => menus::back(),
            Panel::Launcher => launcher::back(),
            _ => false,
        };

        if !handled {
            Panels::close();
        }

        return;
    }

    match panel {
        Panel::Launcher => launcher::key(key),
        Panel::Windows => switcher::key(key),
        Panel::Power => power::key(key),
        Panel::Wallpapers => wallpapers::key(key),
        _ => {}
    }
}
