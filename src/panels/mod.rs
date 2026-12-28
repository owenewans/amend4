//! Everything that opens over the desktop, one at a time.

pub mod calendar;
pub mod clipboard;
pub mod control;
pub mod launcher;
pub mod media;
pub mod menus;
pub mod note;
pub mod notifications;
pub mod power;
pub mod resources;
pub mod switcher;
pub mod todo;
pub mod wallpapers;
pub mod weather;

use amane::{Key, Monitor, Rectangle};

use crate::config::{Edge, LauncherLook, Settings};
use crate::plugins;
use crate::shell::{bar, dock, frame};
use crate::state::{Panel, Panels};
use crate::theme::Scheme;
use crate::ui::{height_of, width_of};

/// Where a panel sits.
pub enum Spot {
    /// Under the bar: 0 at the left end, 0.5 in the middle, 1 at the right end.
    Bar(f32),
    /// Under the bar, with its middle this far along the screen where there is room.
    Under(f32),
    Middle,
    /// In the middle across, near the top, for things that change their height while in use.
    High,
    /// In the middle across, resting on the dock or on the edge of the screen.
    Low,
    /// In the corner under the bar.
    Side,
    /// Over the dock, with its middle this far along the screen.
    Above(f32),
    /// With its corner at this point of the screen, turned around where it would leave it.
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
        Panel::Clipboard => clipboard::reset(),
        Panel::Notifications => notifications::reset(),
        Panel::Todo => todo::reset(),
        Panel::Plugin(name) => plugins::send(name, |_| plugins::Event::Opened),
        _ => {}
    }
}

pub fn build(c: &Scheme, monitor: &Monitor, panel: Panel) -> (Rectangle, Spot) {
    let (drawn, spot) = draw(c, monitor, panel);

    // wherever its item has been moved to, or where it usually is when the bar does not have it
    match bar::place_of(&monitor.name, panel) {
        Some(at) => (drawn, Spot::Under(at)),
        None => (drawn, spot),
    }
}

fn draw(c: &Scheme, monitor: &Monitor, panel: Panel) -> (Rectangle, Spot) {
    let (width, height) = (monitor.width as f32, monitor.height as f32);

    let room = height - bar::thickness() - frame::width() - distance() * 2.0;

    match panel {
        Panel::Launcher => {
            let look = Settings::read().config.launcher;

            match look {
                LauncherLook::Card | LauncherLook::Line => (launcher::view(c, room.min(height * 0.8)), Spot::High),
                LauncherLook::Sheet => (launcher::view(c, room), Spot::Low),
                LauncherLook::Drawer => (launcher::view(c, room), Spot::Side),
            }
        }
        Panel::Control => (control::view(c, room), Spot::Bar(1.0)),
        Panel::Notifications => (notifications::view(c, room), Spot::Bar(1.0)),
        Panel::Media => (media::view(c), Spot::Bar(0.5)),
        Panel::Calendar => (calendar::view(c), Spot::Bar(1.0)),
        Panel::Weather => (weather::view(c), Spot::Bar(1.0)),
        Panel::Resources => (resources::view(c), Spot::Bar(1.0)),
        Panel::Power => (power::view(c), Spot::Middle),
        Panel::Windows => (switcher::view(c, (width, height)), Spot::Middle),
        Panel::Wallpapers => (wallpapers::view(c, width, room), Spot::Bar(0.5)),
        Panel::Clipboard => (clipboard::view(c, room.min(height * 0.7)), Spot::High),
        Panel::Todo => (todo::view(c, room), Spot::Bar(1.0)),
        Panel::TrayMenu => (menus::tray(c), Spot::Bar(1.0)),
        Panel::Plugin(name) => (plugins::panel(c, name, room), Spot::Bar(1.0)),
        Panel::DockMenu(app) => {
            (menus::dock(c, app), Spot::Above(dock::place_of(&monitor.name, app).unwrap_or(width / 2.0)))
        }
        Panel::BarMenu => {
            // next to the bar, wherever on it the pointer was
            let bar = bar::thickness() + distance();

            let x = Panels::read().point.map_or(width / 2.0, |(x, _)| x);

            (menus::bar(c, &monitor.name), Spot::Point(x, if bar::at_bottom() { height - bar } else { bar }))
        }
        Panel::DesktopMenu => {
            let (x, y) = Panels::read().point.unwrap_or((width / 2.0, height / 2.0));

            (menus::desktop(c, &monitor.name), Spot::Point(x, y))
        }
    }
}

/// How round a panel is, for the shadow and the blur behind it.
pub fn radius(panel: Panel) -> f32 {
    match panel {
        Panel::TrayMenu | Panel::DesktopMenu | Panel::BarMenu | Panel::DockMenu(_) => crate::ui::menu::RADIUS,
        _ => 28.0,
    }
}

/// The space panels keep to the bar and to the sides of the screen.
pub fn distance() -> f32 {
    Settings::read().config.panels.distance.clamp(0.0, 60.0).round()
}

/// The space inside a panel, around everything in it.
pub fn inset() -> f32 {
    Settings::read().config.panels.padding.clamp(4.0, 32.0).round()
}

/// The top left corner of a panel on its monitor.
pub fn place(monitor: &Monitor, panel: &Rectangle, spot: &Spot) -> (f32, f32) {
    let (screen_width, screen_height) = (monitor.width as f32, monitor.height as f32);
    let (width, height) = (width_of(panel), height_of(panel));

    let settings = Settings::read();
    let distance = settings.config.panels.distance.clamp(0.0, 60.0).round();
    let margin = frame::thickness(&settings.config) + distance;
    let bottom = settings.config.bar.edge == Edge::Bottom;
    let docked = settings.config.dock.shown && !settings.config.dock.hide;

    drop(settings);

    let bar = bar::thickness();
    let under = if bottom { screen_height - bar - distance - height } else { bar + distance };

    match *spot {
        Spot::Bar(along) => {
            let x = margin + (screen_width - width - margin * 2.0) * along;

            (x, under)
        }
        Spot::Under(at) => ((at - width / 2.0).min(screen_width - margin - width).max(margin).round(), under),
        Spot::Above(at) => {
            ((at - width / 2.0).min(screen_width - margin - width).max(margin).round(), screen_height - dock::top() - 8.0 - height)
        }
        Spot::Middle => ((screen_width - width) / 2.0, (screen_height - height) / 2.0),
        Spot::High => {
            let y = (screen_height * 0.16).min((screen_height - height) / 2.0).max(if bottom { margin } else { bar + distance });

            ((screen_width - width) / 2.0, y)
        }
        Spot::Low => {
            let below = if docked { dock::top() } else if bottom { bar } else { margin - distance };

            ((screen_width - width) / 2.0, screen_height - below - distance - height)
        }
        Spot::Side => (margin, under),
        Spot::Point(x, y) => {
            let edge = frame::width() + 4.0;

            let turn = |at: f32, size: f32, end: f32| if at + size > end { (at - size).max(edge) } else { at };

            (turn(x, width, screen_width - edge), turn(y, height, screen_height - edge))
        }
    }
}

pub fn key(panel: Panel, key: Key, screen: f32) {
    if key == Key::Escape {
        let handled = match panel {
            Panel::Control => control::back(),
            Panel::TrayMenu => menus::back(),
            Panel::Launcher => launcher::back(),
            Panel::Todo => todo::back(),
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
        Panel::Clipboard => clipboard::key(key, screen * 0.7),
        _ => {}
    }
}
