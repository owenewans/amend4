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
    /// Over the dock, with its middle this far along the screen.
    Above(f32),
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
        Panel::Windows => (switcher::view(c, (width, height)), Spot::Middle),
        Panel::Wallpapers => (wallpapers::view(c, width, room), Spot::Bar(0.5)),
        Panel::TrayMenu => (menus::tray(c), Spot::Bar(1.0)),
        Panel::Plugin(name) => (plugins::panel(c, name, room), Spot::Bar(1.0)),
        Panel::DockMenu(app) => {
            (menus::dock(c, app), Spot::Above(dock::place_of(&monitor.name, app).unwrap_or(width / 2.0)))
        }
        Panel::BarMenu => {
            let (x, y) = Panels::read().point;

            (menus::bar(c, &monitor.name), Spot::Point(x, y))
        }
        Panel::DesktopMenu => {
            let (x, y) = Panels::read().point;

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

/// Where the desktop starts on a monitor: after the border, and after the bar when that is above.
pub fn desktop_origin() -> (f32, f32) {
    let edge = frame::width();

    (edge, if bar::at_bottom() { edge } else { bar::thickness() })
}

/// The top left corner of a panel on its monitor.
pub fn place(monitor: &Monitor, panel: &Rectangle, spot: &Spot) -> (f32, f32) {
    let (screen_width, screen_height) = (monitor.width as f32, monitor.height as f32);
    let (width, height) = (width_of(panel), height_of(panel));

    let settings = Settings::read();
    let margin = frame::thickness(&settings.config) + 12.0;
    let bottom = settings.config.bar.edge == Edge::Bottom;

    drop(settings);

    let bar = bar::thickness();
    let under = if bottom { screen_height - bar - 12.0 - height } else { bar + 12.0 };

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
            let y = (screen_height * 0.16).min((screen_height - height) / 2.0).max(if bottom { margin } else { bar + 12.0 });

            ((screen_width - width) / 2.0, y)
        }
        Spot::Point(x, y) => {
            let (left, top) = desktop_origin();
            let (x, y) = (x + left, y + top);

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
