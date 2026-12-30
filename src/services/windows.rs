//! Open windows, from whichever compositor is running.

use std::env;
use std::time::{Duration, Instant};

use amane::Service;
use serde_json::{Value, json};

use super::casts::Casts;
use super::socket::Sway;
use super::toplevels::{self, Toplevels};
use super::{own_id, quote, session, socket};
use crate::services::held::shared;

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Window {
    pub id: String,
    pub app: String,
    pub title: String,
    pub workspace: String,
    pub focused: bool,
}

#[derive(Default)]
pub struct Windows {
    /// The most recently focused comes first.
    pub list: Vec<Window>,
    /// When one last opened, closed, changed its workspace or got the focus.
    moved: Option<Instant>,
}

/// Compositors slide windows into place, and say at once where they are going to be.
const SLIDES: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Compositor {
    Niri,
    Hyprland,
    Sway,
    Mango,
    Jay,
    /// Only the protocols that every compositor may speak are left for it.
    Unknown,
}

pub fn compositor() -> Compositor {
    let set = |name: &str| env::var_os(name).is_some();

    match () {
        () if set("NIRI_SOCKET") => Compositor::Niri,
        () if set("HYPRLAND_INSTANCE_SIGNATURE") => Compositor::Hyprland,
        () if set("SWAYSOCK") => Compositor::Sway,
        () if set("MANGO_INSTANCE_SIGNATURE") => Compositor::Mango,
        () if is_jay() => Compositor::Jay,
        () => Compositor::Unknown,
    }
}

/// Jay has no variable for its own socket, only the names everybody uses.
fn is_jay() -> bool {
    let says = |name: &str| env::var(name).is_ok_and(|value| value.split(':').any(|part| part.eq_ignore_ascii_case("jay")));

    let trusted = env::var("WAYLAND_DISPLAY").is_ok_and(|display| display.ends_with(TRUSTED));

    trusted || says("XDG_CURRENT_DESKTOP") || says("XDG_SESSION_DESKTOP")
}

/// What the socket ends with that Jay only gives to programs it trusts.
pub const TRUSTED: &str = ".jay";

shared!(Windows);

impl Service for Windows {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        Self::refresh();

        match compositor() {
            Compositor::Niri => {
                let mut windows = Vec::new();

                for event in socket::niri_events() {
                    // what is in the event is all there is to know, nobody has to be asked
                    if event.starts_with("{\"Window")
                        && let Ok(event) = serde_json::from_str(&event)
                        && after(&mut windows, &event)
                    {
                        Self::found(windows.clone());
                    }

                    Casts::hear(&event);
                }
            }
            Compositor::Sway => {
                for () in socket::sway_events("[\"window\", \"workspace\"]") {
                    Self::refresh();
                }
            }
            Compositor::Hyprland => {
                amane::output(&still_layers());

                for event in socket::hyprland_events() {
                    let name = event.split(">>").next().unwrap_or("");

                    // it forgets what it was told whenever its file is read again
                    if name == "configreloaded" {
                        amane::output(&still_layers());
                    }

                    if matches!(name, "openwindow" | "closewindow" | "activewindowv2" | "windowtitlev2" | "movewindowv2") {
                        Self::refresh();
                    }
                }
            }
            // whoever follows the protocols refreshes these too
            Compositor::Mango | Compositor::Jay | Compositor::Unknown => {
                drop(Toplevels::read());

                return;
            }
        }

        panic!("the compositor's event stream ended");
    }
}

impl Windows {
    pub fn focused(&self) -> Option<&Window> {
        self.list.iter().find(|window| window.focused)
    }

    pub fn refresh() {
        Self::found(read_windows());
    }

    fn found(mut fresh: Vec<Window>) {
        for window in &mut fresh {
            window.app = own_id(std::mem::take(&mut window.app), &window.title);
        }

        let known = Self::read().list.clone();

        // keeps the order they were used in: the focused one moves to the front
        fresh.sort_by_key(|window| {
            let place = known.iter().position(|old| old.id == window.id).unwrap_or(known.len());

            (!window.focused, place)
        });

        if fresh != known {
            let stands = |list: &[Window]| -> Vec<_> {
                list.iter().map(|window| (window.id.clone(), window.workspace.clone(), window.focused)).collect()
            };

            let moved = stands(&fresh) != stands(&known);

            let mut windows = Self::write();

            windows.list = fresh;

            if moved {
                windows.moved = Some(Instant::now());
            }
        }
    }

