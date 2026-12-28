//! Windows, workspaces and monitors as the Wayland protocols tell them that belong to no compositor in
//! particular. Jay is followed this way, and whatever has no commands of its own that we know.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::Service;
use serde_json::Value;
use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self as group, ExtWorkspaceGroupHandleV1 as GroupHandle},
    ext_workspace_handle_v1::{self as workspace, ExtWorkspaceHandleV1 as SpaceHandle},
    ext_workspace_manager_v1::{self as manager, ExtWorkspaceManagerV1 as Manager},
};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1::ZxdgOutputManagerV1,
    zxdg_output_v1::{self, ZxdgOutputV1},
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as toplevel, ZwlrForeignToplevelHandleV1 as TopHandle},
    zwlr_foreign_toplevel_manager_v1::{self as toplevels, ZwlrForeignToplevelManagerV1 as TopManager},
};

use super::windows::{Compositor, Windows, compositor, text};
use crate::i18n::t;
use crate::services::held::shared;
use crate::services::notify::Note;
use crate::ui::icons;

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Top {
    pub id: String,
    pub app: String,
    pub title: String,
    /// The monitor it is on.
    pub output: String,
    pub focused: bool,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Space {
    pub id: i64,
    pub index: u32,
    pub name: String,
    pub output: String,
    /// The one its monitor shows.
    pub active: bool,
    /// The one that is worked on.
    pub focused: bool,
    pub urgent: bool,
}

/// A window as Jay itself knows it.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Known {
    pub app: String,
    pub title: String,
    pub workspace: String,
    pub output: String,
    pub visible: bool,
    pub floating: bool,
    /// Where it is among all monitors, and how large.
    pub at: (f32, f32),
    pub size: (f32, f32),
}

#[derive(Default)]
pub struct Toplevels {
    pub windows: Vec<Top>,
    pub spaces: Vec<Space>,
    /// The monitors, and where each begins.
    pub monitors: Vec<(String, (f64, f64))>,
    /// Only on Jay.
    pub known: Vec<Known>,
    /// Whether the compositor tells which windows there are.
    pub lists: bool,
}

shared!(Toplevels);

impl Service for Toplevels {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        if let Err(error) = follow() {
            eprintln!("amend4: the windows and workspaces cannot be followed: {error}");

            return;
        }

        panic!("the connection to the compositor ended");
    }
}

/// What it takes to change something.
struct Hands {
    wire: Connection,
    seat: Option<wl_seat::WlSeat>,
    manager: Option<Manager>,
    tops: Vec<(String, TopHandle)>,
    spaces: Vec<(i64, SpaceHandle)>,
    groups: Vec<(String, GroupHandle)>,
}

static HANDS: Mutex<Option<Hands>> = Mutex::new(None);

fn act(act: impl FnOnce(&Hands)) {
    if let Some(hands) = &*HANDS.lock().unwrap_or_else(PoisonError::into_inner) {
        act(hands);

        let _ = hands.wire.flush();
    }
}

pub fn focus_window(id: &str) {
    act(|hands| {
        if let (Some((_, window)), Some(seat)) = (hands.tops.iter().find(|(known, _)| known == id), &hands.seat) {
            window.activate(seat);
        }
    });
}

pub fn close_window(id: &str) {
    act(|hands| {
        if let Some((_, window)) = hands.tops.iter().find(|(known, _)| known == id) {
            window.close();
        }
    });
}

pub fn focus_workspace(id: i64) {
    act(|hands| {
        if let (Some((_, space)), Some(manager)) = (hands.spaces.iter().find(|(known, _)| *known == id), &hands.manager) {
            space.activate();
            manager.commit();
        }
    });
}

/// The workspace that was just asked for, and its monitor. Making one does not go to it yet.
static WANTED: Mutex<Option<(String, String, Instant)>> = Mutex::new(None);

/// Makes a workspace on this monitor and goes to it.
pub fn create_workspace(name: &str, output: &str) {
    *WANTED.lock().unwrap_or_else(PoisonError::into_inner) = Some((String::from(name), String::from(output), Instant::now()));

    act(|hands| {
        if let (Some((_, group)), Some(manager)) = (hands.groups.iter().find(|(known, _)| known == output), &hands.manager) {
            group.create_workspace(String::from(name));
            manager.commit();
        }
    });
}

