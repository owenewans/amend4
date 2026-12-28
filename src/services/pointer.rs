//! Where the pointer is.
//!
//! Wayland only tells that to the window under it. A menu opens on a window as large as the screen,
//! and niri says at once where the pointer is on that. The others have to be asked.

use std::process::Command;

use serde_json::Value;

use super::windows::{Compositor, compositor};
use crate::config::Settings;
use crate::state::Panels;

/// Asks the compositor to tell the pointer's place on this monitor.
pub fn ask(output: &str) {
    match compositor() {
        Compositor::Sway => nudge(),
        Compositor::Hyprland => {
            if let Some(point) = on_hyprland(output) {
                Panels::found(point);
            }
        }
        _ => {}
    }
}

/// Has Sway tell a new window that the pointer is on it. The others do that by themselves, or not
/// at all.
pub fn nudge() {
    if compositor() == Compositor::Sway {
        // a push of nothing makes it look which window is under the pointer now
        let _ = Command::new("swaymsg").args(["-q", "seat * cursor move 0 0"]).status();
    }
}

fn on_hyprland(output: &str) -> Option<(f32, f32)> {
    let ask = |what: &str| -> Option<Value> {
        let answer = Command::new("hyprctl").args(["-j", what]).output().ok()?;

        serde_json::from_slice(&answer.stdout).ok()
    };

    place(&ask("cursorpos")?, &ask("monitors")?, output, Settings::read().config.scale)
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