    /// For how long all of them have been where they are.
    pub fn rests(&self) -> Duration {
        self.moved.map_or(Duration::MAX, |moved| moved.elapsed())
    }

    /// Whether what was on the screen at that time is where the compositor says it is now.
    pub fn stood_still(&self, then: Instant) -> bool {
        self.moved.is_none_or(|moved| moved + SLIDES <= then)
    }
}

/// Whether the compositor says which windows there are.
pub fn are_listed() -> bool {
    match compositor() {
        Compositor::Niri | Compositor::Hyprland | Compositor::Sway => true,
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => Toplevels::read().lists,
    }
}

/// Where a monitor begins among all of them, for programs that count from the first one.
pub fn origin(output: &str) -> (f64, f64) {
    let place = |of: &Value| (of["x"].as_f64().unwrap_or(0.0), of["y"].as_f64().unwrap_or(0.0));

    let listed = |answer: &Value| answer.as_array().into_iter().flatten().find(|known| known["name"] == output).cloned().unwrap_or_default();

    match compositor() {
        Compositor::Niri => place(&socket::niri("Outputs")[output]["logical"]),
        Compositor::Sway => place(&listed(&socket::sway(Sway::Outputs))["rect"]),
        Compositor::Hyprland => place(&listed(&socket::hyprland("monitors"))),
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => {
            Toplevels::read().monitors.iter().find(|(name, _)| name == output).map(|(_, at)| *at).unwrap_or_default()
        }
    }
}

fn read_windows() -> Vec<Window> {
    match compositor() {
        Compositor::Niri => parse_niri(&socket::niri("Windows")),
        Compositor::Hyprland => parse_hyprland(&socket::hyprland("clients")),
        Compositor::Sway => {
            let mut windows = Vec::new();

            parse_sway(&socket::sway(Sway::Tree), "", &mut windows);

            windows
        }
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => {
            let toplevels = Toplevels::read();

            let windows = toplevels.matched().into_iter().map(|(window, known)| Window {
                id: window.id.clone(),
                app: window.app.clone(),
                title: window.title.clone(),
                workspace: known.map(|known| known.workspace.clone()).unwrap_or_default(),
                focused: window.focused,
            });

            windows.collect()
        }
    }
}

pub fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn parse_niri(answer: &Value) -> Vec<Window> {
    answer.as_array().into_iter().flatten().map(niri_window).collect()
}

fn niri_window(window: &Value) -> Window {
    Window {
        id: text(&window["id"]),
        app: text(&window["app_id"]),
        title: text(&window["title"]),
        workspace: text(&window["workspace_id"]),
        focused: window["is_focused"] == true,
    }
}

/// Brings the windows of niri up to date with an event, and says whether it was about them.
fn after(windows: &mut Vec<Window>, event: &Value) -> bool {
    let Some((name, about)) = event.as_object().and_then(|event| event.iter().next()) else {
        return false;
    };

    match name.as_str() {
        "WindowsChanged" => *windows = parse_niri(&about["windows"]),
        "WindowOpenedOrChanged" => {
            let window = niri_window(&about["window"]);

            // only one of them has the focus
            if window.focused {
                windows.iter_mut().for_each(|other| other.focused = false);
            }

            match windows.iter_mut().find(|known| known.id == window.id) {
                Some(known) => *known = window,
                None => windows.push(window),
            }
        }
        "WindowClosed" => {
            let id = text(&about["id"]);

            windows.retain(|window| window.id != id);
        }
        "WindowFocusChanged" => {
            let id = text(&about["id"]);

            windows.iter_mut().for_each(|window| window.focused = window.id == id);
        }
        _ => return false,
    }

    true
}

fn parse_hyprland(answer: &Value) -> Vec<Window> {
    answer
        .as_array()
        .into_iter()
        .flatten()
        .filter(|window| window["mapped"] != false)
        .map(|window| Window {
            id: text(&window["address"]),
            app: text(&window["class"]),
            title: text(&window["title"]),
            workspace: text(&window["workspace"]["id"]),
            // the focus history counts back from the focused window
            focused: window["focusHistoryID"] == 0,
        })
        .collect()
}