/// Goes to the workspace that was asked for, as soon as it is there.
fn go_to_wanted(spaces: &[Space]) {
    /// Nobody waits for it any longer than that.
    const PATIENCE: Duration = Duration::from_secs(2);

    let mut wanted = WANTED.lock().unwrap_or_else(PoisonError::into_inner);

    let Some((name, output, since)) = &*wanted else {
        return;
    };

    let found = spaces.iter().find(|space| space.name == *name && space.output == *output);

    if found.is_none() && since.elapsed() < PATIENCE {
        return;
    }

    let away = found.filter(|space| !space.active).map(|space| space.id);

    *wanted = None;

    drop(wanted);

    if let Some(id) = away {
        focus_workspace(id);
    }
}

impl Toplevels {
    /// The windows of Jay, each with what is known of it otherwise.
    pub fn matched(&self) -> Vec<(&Top, Option<&Known>)> {
        let mut free: Vec<&Known> = self.known.iter().collect();

        self.windows
            .iter()
            .map(|window| {
                let found = free.iter().position(|known| known.app == window.app && known.title == window.title);

                (window, found.map(|index| free.remove(index)))
            })
            .collect()
    }

    /// How many windows a workspace has. Where nobody counts them, one stands for any number.
    pub fn count(&self, space: &Space) -> u32 {
        if compositor() == Compositor::Jay {
            return self.known.iter().filter(|known| known.workspace == space.name).count() as u32;
        }

        u32::from(!space.active || self.windows.iter().any(|window| window.focused && window.output == space.output))
    }
}

#[derive(Default)]
struct Monitor {
    handle: Option<wl_output::WlOutput>,
    global: u32,
    /// Asks for its place, which is what programs count from.
    logical: Option<ZxdgOutputV1>,
    name: String,
    at: (i32, i32),
}

struct Group {
    handle: GroupHandle,
    output: Option<wl_output::WlOutput>,
    creates: bool,
}

struct SpaceDraft {
    handle: SpaceHandle,
    group: Option<ObjectId>,
    name: String,
    coordinates: Vec<u32>,
    state: workspace::State,
    /// When it came to the front last.
    since: u32,
}

struct TopDraft {
    handle: TopHandle,
    app: String,
    title: String,
    outputs: Vec<wl_output::WlOutput>,
    focused: bool,
    /// Everything about it has been told once.
    ready: bool,
}

/// The window used last, and the workspaces in front at that time.
struct Last {
    window: ObjectId,
    front: Vec<ObjectId>,
}

#[derive(Default)]
struct Follower {
    logicals: Option<ZxdgOutputManagerV1>,
    monitors: Vec<Monitor>,
    groups: Vec<Group>,
    spaces: Vec<SpaceDraft>,
    tops: Vec<TopDraft>,
    /// How many workspaces came to the front so far.
    turns: u32,
    last: Option<Last>,
    changed: bool,
    ended: bool,
}

fn follow() -> Result<(), String> {
    let wire = Connection::connect_to_env().map_err(|error| error.to_string())?;

    let (globals, mut events) = registry_queue_init::<Follower>(&wire).map_err(|error| error.to_string())?;

    let queue = events.handle();

    let mut follower = Follower { logicals: globals.bind(&queue, 1..=3, ()).ok(), ..Follower::default() };

    for global in globals.contents().clone_list() {
        if global.interface == wl_output::WlOutput::interface().name {
            follower.monitor(globals.registry(), global.name, global.version, &queue);
        }
    }

    let seat: Option<wl_seat::WlSeat> = globals.bind(&queue, 1..=1, ()).ok();

    // the monitors have to be known before anything can be on them
    let manager: Option<Manager> = globals.bind(&queue, 1..=1, ()).ok();
    let tops: Option<TopManager> = globals.bind(&queue, 1..=3, ()).ok();

    Toplevels::write().lists = tops.is_some();

    if compositor() == Compositor::Jay && (manager.is_none() || tops.is_none()) {
        locked_out();
    }

    let closer = (compositor() == Compositor::Jay).then(look_closer);

    events.roundtrip(&mut follower).map_err(|error| error.to_string())?;

    while !follower.ended {
        if std::mem::take(&mut follower.changed) {
            follower.remember();

            *HANDS.lock().unwrap_or_else(PoisonError::into_inner) = Some(follower.hands(&wire, seat.as_ref(), manager.as_ref()));

            follower.tell();

            if let Some(closer) = &closer {
                let _ = closer.send(());
            }
        }

        events.blocking_dispatch(&mut follower).map_err(|error| error.to_string())?;
    }

    Ok(())
}

