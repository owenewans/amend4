use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;

use zbus::blocking::Connection;
use zbus::zvariant::Value;

use super::{dolphin, greet, iconset, windows};
use crate::config::{Settings, write_atomically};
use crate::paths;
use crate::theme::Scheme;

const THEME: &str = "QT_QPA_PLATFORMTHEME";
const SESSION: &str = "KDE_SESSION_VERSION";
const FOLDERS: &str = "XDG_CONFIG_DIRS";
const USUAL: &str = "/etc/xdg";

type Variables = [(&'static str, String); 3];

fn folder() -> PathBuf {
    paths::state("theme").join("qt6")
}

pub fn is_on() -> bool {
    Settings::read().config.theme.qt && !greet::active()
}

pub fn export(scheme: &Scheme, icons: Option<&str>) {
    let path = folder().join("kdeglobals");

    if let Err(error) = write_atomically(&path, &settings(scheme, icons.unwrap_or_else(|| iconset::usual(scheme)))) {
        eprintln!("amend4: could not write {}: {error}", path.display());
    }

    if is_on() {
        thread::spawn(|| {
            if let Err(error) = tell() {
                eprintln!("amend4: open Qt programs keep their old colors: {error}");
            }
        });
    }
}

fn settings(scheme: &Scheme, icons: &str) -> String {
    format!(
        "{}\n[Icons]\nTheme={icons}\n\n[KDE]\nShowIconsOnPushButtons=false\nSingleClick=false\n\n[Toolbar style]\nToolButtonStyle=NoText\n",
        dolphin::colors(scheme, false)
    )
}

fn tell() -> zbus::Result<()> {
    let change = ("org.kde.kdeglobals.General", "ColorScheme", Value::from(dolphin::NAME));

    Connection::session()?.emit_signal(None::<&str>, "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings", "SettingChanged", &change)
}

pub fn dress(command: &mut Command) {
    let is_inherited = env::var(FOLDERS).is_ok_and(|folders| has(&folders, &folder()));

    if is_on() || is_inherited {
        command.envs(ours());
    }
}

fn has(folders: &str, folder: &Path) -> bool {
    folders.split(':').any(|other| Path::new(other) == folder)
}

fn ours() -> Variables {
    let known = |name: &str| env::var(name).unwrap_or_default();

    variables(is_on(), &folder(), [&known(THEME), &known(SESSION), &known(FOLDERS)])
}

fn variables(on: bool, folder: &Path, [theme, session, folders]: [&str; 3]) -> Variables {
    let others: Vec<&str> = folders.split(':').filter(|other| !other.is_empty() && Path::new(other) != folder).collect();

    let was_ours = has(folders, folder);

    let others = if others.is_empty() { String::from(USUAL) } else { others.join(":") };

    if on {
        return [(THEME, String::from("kde")), (SESSION, String::from("6")), (FOLDERS, format!("{}:{others}", folder.display()))];
    }

    let before = |known: &str| String::from(if was_ours { "" } else { known });

    [(THEME, before(theme)), (SESSION, before(session)), (FOLDERS, others)]
}

pub fn serve() {
    static TOLD: Mutex<bool> = Mutex::new(false);

    let follow = || {
        let on = is_on();

        let mut told = TOLD.lock().unwrap_or_else(|error| error.into_inner());

        if *told != on {
            *told = on;

            for (name, value) in ours() {
                windows::set_variable(name, &value);
            }
        }
    };

    follow();

    thread::spawn(move || {
        let news = amane::Watch::new([std::any::TypeId::of::<Settings>()]);

        loop {
            news.wait(None);

            follow();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = "/state/qt6";

    fn values(on: bool, known: [&str; 3]) -> [String; 3] {
        variables(on, Path::new(FOLDER), known).map(|(_, value)| value)
    }

    #[test]
    fn our_folder_comes_first_and_only_once() {
        assert_eq!(values(true, ["", "", ""]), ["kde", "6", "/state/qt6:/etc/xdg"]);
        assert_eq!(values(true, ["kde", "6", "/state/qt6:/a:/etc/xdg"]), ["kde", "6", "/state/qt6:/a:/etc/xdg"]);
    }

    #[test]
    fn what_was_there_comes_back() {
        assert_eq!(values(false, ["qt6ct", "", "/a"]), ["qt6ct", "", "/a"]);
        assert_eq!(values(false, ["kde", "6", "/state/qt6:/etc/xdg"]), ["", "", "/etc/xdg"]);
    }

    #[test]
    fn qt_can_read_every_color() {
        let text = settings(&crate::theme::ready_made(crate::theme::SCHEMES[0].0, crate::config::Mode::Dark).unwrap(), "breeze-dark");

        let colors: Vec<&str> = text.lines().filter_map(|line| line.split_once('=')).filter(|(key, _)| key.contains("ground")).map(|(_, value)| value).collect();

        assert!(colors.len() > 60 && colors.iter().all(|color| color.split(',').filter(|part| part.parse::<u8>().is_ok()).count() == 3 && color.matches(',').count() == 2));
    }
}
