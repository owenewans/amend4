//! Where the pointer is.
//!
//! Wayland only tells that to the window under it. A menu opens on a window as large as the screen,
//! and most compositors say at once where the pointer is on that. The others have to be asked.

use std::process::Command;

use serde_json::Value;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as Manager, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as Pointer,
};

use super::socket;
use super::windows::{Compositor, compositor};
use crate::config::Settings;
use crate::state::Panels;

/// Asks the compositor to tell the pointer's place on this monitor.
pub fn ask(output: &str) {
    if compositor() != Compositor::Hyprland {
        return nudge();
    }

    if let Some(point) = on_hyprland(output) {
        Panels::found(point);
    }
}

/// Moves the pointer by nothing, and a new window hears that the pointer is on it.
///
/// Sway never says so by itself. niri does, but not while it hides the pointer, as it can when
/// somebody types or the mouse rests: then no window has it until the mouse moves again.
pub fn nudge() {
    match compositor() {
        Compositor::Sway => drop(Command::new("swaymsg").args(["-q", "seat * cursor move 0 0"]).status()),
        // tells it whenever a window takes the keyboard
        Compositor::Hyprland => {}
        _ => drop(push()),
    }
}

/// A mouse of our own that is there for one push.
struct Mouse;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Mouse {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Mouse: Manager);
delegate_noop!(Mouse: Pointer);

/// Nothing where the compositor does not let programs have a mouse.
fn push() -> Option<()> {
    let wire = Connection::connect_to_env().ok()?;

    let (globals, mut queue) = registry_queue_init::<Mouse>(&wire).ok()?;
    let handle = queue.handle();

    let manager: Manager = globals.bind(&handle, 1..=2, ()).ok()?;

    let mouse = manager.create_virtual_pointer(None, &handle, ());

    mouse.motion(now(), 0.0, 0.0);
    mouse.frame();
    mouse.destroy();

    queue.roundtrip(&mut Mouse).ok().map(drop)
}

/// The time as input events have it: milliseconds of the clock that only goes on.
fn now() -> u32 {
    // SAFETY: it is made of numbers, and on some systems of spaces between them
    let mut time: libc::timespec = unsafe { std::mem::zeroed() };

    // only fails for a clock that is not there, and this one always is
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };

    (time.tv_sec as u64 * 1000 + time.tv_nsec as u64 / 1_000_000) as u32
}

fn on_hyprland(output: &str) -> Option<(f32, f32)> {
    place(&socket::hyprland("cursorpos"), &socket::hyprland("monitors"), output, Settings::read().config.scale)
}

/// The place on a monitor in the units of the shell, which has a scale of its own.
fn place(pointer: &Value, monitors: &Value, output: &str, scale: f32) -> Option<(f32, f32)> {
    let monitor = monitors.as_array()?.iter().find(|monitor| output.is_empty() || monitor["name"] == output)?;

    let along = |side: &str| Some((pointer[side].as_f64()? - monitor[side].as_f64()?) as f32 / scale.max(0.1));

    Some((along("x")?, along("y")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_is_found_on_its_monitor() {
        let monitors = serde_json::json!([{ "name": "DP-1", "x": 0, "y": 0 }, { "name": "HDMI-A-1", "x": 1920, "y": 120 }]);
        let pointer = serde_json::json!({ "x": 2220, "y": 420 });

        assert_eq!(place(&pointer, &monitors, "HDMI-A-1", 1.0), Some((300.0, 300.0)));
        assert_eq!(place(&pointer, &monitors, "HDMI-A-1", 1.5), Some((200.0, 200.0)));
        assert_eq!(place(&pointer, &monitors, "eDP-1", 1.0), None);
    }
}
