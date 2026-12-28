//! Which panel is open, and on which monitor.

use std::time::{Duration, Instant};

use amane::{Animation, Service, Workspaces};

use crate::services::held::{held, shared};
use crate::services::{pointer, snapshots};
use crate::ui::motion;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Launcher,
    Control,
    Notifications,
    Media,
    Calendar,
    Weather,
    Resources,
    Power,
    Windows,
    Wallpapers,
    Clipboard,
    Todo,
    TrayMenu,
    DesktopMenu,
    BarMenu,
    /// The menu of a program in the dock.
    DockMenu(&'static str),
    /// The panel of a plugin's bar item, as `plugin/item`.
    Plugin(&'static str),
}

impl Panel {
    pub const ALL: [(&'static str, Panel); 12] = [
        ("launcher", Panel::Launcher),
        ("control", Panel::Control),
        ("notifications", Panel::Notifications),
        ("media", Panel::Media),
        ("calendar", Panel::Calendar),
        ("weather", Panel::Weather),
        ("resources", Panel::Resources),
        ("power", Panel::Power),
        ("windows", Panel::Windows),
        ("wallpapers", Panel::Wallpapers),
        ("clipboard", Panel::Clipboard),
        ("todo", Panel::Todo),
    ];

    /// Menus that open where they were asked for.
    pub fn at_pointer(self) -> bool {
        matches!(self, Panel::DesktopMenu | Panel::BarMenu)
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(known, _)| *known == name).map(|(_, panel)| *panel)
    }
}

pub struct Panels {
    /// Stays set while the panel fades out.
    pub current: Panel,
    pub output: String,
    /// Where a menu was asked for on its monitor. Nothing for as long as that is being found out.
    pub point: Option<(f32, f32)>,

    open: bool,
    /// Open, but nothing is drawn yet: a picture of the screen without it is being taken, or the
    /// place it goes to is not known.
    waiting: bool,
    progress: Animation,
    /// How far it was in when it began to close.
    left: f32,
    closed: Option<Instant>,
    /// When it took the place of another one that had the keyboard.
    replaced: Option<Instant>,
}

/// Milliseconds.
const OPENS: u64 = 320;
const CLOSES: u64 = 140;

shared!(Panels);

impl Service for Panels {
    fn new() -> Self {
        Self {
            current: Panel::Launcher,
            output: String::new(),
            point: None,
            open: false,
            waiting: false,
            progress: motion::animation(OPENS),
            left: 0.0,
            closed: None,
            replaced: None,
        }
    }

    fn listen() {}
}

impl Panels {
    pub fn is_open(&self, panel: Panel) -> bool {
        self.open && self.current == panel
    }

    pub fn open(&self) -> bool {
        self.open
    }

    /// Whether keys go to the panel.
    ///
    /// amane forgets which field was typed into only when the window loses the keyboard, so a panel
    /// that takes the place of another one lets go of it for a moment.
    pub fn listens(&self) -> bool {
        const MOMENT: Duration = Duration::from_millis(50);

        let letting_go = self.replaced.is_some_and(|since| since.elapsed() < MOMENT);

        if letting_go {
            motion::once_more();
        }

        self.open && !letting_go
    }

    /// How far the panel is in, from 0 to 1.
    pub fn progress(&self) -> f32 {
        if self.waiting {
            return 0.0;
        }

        let part = self.progress.value();

        if part < 1.0 && (self.open || self.left > 0.0) {
            motion::moves();
        }

        if self.open { part } else { self.left * (1.0 - part) }
    }

    pub fn show(panel: Panel, output: &str) {
        crate::panels::prepare(panel);

        let mut panels = Self::write();

        // the one before may have been closed by the same key or click
        let had_keyboard = panels.open || panels.closed.is_some_and(|closed| closed.elapsed() < Duration::from_millis(30));

        panels.replaced = (had_keyboard && panels.current != panel).then(Instant::now);

        // a panel replacing another one comes in from the start again
        if !panels.open || panels.current != panel {
            panels.progress = motion::animation(OPENS);
        }

        panels.current = panel;
        panels.output = String::from(output);
        panels.waiting = (panel == Panel::Windows && !panels.open) || panel.at_pointer();
        panels.point = None;
        panels.open = true;
        panels.progress.to(1.0);

        let waiting = panels.waiting;

        drop(panels);

        motion::set_hovered("", true);

        if waiting && !panel.at_pointer() {
            snapshots::renew(|| Self::write().begin());
        }
    }

    fn begin(&mut self) {
        self.waiting = false;

        if self.open {
            self.progress = motion::animation(OPENS);
            self.progress.to(1.0);
        }
    }

    /// Opens a menu where the pointer is.
    ///
    /// amane does not say where a click happened, but the window the menu opens on covers the
    /// screen, and the compositor tells a new window at once where the pointer is on it.
    pub fn show_here(panel: Panel, output: &str) {
        /// Times to look again, and the milliseconds before each.
        const TIMES: u32 = 12;
        const REST: u64 = 60;

        Self::show(panel, output);

        let output = String::from(output);

        std::thread::spawn(move || {
            for _ in 0..TIMES {
                // not every compositor says so by itself
                pointer::ask(&output);

                std::thread::sleep(Duration::from_millis(REST));

                let panels = Self::read();

                if !panels.is_open(panel) || !panels.waiting {
                    return;
                }
            }

            // a touch screen has no pointer, and then the menu opens in the middle
            Self::write().begin();
        });
    }

    /// The menu that waits for the pointer goes here.
    pub fn found(point: (f32, f32)) {
        let mut panels = Self::write();

        if panels.waiting && panels.current.at_pointer() {
            panels.point = Some(point);

            panels.begin();
        }
    }

    /// Closes whatever is open and waits until it is out of the picture. Not for views and handlers.
    pub fn clear() {
        Self::close();

        const GONE: Duration = Duration::from_millis(300);

        let since = Self::read().closed.map_or(GONE, |closed| closed.elapsed());

        std::thread::sleep(GONE.saturating_sub(since));
    }

    pub fn waiting(&self) -> bool {
        self.waiting
    }

    pub fn close() {
        let mut panels = Self::write();

        if panels.open {
            panels.open = false;
            panels.closed = Some(Instant::now());

            // leaving takes less time than coming in
            let now = panels.progress.value().min(1.0);

            panels.progress = motion::animation((CLOSES as f32 * now) as u64);
            panels.progress.to(1.0);
            panels.left = now;
        }
    }

    pub fn toggle(panel: Panel, output: &str) {
        if Self::read().is_open(panel) {
            Self::close();
        } else {
            Self::show(panel, output);
        }
    }
}

/// The monitor with keyboard focus, empty when the compositor does not say.
pub fn focused_output() -> String {
    held::<Workspaces>()
        .list()
        .iter()
        .find(|workspace| workspace.focused())
        .and_then(|workspace| workspace.output())
        .map(String::from)
        .unwrap_or_default()
}
