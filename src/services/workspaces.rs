//! The workspaces, from amane for the compositors it asks by itself, and from the protocols that are
//! the same everywhere for the others.

use super::toplevels::{self, Toplevels};
use super::windows::{Compositor, compositor};
use crate::services::held::held;

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Workspace {
    pub id: i64,
    /// What it is counted as on its monitor.
    pub index: u32,
    pub name: Option<String>,
    pub output: Option<String>,
    /// The one its monitor shows.
    pub active: bool,
    /// The one that is worked on.
    pub focused: bool,
    pub urgent: bool,
    pub windows: u32,
}

impl Workspace {
    /// Whether it can be on this monitor.
    pub fn is_on(&self, output: &str) -> bool {
        self.output.as_deref().is_none_or(|name| name == output)
    }
}

pub fn by_protocols() -> bool {
    matches!(compositor(), Compositor::Jay | Compositor::Unknown)
}

pub fn list() -> Vec<Workspace> {
    let some = |text: &str| (!text.is_empty()).then(|| String::from(text));

    if by_protocols() {
        let toplevels = Toplevels::read();

        let workspaces = toplevels.spaces.iter().map(|space| Workspace {
            id: space.id,
            index: space.index,
            name: some(&space.name),
            output: some(&space.output),
            active: space.active,
            focused: space.focused,
            urgent: space.urgent,
            windows: toplevels.count(space),
        });

        return workspaces.collect();
    }

    let workspaces = held::<amane::Workspaces>();

    let workspaces = workspaces.list().iter().map(|workspace| Workspace {
        id: workspace.id(),
        index: workspace.index(),
        name: workspace.name().and_then(some),
        output: workspace.output().and_then(some),
        active: workspace.active(),
        focused: workspace.focused(),
        urgent: workspace.urgent(),
        windows: workspace.windows(),
    });

    workspaces.collect()
}

/// Goes to one that is there, or to the one with this number, which some make for that.
pub fn go(id: Option<i64>, index: u32, output: &str) {
    match (id, compositor()) {
        (Some(id), Compositor::Jay | Compositor::Unknown) => toplevels::focus_workspace(id),
        (Some(id), _) => amane::Workspaces::focus(id),
        (None, Compositor::Jay | Compositor::Unknown) => toplevels::create_workspace(&index.to_string(), output),
        (None, Compositor::Sway) => amane::spawn(&format!("swaymsg workspace number {index}")),
        (None, _) => amane::Workspaces::focus(i64::from(index)),
    }
}