/// Jay only shows windows and workspaces to programs it was told to trust.
fn locked_out() {
    let title = t("Jay does not trust amend4", "Jay не доверяет amend4");

    let detail = t(
        "Start it with privileged = true for windows, workspaces, the lock and screenshots",
        "Запускай его с privileged = true, иначе не будет окон, рабочих столов, блокировки и скриншотов",
    );

    Note::new(title, detail).symbol(icons::LOCK).send();
}

impl Follower {
    fn monitor(&mut self, registry: &wl_registry::WlRegistry, global: u32, version: u32, queue: &QueueHandle<Self>) {
        let handle: wl_output::WlOutput = registry.bind(global, version.min(4), queue, ());

        let logical = self.logicals.as_ref().map(|logicals| logicals.get_xdg_output(&handle, queue, handle.id()));

        self.monitors.push(Monitor { handle: Some(handle), global, logical, ..Monitor::default() });
    }

    fn monitor_name(&self, output: &wl_output::WlOutput) -> String {
        self.monitors.iter().find(|monitor| monitor.handle.as_ref() == Some(output)).map(|monitor| monitor.name.clone()).unwrap_or_default()
    }

    fn group_output(&self, id: Option<&ObjectId>) -> String {
        let group = self.groups.iter().find(|group| Some(&group.handle.id()) == id);

        group.and_then(|group| group.output.as_ref()).map(|output| self.monitor_name(output)).unwrap_or_default()
    }

    fn hands(&self, wire: &Connection, seat: Option<&wl_seat::WlSeat>, manager: Option<&Manager>) -> Hands {
        Hands {
            wire: wire.clone(),
            seat: seat.cloned(),
            manager: manager.cloned(),
            tops: self.tops.iter().map(|top| (number(&top.handle).to_string(), top.handle.clone())).collect(),
            spaces: self.spaces.iter().map(|space| (i64::from(number(&space.handle)), space.handle.clone())).collect(),
            groups: self
                .groups
                .iter()
                .filter(|group| group.creates)
                .map(|group| (self.group_output(Some(&group.handle.id())), group.handle.clone()))
                .collect(),
        }
    }

    /// No window counts as active while a panel takes the keyboard. The one before it is still the
    /// one in use, until it goes or its workspace does.
    fn remember(&mut self) {
        let front: Vec<ObjectId> =
            self.spaces.iter().filter(|space| space.state.contains(workspace::State::Active)).map(|space| space.handle.id()).collect();

        if let Some(top) = self.tops.iter().find(|top| top.focused) {
            self.last = Some(Last { window: top.handle.id(), front });
        } else if self.last.as_ref().is_some_and(|last| front.is_empty() || last.front != front) {
            self.last = None;
        }
    }

    fn tell(&self) {
        let windows: Vec<Top> = self
            .tops
            .iter()
            .filter(|top| top.ready)
            .map(|top| Top {
                id: number(&top.handle).to_string(),
                app: top.app.clone(),
                title: top.title.clone(),
                output: top.outputs.first().map(|output| self.monitor_name(output)).unwrap_or_default(),
                focused: self.last.as_ref().is_some_and(|last| last.window == top.handle.id()),
            })
            .collect();

        let monitors: Vec<_> =
            self.monitors.iter().map(|monitor| (monitor.name.clone(), (f64::from(monitor.at.0), f64::from(monitor.at.1)))).collect();

        let spaces = self.arranged(windows.iter().find(|window| window.focused).map(|window| window.output.as_str()));

        go_to_wanted(&spaces);

        let known = Toplevels::read();
        let same = known.windows == windows && known.spaces == spaces && known.monitors == monitors;

        drop(known);

        if !same {
            {
                let mut toplevels = Toplevels::write();

                toplevels.windows = windows;
                toplevels.spaces = spaces;
                toplevels.monitors = monitors;
            }

            Windows::refresh();
        }
    }

