//! Which panel is open, and on which monitor.

use amane::{Animation, Service, Workspaces};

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
    progress: Animation,
    /// How far it was in when it began to close.
    left: f32,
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
            progress: motion::animation(OPENS),
            left: 0.0,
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
        panels.open = true;
        panels.progress.to(1.0);

        motion::set_hovered("", true);
    }

    pub fn show_at(panel: Panel, output: &str, point: (f32, f32)) {
        Self::write().point = point;

        Self::show(panel, output);
    }

    pub fn close() {
        let mut panels = Self::write();

        if panels.open {
            panels.open = false;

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