fn parse_sway(node: &Value, workspace: &str, windows: &mut Vec<Window>) {
    let name = text(&node["name"]);

    let workspace = if node["type"] == "workspace" { name.as_str() } else { workspace };

    if node["pid"].is_number() {
        let class = &node["window_properties"]["class"];

        windows.push(Window {
            id: text(&node["id"]),
            app: if node["app_id"].is_string() { text(&node["app_id"]) } else { text(class) },
            title: name.clone(),
            workspace: String::from(workspace),
            focused: node["focused"] == true,
        });
    }

    for kind in ["nodes", "floating_nodes"] {
        for child in node[kind].as_array().into_iter().flatten() {
            parse_sway(child, workspace, windows);
        }
    }
}

pub fn focus(id: &str) {
    focus_and(id, || {});
}

/// Goes to a window, and does something else as well: after that where the compositor says when it is
/// done, and before it anywhere else.
pub fn focus_and(id: &str, then: impl FnOnce() + Send + 'static) {
    let act = match compositor() {
        Compositor::Niri => {
            let action = json!({ "FocusWindow": { "id": id.parse::<u64>().unwrap_or_default() } });

            Box::new(move || socket::niri_do(&action)) as Box<dyn FnOnce() + Send>
        }
        Compositor::Sway => {
            let command = format!("[con_id={id}] focus");

            Box::new(move || socket::sway_do(&command))
        }
        // Hyprland gives no window the focus while a panel has the keyboard
        Compositor::Hyprland => {
            then();

            return hyprland(&format!("focuswindow address:{id}"), &format!("hl.dsp.focus({{ window = \"address:{id}\" }})"));
        }
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => {
            then();

            return toplevels::focus_window(id);
        }
    };

    std::thread::spawn(move || {
        act();
        then();
    });
}

/// Goes to a window of the shell itself that is open already, and says whether there is one.
pub fn raise(name: &str, app: &'static str) -> bool {
    if !amane::is_open(name) {
        return false;
    }

    // the compositor may have to be asked, and nothing waits for its answer
    std::thread::spawn(move || {
        let known = || Windows::read().list.iter().find(|window| window.app == app).map(|window| window.id.clone());

        let id = known().or_else(|| {
            Windows::refresh();

            known()
        });

        if let Some(id) = id {
            focus(&id);
        }
    });

    true
}

pub fn close(id: &str) {
    match compositor() {
        Compositor::Niri => amane::spawn(&format!("niri msg action close-window --id {}", quote(id))),
        Compositor::Hyprland => hyprland(&format!("closewindow address:{id}"), &format!("hl.dsp.window.close({{ window = \"address:{id}\" }})")),
        Compositor::Sway => amane::spawn(&format!("swaymsg {}", quote(&format!("[con_id={id}] kill")))),
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => toplevels::close_window(id),
    }
}

/// Since 0.56 Hyprland reads dispatchers as Lua when its config is Lua, and in the old form
/// otherwise. Only one of the two is ever accepted.
fn hyprland(old: &str, lua: &str) {
    amane::spawn(&hyprland_command(old, lua));
}

fn hyprland_command(old: &str, lua: &str) -> String {
    format!("[ \"$(hyprctl dispatch {old})\" = ok ] || hyprctl dispatch {}", quote(lua))
}

pub fn set_variable(name: &str, value: &str) {
    if compositor() == Compositor::Hyprland {
        amane::spawn(&variable_command(name, value));
    }
}

fn variable_command(name: &str, value: &str) -> String {
    let lua = format!("hl.env({}, {})", Value::from(name), Value::from(value));

    format!("[ \"$(hyprctl keyword env {})\" = ok ] || hyprctl eval {}", quote(&format!("{name},{value}")), quote(&lua))
}

/// Tells Hyprland to leave the windows of the shell alone. They move by themselves, and its own
/// animation on top of that makes them jump. Older and newer versions want it in other words.
fn still_layers() -> String {
    const WHICH: &str = "^amend4-.*$";

    let old = [format!("no_anim on, match:namespace {WHICH}"), format!("noanim, {WHICH}")]
        .map(|rule| format!("[ \"$(hyprctl keyword layerrule {})\" = ok ] || ", quote(&rule)))
        .concat();

    let lua = format!("hl.layer_rule({{ name = \"amend4\", match = {{ namespace = \"{WHICH}\" }}, no_anim = true }})");

    format!("{old}hyprctl eval {}", quote(&lua))
}

