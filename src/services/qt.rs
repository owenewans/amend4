use std::env;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;

use zbus::blocking::Connection;
use zbus::zvariant::Value;

use super::{dolphin, greet, iconset, sharing, windows};
use crate::config::{Settings, write_atomically};
use crate::paths;
use crate::theme::Scheme;

const THEME: &str = "QT_QPA_PLATFORMTHEME";
const SESSION: &str = "KDE_SESSION_VERSION";
const FOLDERS: &str = "XDG_CONFIG_DIRS";
const DESKTOP: &str = "XDG_CURRENT_DESKTOP";
const PORTAL: &str = "xdgdesktopportal";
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

pub fn dress(command: &mut Command, line: &str) {
    let is_inherited = env::var(FOLDERS).is_ok_and(|folders| has(&folders, &folder()));

    let ours = (is_on() || is_inherited).then(ours);

    let theme = ours.as_ref().map_or_else(|| env::var(THEME).unwrap_or_default(), |[(_, theme), ..]| theme.clone());

    if let Some(ours) = ours {
        command.envs(ours);
    }

    if sharing::files_lead_here() && matches!(theme.as_str(), "" | "kde") && uses_qt(line) {
        command.env(THEME, PORTAL);

        if theme == "kde" {
            command.env(DESKTOP, with_kde(&env::var(DESKTOP).unwrap_or_default()));
        }
    }
}

fn with_kde(desktop: &str) -> String {
    let others: Vec<&str> = desktop.split(':').filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("kde")).collect();

    if others.is_empty() { String::from(desktop) } else { format!("{}:kde", others.join(":")) }
}

fn uses_qt(line: &str) -> bool {
    let program = line.split_whitespace().map(|word| word.trim_matches(['"', '\''])).find(|word| !word.contains('=') && !matches!(*word, "env" | "exec"));

    let path = program.and_then(|program| if program.starts_with('/') { Some(PathBuf::from(program)) } else { super::find(program) });

    path.and_then(|path| libraries(&path)).is_some_and(|names| names.iter().any(|name| name.starts_with("libQt6Gui.") || name.starts_with("libQt6Widgets.")))
}

fn libraries(path: &Path) -> Option<Vec<String>> {
    const LOAD: u64 = 1;
    const DYNAMIC: u64 = 2;
    const NEEDED: u64 = 1;
    const STRINGS: u64 = 5;
    const LARGEST: u64 = 16 * 1024 * 1024;

    let file = File::open(path).ok()?;

    let read = |at: u64, count: u64| {
        let mut bytes = vec![0; usize::try_from(count.min(LARGEST)).ok()?];

        file.read_exact_at(&mut bytes, at).ok()?;

        Some(bytes)
    };

    let number = |bytes: &[u8], at: usize, long: usize| Some(bytes.get(at..at + long)?.iter().rev().fold(0u64, |number, byte| number << 8 | u64::from(*byte)));

    let head = read(0, 64)?;

    if !head.starts_with(&[0x7f, b'E', b'L', b'F', 2, 1]) {
        return None;
    }

    let (at, size, count) = (number(&head, 32, 8)?, number(&head, 54, 2)?, number(&head, 56, 2)?);

    let table = read(at, size * count)?;

    let parts: Vec<[u64; 4]> = table
        .chunks_exact(usize::try_from(size).ok().filter(|size| *size >= 56)?)
        .filter_map(|part| Some([number(part, 0, 4)?, number(part, 8, 8)?, number(part, 16, 8)?, number(part, 32, 8)?]))
        .collect();

    let [_, start, _, long] = *parts.iter().find(|[kind, ..]| *kind == DYNAMIC)?;

    let entries: Vec<(u64, u64)> = read(start, long)?.as_chunks::<16>().0.iter().filter_map(|entry| Some((number(entry, 0, 8)?, number(entry, 8, 8)?))).collect();

    let strings = entries.iter().find(|(kind, _)| *kind == STRINGS)?.1;

    let [_, offset, address, _] = *parts.iter().find(|[kind, _, address, long]| *kind == LOAD && (*address..address.saturating_add(*long)).contains(&strings))?;

    let name = |at: u64| {
        let mut bytes = vec![0; 256];
        let count = file.read_at(&mut bytes, strings - address + offset + at).ok()?;

        Some(String::from_utf8_lossy(bytes[..count].split(|byte| *byte == 0).next()?).into_owned())
    };

    Some(entries.iter().filter(|(kind, _)| *kind == NEEDED).filter_map(|(_, at)| name(*at)).collect())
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
    fn the_desktop_keeps_its_name() {
        assert_eq!(with_kde("Hyprland"), "Hyprland:kde");
        assert_eq!(with_kde("Hyprland:kde"), "Hyprland:kde");
        assert_eq!(with_kde("KDE"), "KDE");
        assert_eq!(with_kde(""), "");
    }

    #[test]
    fn the_libraries_of_a_program_are_found() {
        let names = libraries(&env::current_exe().unwrap()).unwrap();

        assert!(names.iter().any(|name| name.starts_with("libc.so")), "{names:?}");
        assert!(!uses_qt("env A=b sh -c true") && !uses_qt("no-such-program"));
        assert_eq!(libraries(Path::new("/etc/passwd")), None);
    }

    #[test]
    fn qt_can_read_every_color() {
        let text = settings(&crate::theme::ready_made(crate::theme::SCHEMES[0].0, crate::config::Mode::Dark).unwrap(), "breeze-dark");

        let colors: Vec<&str> = text.lines().filter_map(|line| line.split_once('=')).filter(|(key, _)| key.contains("ground")).map(|(_, value)| value).collect();

        assert!(colors.len() > 60 && colors.iter().all(|color| color.split(',').filter(|part| part.parse::<u8>().is_ok()).count() == 3 && color.matches(',').count() == 2));
    }
}
