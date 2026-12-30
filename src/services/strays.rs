//! Windows of programs that are in no menu: their names and icons, looked for in the background.

use std::collections::HashMap;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use amane::{Apps, Service};

use super::held::shared;
use super::{game_icon, short_id};

/// A program can be installed while its window is open already.
const AGAIN: Duration = Duration::from_secs(60);

#[derive(Clone, Default, PartialEq)]
pub struct Stray {
    pub name: Option<String>,
    pub icon: Option<PathBuf>,
}

/// What was found for the ids of windows, and when that was looked for.
#[derive(Default)]
pub struct Strays(HashMap<String, (Stray, Instant)>);

shared!(Strays);

impl Service for Strays {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// What is known about the window so far.
pub fn find(app_id: &str) -> Stray {
    if app_id.is_empty() {
        return Stray::default();
    }

    let known = Strays::read().0.get(app_id).cloned();

    if let Some((stray, since)) = &known
        && (stray.icon.is_some() || since.elapsed() < AGAIN)
    {
        return stray.clone();
    }

    let id = String::from(app_id);

    thread::spawn(move || {
        {
            let mut strays = Strays::write();

            // another window that is drawn right now asked for the same
            if strays.0.get(&id).is_some_and(|(_, since)| since.elapsed() < AGAIN) {
                strays.quiet();

                return;
            }

            strays.0.entry(id.clone()).or_insert_with(|| (Stray::default(), Instant::now())).1 = Instant::now();
            strays.quiet();
        }

        let found = look_for(&id);

        let mut strays = Strays::write();

        if strays.0.get(&id).is_some_and(|(stray, _)| *stray == found) {
            strays.quiet();
        }

        strays.0.insert(id, (found, Instant::now()));
    });

    known.map(|(stray, _)| stray).unwrap_or_default()
}

fn look_for(app_id: &str) -> Stray {
    let program = Apps::find(app_id);

    let icon = program.as_ref().and_then(|program| program.icon_path()).map(PathBuf::from).filter(|path| path.is_file());

    // many themes know a program that brings no file for menus by the id of its windows
    let icon = icon.or_else(|| names(app_id).iter().find_map(|name| Apps::find_icon(name)));

    Stray { name: program.map(|program| String::from(program.name())), icon }
}

/// The names an icon for this id may have, the closest first.
fn names(app_id: &str) -> Vec<String> {
    if let Some(icon) = game_icon(app_id) {
        return vec![icon, String::from("steam")];
    }

    let short = short_id(app_id);

    let mut names: Vec<String> = Vec::new();

    for name in [String::from(app_id), app_id.to_lowercase(), String::from(short), short.to_lowercase()] {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }

    names
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_icon_is_looked_for_by_the_id_and_by_its_end() {
        assert_eq!(super::names("org.example.Player"), ["org.example.Player", "org.example.player", "Player", "player"]);
        assert_eq!(super::names("foot"), ["foot"]);
        assert_eq!(super::names("steam_app_620"), ["steam_icon_620", "steam"]);
    }
}