/// Ends the session, for the power menu.
pub fn log_out() {
    match compositor() {
        Compositor::Niri => amane::spawn("niri msg action quit --skip-confirmation"),
        Compositor::Hyprland => hyprland("exit", "hl.dsp.exit()"),
        Compositor::Sway => amane::spawn("swaymsg exit"),
        Compositor::Mango => {
            if !session::end_mango() {
                session::end_compositor();
            }
        }
        Compositor::Jay => amane::spawn("jay quit"),
        Compositor::Unknown => session::end_compositor(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyprland_is_asked_both_ways() {
        assert_eq!(
            hyprland_command("exit", "hl.dsp.exit()"),
            "[ \"$(hyprctl dispatch exit)\" = ok ] || hyprctl dispatch 'hl.dsp.exit()'"
        );
    }

    #[test]
    fn layers_of_the_shell_are_not_moved_by_hyprland() {
        let command = still_layers();

        assert!(command.starts_with("[ \"$(hyprctl keyword layerrule 'no_anim on, match:namespace ^amend4-.*$')\" = ok ] || "));
        assert!(command.ends_with("hyprctl eval 'hl.layer_rule({ name = \"amend4\", match = { namespace = \"^amend4-.*$\" }, no_anim = true })'"));
    }

    #[test]
    fn hyprland_gives_a_variable_to_what_it_starts() {
        assert_eq!(
            variable_command("A", "/it's:/b"),
            r#"[ "$(hyprctl keyword env 'A,/it'\''s:/b')" = ok ] || hyprctl eval 'hl.env("A", "/it'\''s:/b")'"#
        );
    }

    #[test]
    fn niri_windows_follow_its_events() {
        let window = |id: u32, title: &str, focused: bool| {
            json!({"id": id, "app_id": "foot", "title": title, "workspace_id": 1, "is_focused": focused})
        };

        let mut windows = Vec::new();

        let mut happens = |event: Value| after(&mut windows, &event).then(|| windows.clone());

        happens(json!({"WindowsChanged": {"windows": [window(1, "a", true)]}})).unwrap();

        let two = happens(json!({"WindowOpenedOrChanged": {"window": window(2, "b", true)}})).unwrap();

        assert_eq!((two[0].focused, two[1].focused), (false, true));

        let back = happens(json!({"WindowFocusChanged": {"id": 1}})).unwrap();

        assert_eq!((back[0].focused, back[1].focused), (true, false));

        let none = happens(json!({"WindowFocusChanged": {"id": null}})).unwrap();

        assert!(none.iter().all(|window| !window.focused));

        let renamed = happens(json!({"WindowOpenedOrChanged": {"window": window(1, "c", false)}})).unwrap();

        assert_eq!((renamed.len(), renamed[0].title.as_str()), (2, "c"));

        assert_eq!(happens(json!({"WindowClosed": {"id": 1}})).unwrap()[0].id, "2");
        assert_eq!(happens(json!({"WindowLayoutsChanged": {"changes": []}})), None);
    }

    #[test]
    fn sway_windows_know_their_workspace() {
        let tree = json!({"type": "root", "nodes": [{"type": "workspace", "name": "2", "nodes": [
            {"id": 7, "pid": 10, "name": "notes", "app_id": "foot", "focused": true},
        ], "floating_nodes": [
            {"id": 8, "pid": 11, "name": "Game", "app_id": null, "window_properties": {"class": "steam"}},
        ]}]});

        let mut windows = Vec::new();

        parse_sway(&tree, "", &mut windows);

        assert_eq!(windows.len(), 2);
        assert_eq!((windows[0].id.as_str(), windows[0].workspace.as_str(), windows[0].focused), ("7", "2", true));
        assert_eq!(windows[1].app, "steam");
    }

    #[test]
    fn hyprland_focus_comes_from_its_history() {
        let clients = json!([
            {"address": "0x1", "class": "a", "title": "A", "workspace": {"id": 1}, "focusHistoryID": 1, "mapped": true},
            {"address": "0x2", "class": "b", "title": "B", "workspace": {"id": 2}, "focusHistoryID": 0, "mapped": true},
        ]);

        let windows = parse_hyprland(&clients);

        assert_eq!((windows[0].focused, windows[1].focused), (false, true));
        assert_eq!(windows[1].workspace, "2");
    }
}
