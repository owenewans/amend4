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
pub mod share;
pub mod switcher;
pub mod todo;
pub mod wallpapers;
pub mod weather;

use amane::{Key, Monitor, Rectangle, TextInput};

use crate::config::{Edge, LauncherLook, LauncherPlace, Settings};
use crate::plugins;
use crate::shell::{bar, dock, frame};
use crate::state::{Panel, Panels};
use crate::theme::Scheme;
use crate::ui::{height_of, width_of};

/// Where a panel sits.
pub enum Spot {
    /// Next to the bar: 0 at its beginning, 0.5 in the middle, 1 at its end.
    Bar(f32),
    /// Next to the bar, with its middle this far along the screen where there is room.
    Under(f32),
    Middle,
    /// In the middle across, near the top, for things that change their height while in use.
    High,
    /// Where the launcher was put: how far across and down in percent, and how tall it can get.
    Placed(LauncherPlace, f32),
    /// Resting on the dock or on the edge of the screen, this far across in percent.
    Low(u8),
    /// Grown out of whatever is at the lower edge, this far across in percent.
    Grown(u8),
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

    let around = bar::around();

    let room = height - around.top - around.bottom - distance() * 2.0;

    match panel {
        Panel::Launcher => {
            let settings = Settings::read();
            let place = settings.config.launcher_place;

            match settings.config.launcher {
                LauncherLook::Card | LauncherLook::Line => {
                    let most = room.min(height * 0.8);

                    (launcher::view(c, most), Spot::Placed(place, launcher::tallest(most)))
                }
                LauncherLook::Sheet => (launcher::view(c, room), Spot::Low(place.across)),
                LauncherLook::Merged => (launcher::view(c, room), Spot::Grown(place.across)),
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
        Panel::Share => (share::view(c, (width, height)), Spot::Middle),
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
            let (x, y) = Panels::read().point.unwrap_or((width / 2.0, height / 2.0));

            let (x, y) = match bar::edge() {
                Edge::Top => (x, around.top + distance()),
                Edge::Bottom => (x, height - around.bottom - distance()),
                Edge::Left => (around.left + distance(), y),
                Edge::Right => (width - around.right - distance(), y),
            };

            (menus::bar(c, &monitor.name), Spot::Point(x, y))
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

    let docked = dock::reserved() > 0.0;
    let distance = distance();

    let around = bar::around();
    let edge = bar::edge();

    // the first and the last place a panel can be at, both ways
    let (left, top) = (around.left + distance, around.top + distance);
    let (right, low) = (screen_width - around.right - distance - width, screen_height - around.bottom - distance - height);

    let within = |at: f32, first: f32, last: f32| at.min(last).max(first).round();

    // next to the bar, this far along it
    let beside = |x: f32, y: f32| match edge {
        Edge::Top => (x, top),
        Edge::Bottom => (x, low),
        Edge::Left => (left, y),
        Edge::Right => (right, y),
    };

    let along = |across: u8| (left + (right - left) * f32::from(across.min(100)) / 100.0).round();

    let (x, y) = match *spot {
        Spot::Bar(along) => beside(left + (right - left) * along, top + (low - top) * along),
        Spot::Under(at) => beside(within(at - width / 2.0, left, right), within(at - height / 2.0, top, low)),
        Spot::Above(at) => (within(at - width / 2.0, left, right), screen_height - dock::top() - 8.0 - height),
        Spot::Middle => ((screen_width - width) / 2.0, (screen_height - height) / 2.0),
        Spot::High => {
            let y = (screen_height * 0.16).min((screen_height - height) / 2.0).max(top);

            ((screen_width - width) / 2.0, y)
        }
        Spot::Placed(place, tallest) => {
            let down = f32::from(place.down.min(100)) / 100.0;

            // it grows down from where it is, except near the lower edge, where it grows up
            let room = (low + height - top - tallest).max(0.0);
            let rest = (tallest - height).max(0.0) * ((down - 0.5) * 2.0).max(0.0);

            (along(place.across), (top + room * down + rest).min(low).max(top).round())
        }
        Spot::Low(across) => {
            let below = if docked { dock::top() } else { around.bottom };

            (along(across), screen_height - below - distance - height)
        }
        Spot::Grown(across) => (along(across), screen_height - around.bottom - height),
        Spot::Side => (if edge == Edge::Right { right } else { left }, if edge == Edge::Bottom { low } else { top }),
        Spot::Point(x, y) => {
            let edge = frame::width() + 4.0;

            let turn = |at: f32, size: f32, end: f32| if at + size > end { (at - size).max(edge) } else { at };

            (turn(x, width, screen_width - edge), turn(y, height, screen_height - edge))
        }
    };

    // letters only stand on whole pixels, and would shake against what is behind them
    (x.round(), y.round())
}

/// A field that is typed into as soon as its panel is there. A panel on its way out does not take
/// the keyboard any more, or the next one would not get it.
fn typed_into(input: TextInput) -> TextInput {
    if Panels::read().open() { input.focused() } else { input }
}

pub fn key(panel: Panel, key: Key) {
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
        Panel::Share => share::key(key),
        Panel::Power => power::key(key),
        Panel::Wallpapers => wallpapers::key(key),
        Panel::Clipboard => clipboard::key(key),
        _ => {}
    }
}