    /// The workspaces in their order, numbered on each monitor.
    fn arranged(&self, busy: Option<&str>) -> Vec<Space> {
        let mut drafts: Vec<(String, &SpaceDraft)> = self
            .spaces
            .iter()
            // hidden ones are no places to go to
            .filter(|space| !space.state.contains(workspace::State::Hidden))
            .map(|space| (self.group_output(space.group.as_ref()), space))
            .collect();

        drafts.sort_by_key(|(output, space)| {
            (output.clone(), space.coordinates.clone(), space.name.parse::<u32>().unwrap_or(u32::MAX))
        });

        // the one that is worked on is where the window in use is, or else the one come to last
        let front = |(output, space): &&(String, &SpaceDraft)| {
            space.state.contains(workspace::State::Active) && busy.is_none_or(|busy| busy.is_empty() || busy == output)
        };

        let focused = drafts.iter().filter(front).max_by_key(|(_, space)| space.since).map(|(_, space)| space.handle.id());

        let names: Vec<(&str, &str)> = drafts.iter().map(|(output, space)| (output.as_str(), space.name.as_str())).collect();

        drafts
            .iter()
            .zip(numbered(&names))
            .map(|((output, space), index)| {
                Space {
                    id: i64::from(number(&space.handle)),
                    index,
                    name: space.name.clone(),
                    output: output.clone(),
                    active: space.state.contains(workspace::State::Active),
                    focused: focused.as_ref() == Some(&space.handle.id()),
                    urgent: space.state.contains(workspace::State::Urgent),
                }
            })
            .collect()
    }
}

/// The numbers of workspaces, from their monitors and names. The ones without a number in their name
/// get those that are left.
fn numbered(names: &[(&str, &str)]) -> Vec<u32> {
    let own = |name: &str| name.parse::<u32>().ok();

    let mut taken: Vec<(&str, u32)> = names.iter().filter_map(|(output, name)| Some((*output, own(name)?))).collect();

    names
        .iter()
        .map(|&(output, name)| {
            own(name).unwrap_or_else(|| {
                let free = (1..).find(|index| !taken.contains(&(output, *index))).unwrap_or(1);

                taken.push((output, free));

                free
            })
        })
        .collect()
}

fn number(handle: &impl Proxy) -> u32 {
    handle.id().protocol_id()
}

/// Asks Jay for what the protocols leave out whenever something has changed.
fn look_closer() -> Sender<()> {
    let (sender, changes): (_, Receiver<()>) = channel();

    std::thread::spawn(move || {
        while changes.recv().is_ok() {
            // a lot of changes often come right after each other
            std::thread::sleep(Duration::from_millis(80));

            while changes.try_recv().is_ok() {}

            let known = ask_jay();

            let same = Toplevels::read().known == known;

            if !same {
                Toplevels::write().known = known;

                Windows::refresh();
            }
        }
    });

    sender
}

fn ask_jay() -> Vec<Known> {
    let mut known = Vec::new();

    // every line is a tree of its own
    for line in amane::output("jay --json tree query -r root").lines() {
        if let Ok(tree) = serde_json::from_str(line) {
            read_tree(&tree, "", "", &mut known);
        }
    }

    known
}

