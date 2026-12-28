//! Which panel is open, and on which monitor.

use std::time::{Duration, Instant};

use amane::{Animation, Service, Workspaces};

use crate::services::snapshots;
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
    TrayMenu,
    DesktopMenu,
    BarMenu,
    /// The menu of a program in the dock.
    DockMenu(&'static str),
    /// The panel of a plugin's bar item, as `plugin/item`.
    Plugin(&'static str),
}

impl Panel {
    pub const ALL: [(&'static str, Panel); 10] = [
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
    ];

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(known, _)| *known == name).map(|(_, panel)| *panel)
    }
}

pub struct Panels {
    /// Stays set while the panel fades out.
    pub current: Panel,
    pub output: String,
    /// Where a menu was asked for, from the top left of its monitor.
    pub point: (f32, f32),

    open: bool,
    /// Open, but nothing is drawn yet: a picture of the screen without it is being taken.
    waiting: bool,
    progress: Animation,
    /// How far it was in when it began to close.
    left: f32,
    closed: Option<Instant>,
}

/// Milliseconds.
const OPENS: u64 = 320;
const CLOSES: u64 = 140;

impl Service for Panels {
    fn new() -> Self {
        Self {
            current: Panel::Launcher,
            output: String::new(),
            point: (0.0, 0.0),
            open: false,
            waiting: false,
            progress: motion::animation(OPENS),
            left: 0.0,
            closed: None,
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

    /// How far the panel is in, from 0 to 1.
    pub fn progress(&self) -> f32 {
        if self.waiting {
            return 0.0;
        }

        let part = self.progress.value();

        if self.open { part } else { self.left * (1.0 - part) }
    }

    pub fn show(panel: Panel, output: &str) {
        crate::panels::prepare(panel);

        let mut panels = Self::write();

        // a panel replacing another one comes in from the start again
        if !panels.open || panels.current != panel {
            panels.progress = motion::animation(OPENS);
        }

        panels.current = panel;
        panels.output = String::from(output);
        panels.waiting = panel == Panel::Windows && !panels.open;
        panels.open = true;
        panels.progress.to(1.0);

        let waiting = panels.waiting;

        drop(panels);

        motion::set_hovered("", true);

        if waiting {
            snapshots::renew(|| {
                let mut panels = Self::write();

                panels.waiting = false;

                if panels.open {
                    panels.progress = motion::animation(OPENS);
                    panels.progress.to(1.0);
                }
            });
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

    pub fn show_at(panel: Panel, output: &str, point: (f32, f32)) {
        Self::write().point = point;

        Self::show(panel, output);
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
    Workspaces::read()
        .list()
        .iter()
        .find(|workspace| workspace.focused())
        .and_then(|workspace| workspace.output())
        .map(String::from)
        .unwrap_or_default()
}
