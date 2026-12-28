//! The keyboard layouts, and which of them is in use.

use amane::Service;

use super::windows::{Compositor, ask, compositor, hyprland_events};
use crate::services::held::shared;

#[derive(Default, Clone, PartialEq)]
pub struct Layout {
    names: Vec<String>,
    current: usize,
}

shared!(Layout);

impl Service for Layout {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        Self::refresh();

        match compositor() {
            Compositor::Niri => {
                for event in amane::lines("niri msg -j event-stream") {
                    if event.starts_with("{\"KeyboardLayout") {
                        Self::refresh();
                    }
                }
            }
            Compositor::Sway => {
                for _ in amane::lines("swaymsg -t subscribe -m '[\"input\"]'") {
                    Self::refresh();
                }
            }
            Compositor::Hyprland => {
                for event in hyprland_events() {
                    if event.starts_with("activelayout>>") {
                        Self::refresh();
                    }
                }
            }
            // Jay only tells it along with every key that is pressed
            Compositor::Mango | Compositor::Jay | Compositor::Unknown => return,
        }

        panic!("the compositor's event stream ended");
    }
}

impl Layout {
    fn refresh() {
        let fresh = read();

        if *Self::read() != fresh {
            *Self::write() = fresh;
        }
    }

    /// What the layout in use is called, unless there is only one.
    pub fn name(&self) -> Option<&str> {
        if self.names.len() < 2 { None } else { self.names.get(self.current).map(String::as_str) }
    }

    pub fn next() {
        match compositor() {
            Compositor::Niri => amane::spawn("niri msg action switch-layout next"),
            Compositor::Sway => amane::spawn("swaymsg input type:keyboard xkb_switch_layout next"),
            Compositor::Hyprland => amane::spawn("hyprctl switchxkblayout current next"),
            Compositor::Mango | Compositor::Jay | Compositor::Unknown => {}
        }
    }
}

fn read() -> Layout {
    let words = |list: &serde_json::Value| -> Vec<String> {
        list.as_array().into_iter().flatten().filter_map(|name| name.as_str().map(String::from)).collect()
    };

    let number = |value: &serde_json::Value| value.as_u64().unwrap_or(0) as usize;

    match compositor() {
        Compositor::Niri => {
            let answer = ask("niri msg -j keyboard-layouts");

            Layout { names: words(&answer["names"]), current: number(&answer["current_idx"]) }
        }
        Compositor::Sway => {
            let answer = ask("swaymsg -r -t get_inputs");

            // buttons on the case count as keyboards too, the real one has the most layouts
            let keyboard = answer
                .as_array()
                .into_iter()
                .flatten()
                .max_by_key(|input| input["xkb_layout_names"].as_array().map_or(0, Vec::len))
                .cloned()
                .unwrap_or_default();

            Layout { names: words(&keyboard["xkb_layout_names"]), current: number(&keyboard["xkb_active_layout_index"]) }
        }
        Compositor::Hyprland => {
            let answer = ask("hyprctl devices -j");
            let keyboards = answer["keyboards"].as_array().cloned().unwrap_or_default();

            let Some(keyboard) = keyboards.iter().find(|keyboard| keyboard["main"] == true).or(keyboards.first()) else {
                return Layout::default();
            };

            // it only tells the full name of the one in use, the others are known by their codes
            let mut names: Vec<String> = keyboard["layout"].as_str().unwrap_or("").split(',').map(String::from).collect();

            let current = number(&keyboard["active_layout_index"]).min(names.len() - 1);

            if let Some(name) = keyboard["active_keymap"].as_str() {
                names[current] = String::from(name);
            }

            Layout { names, current }
        }
        Compositor::Mango | Compositor::Jay | Compositor::Unknown => Layout::default(),
    }
}

/// Two letters for a layout, from what xkb calls it: "English (US)" is EN.
pub fn short(name: &str) -> String {
    const KNOWN: [(&str, &str); 14] = [
        ("Belarusian", "BY"),
        ("Chinese", "CN"),
        ("Czech", "CZ"),
        ("Danish", "DK"),
        ("Dutch", "NL"),
        ("Georgian", "GE"),
        ("German", "DE"),
        ("Greek", "GR"),
        ("Kazakh", "KZ"),
        ("Polish", "PL"),
        ("Portuguese", "PT"),
        ("Spanish", "ES"),
        ("Swedish", "SE"),
        ("Ukrainian", "UA"),
    ];

    KNOWN
        .iter()
        .find(|(known, _)| name.starts_with(known))
        .map_or_else(|| name.chars().take(2).flat_map(char::to_uppercase).collect(), |(_, code)| String::from(*code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_have_two_letters() {
        assert_eq!(["English (US)", "Russian", "German (no dead keys)", "us"].map(short), ["EN", "RU", "DE", "US"]);
    }

    #[test]
    fn one_layout_needs_no_sign() {
        assert_eq!(Layout { names: vec![String::from("Russian")], current: 0 }.name(), None);
    }
}