fn read_tree(node: &Value, output: &str, workspace: &str, known: &mut Vec<Known>) {
    let output = node["output"].as_str().unwrap_or(output);
    let workspace = node["workspace"].as_str().unwrap_or(workspace);

    if node["type"] == "xdg-toplevel" || node["type"] == "x-window" {
        let along = |side: &str| node["position"][side].as_f64().unwrap_or(0.0) as f32;

        known.push(Known {
            app: text(if node["app_id"].is_string() { &node["app_id"] } else { &node["x_class"] }),
            title: text(&node["title"]),
            workspace: String::from(workspace),
            output: String::from(output),
            visible: node["visible"] == true,
            floating: node["floating"] == true,
            at: (along("x1"), along("y1")),
            size: (along("width"), along("height")),
        });
    }

    for child in node["children"].as_array().into_iter().flatten() {
        read_tree(child, output, workspace, known);
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Follower {
    fn event(
        follower: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == wl_output::WlOutput::interface().name => {
                follower.monitor(registry, name, version, queue);
            }
            wl_registry::Event::GlobalRemove { name } => {
                follower.monitors.retain(|monitor| {
                    let gone = monitor.global == name;

                    if gone {
                        if let Some(logical) = &monitor.logical {
                            logical.destroy();
                        }

                        if let Some(handle) = monitor.handle.as_ref().filter(|handle| handle.version() >= 3) {
                            handle.release();
                        }
                    }

                    !gone
                });

                follower.changed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for Follower {
    fn event(follower: &mut Self, output: &wl_output::WlOutput, event: wl_output::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(monitor) = follower.monitors.iter_mut().find(|monitor| monitor.handle.as_ref() == Some(output)) else {
            return;
        };

        match event {
            wl_output::Event::Name { name } => monitor.name = name,
            // what xdg-output says is closer to what programs see
            wl_output::Event::Geometry { x, y, .. } if monitor.logical.is_none() => monitor.at = (x, y),
            wl_output::Event::Done => follower.changed = true,
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, ObjectId> for Follower {
    fn event(follower: &mut Self, _: &ZxdgOutputV1, event: zxdg_output_v1::Event, output: &ObjectId, _: &Connection, _: &QueueHandle<Self>) {
        let Some(monitor) = follower.monitors.iter_mut().find(|monitor| monitor.handle.as_ref().is_some_and(|handle| handle.id() == *output))
        else {
            return;
        };

        if let zxdg_output_v1::Event::LogicalPosition { x, y } = event {
            monitor.at = (x, y);

            follower.changed = true;
        }
    }
}

impl Dispatch<Manager, ()> for Follower {
    fn event(follower: &mut Self, _: &Manager, event: manager::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            manager::Event::WorkspaceGroup { workspace_group } => {
                follower.groups.push(Group { handle: workspace_group, output: None, creates: false });
            }
            manager::Event::Workspace { workspace } => follower.spaces.push(SpaceDraft {
                handle: workspace,
                group: None,
                name: String::new(),
                coordinates: Vec::new(),
                state: workspace::State::empty(),
                since: 0,
            }),
            // everything up to here belongs together
            manager::Event::Done => follower.changed = true,
            manager::Event::Finished => follower.ended = true,
            _ => {}
        }
    }

    event_created_child!(Follower, Manager, [
        manager::EVT_WORKSPACE_GROUP_OPCODE => (GroupHandle, ()),
        manager::EVT_WORKSPACE_OPCODE => (SpaceHandle, ()),
    ]);
}

impl Dispatch<GroupHandle, ()> for Follower {
    fn event(follower: &mut Self, handle: &GroupHandle, event: group::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(place) = follower.groups.iter().position(|group| group.handle == *handle) else {
            return;
        };

        let group = &mut follower.groups[place];

        match event {
            group::Event::Capabilities { capabilities: WEnum::Value(can) } => {
                group.creates = can.contains(group::GroupCapabilities::CreateWorkspace);
            }
            group::Event::OutputEnter { output } => group.output = Some(output),
            group::Event::OutputLeave { output } if group.output.as_ref() == Some(&output) => group.output = None,
            group::Event::WorkspaceEnter { workspace } => {
                if let Some(space) = follower.spaces.iter_mut().find(|space| space.handle == workspace) {
                    space.group = Some(handle.id());
                }
            }
            group::Event::WorkspaceLeave { workspace } => {
                let left = follower.spaces.iter_mut().find(|space| space.handle == workspace && space.group == Some(handle.id()));

                if let Some(space) = left {
                    space.group = None;
                }
            }
            group::Event::Removed => {
                follower.groups.remove(place);

                handle.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<SpaceHandle, ()> for Follower {
    fn event(follower: &mut Self, handle: &SpaceHandle, event: workspace::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(place) = follower.spaces.iter().position(|space| space.handle == *handle) else {
            return;
        };

        let space = &mut follower.spaces[place];

        match event {
            workspace::Event::Name { name } => space.name = name,
            workspace::Event::Coordinates { coordinates } => {
                space.coordinates = coordinates.chunks_exact(4).map(|bytes| u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])).collect();
            }
            workspace::Event::State { state: WEnum::Value(state) } => {
                let active = workspace::State::Active;

                if state.contains(active) && !space.state.contains(active) {
                    follower.turns += 1;

                    space.since = follower.turns;
                }

                space.state = state;
            }
            workspace::Event::Removed => {
                follower.spaces.remove(place);

                handle.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<TopManager, ()> for Follower {
    fn event(follower: &mut Self, _: &TopManager, event: toplevels::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        if let toplevels::Event::Toplevel { toplevel } = event {
            follower.tops.push(TopDraft {
                handle: toplevel,
                app: String::new(),
                title: String::new(),
                outputs: Vec::new(),
                focused: false,
                ready: false,
            });
        }
    }

    event_created_child!(Follower, TopManager, [
        toplevels::EVT_TOPLEVEL_OPCODE => (TopHandle, ()),
    ]);
}

impl Dispatch<TopHandle, ()> for Follower {
    fn event(follower: &mut Self, handle: &TopHandle, event: toplevel::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(place) = follower.tops.iter().position(|top| top.handle == *handle) else {
            return;
        };

        let top = &mut follower.tops[place];

        match event {
            toplevel::Event::Title { title } => top.title = title,
            toplevel::Event::AppId { app_id } => top.app = app_id,
            toplevel::Event::OutputEnter { output } => top.outputs.push(output),
            toplevel::Event::OutputLeave { output } => top.outputs.retain(|known| *known != output),
            toplevel::Event::State { state } => {
                top.focused = state.chunks_exact(4).any(|bytes| bytes == (toplevel::State::Activated as u32).to_ne_bytes());
            }
            toplevel::Event::Done => {
                top.ready = true;

                follower.changed = true;
            }
            toplevel::Event::Closed => {
                follower.tops.remove(place);
                follower.changed = true;

                handle.destroy();
            }
            _ => {}
        }
    }
}

delegate_noop!(Follower: ignore wl_seat::WlSeat);
delegate_noop!(Follower: ignore ZxdgOutputManagerV1);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tree() -> Vec<Known> {
        let window = |title: &str, floating: bool| {
            json!({"type": "xdg-toplevel", "toplevel_id": "a", "app_id": "foot", "title": title, "workspace": "2", "visible": true,
                "floating": floating, "position": {"x1": 1930, "y1": 40, "x2": 2430, "y2": 440, "width": 500, "height": 400}})
        };

        let tree = json!({"type": "display", "children": [
            {"type": "output", "output": "HDMI-A-1", "children": [
                {"type": "workspace", "workspace": "2", "children": [
                    {"type": "container", "title": "H[foot]", "workspace": "2", "children": [window("one", false)]},
                    {"type": "float", "children": [window("two", true)]},
                    {"type": "x-window", "x_class": "steam", "title": "Game"},
                ]},
                {"type": "layer-surface"},
            ]},
        ]});

        let mut known = Vec::new();

        read_tree(&tree, "", "", &mut known);

        known
    }

    #[test]
    fn the_tree_of_jay_is_read() {
        let known = tree();

        assert_eq!(known.len(), 3);
        assert_eq!((known[0].output.as_str(), known[0].workspace.as_str(), known[0].at, known[0].size), ("HDMI-A-1", "2", (1930.0, 40.0), (500.0, 400.0)));
        assert_eq!((known[0].floating, known[1].floating), (false, true));
        assert_eq!((known[2].app.as_str(), known[2].workspace.as_str(), known[2].visible), ("steam", "2", false));
    }

    #[test]
    fn every_workspace_has_a_number_of_its_own() {
        let names = [("A", "web"), ("A", "1"), ("A", "3"), ("A", "mail"), ("A", "chat"), ("B", "web"), ("B", "2")];

        assert_eq!(numbered(&names), [2, 1, 3, 4, 5, 1, 2]);
    }

    #[test]
    fn windows_find_themselves_in_the_tree() {
        let top = |id: &str, title: &str| Top { id: String::from(id), app: String::from("foot"), title: String::from(title), ..Top::default() };

        let toplevels = Toplevels { windows: vec![top("5", "two"), top("6", "one"), top("7", "one")], known: tree(), ..Toplevels::default() };

        let found: Vec<bool> = toplevels.matched().iter().map(|(_, known)| known.is_some()).collect();

        // each is taken only once
        assert_eq!(found, [true, true, false]);
        assert!(toplevels.matched()[0].1.unwrap().floating);
    }
}
