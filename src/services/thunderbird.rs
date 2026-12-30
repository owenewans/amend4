use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;

use crate::config::{Mode, write_atomically, write_privately};
use crate::paths;
use crate::theme::{Scheme, Theme};

const STYLE: &str = "amend4.css";
const IMPORT: &str = "@import url(\"amend4.css\");";
const SHEETS: [&str; 2] = ["userChrome.css", "userContent.css"];
const ALLOW: &str = "user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", true);";

pub fn export(scheme: &Scheme, mode: Mode) {
    let style = style(scheme, mode);

    each(|profile| put_in(profile, &style));
}

pub fn switch(on: bool, mode: Mode) {
    thread::spawn(move || if on { export(&Theme::colors(), mode) } else { each(take_out) });
}

fn each(act: impl Fn(&Path) -> io::Result<()>) {
    for profile in homes().iter().flat_map(|home| profiles(home)) {
        if let Err(error) = act(&profile) {
            eprintln!("amend4: could not change the theme in {}: {error}", profile.display());
        }
    }
}

fn homes() -> Vec<PathBuf> {
    let home = paths::home();

    let config = paths::folders("XDG_CONFIG_HOME", &home.join(".config").to_string_lossy());

    let flatpaks = ["org.mozilla.Thunderbird", "org.mozilla.thunderbird"].map(|id| home.join(".var/app").join(id));

    let boxed = flatpaks.iter().flat_map(|flatpak| [flatpak.join(".thunderbird"), flatpak.join("config/thunderbird")]);

    [home.join(".thunderbird")].into_iter().chain(config.into_iter().map(|folder| folder.join("thunderbird"))).chain(boxed).collect()
}

fn profiles(home: &Path) -> Vec<PathBuf> {
    let list = fs::read_to_string(home.join("profiles.ini")).unwrap_or_default();

    let mut found: Vec<PathBuf> = list
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Path="))
        .map(|path| home.join(path))
        .filter(|profile| profile.join("prefs.js").is_file())
        .collect();

    found.sort();
    found.dedup();

    found
}

fn put_in(profile: &Path, style: &str) -> io::Result<()> {
    let chrome = profile.join("chrome");

    save(&chrome.join(STYLE), style, write_atomically)?;

    for sheet in SHEETS {
        let known = read(&chrome.join(sheet))?;

        save(&chrome.join(sheet), &with_line(&known, IMPORT, true), write_atomically)?;
    }

    let settings = profile.join("user.js");

    save(&settings, &with_line(&read(&settings)?, ALLOW, false), write_privately)
}

fn take_out(profile: &Path) -> io::Result<()> {
    let chrome = profile.join("chrome");

    if !chrome.join(STYLE).is_file() {
        return Ok(());
    }

    fs::remove_file(chrome.join(STYLE))?;

    for (file, line) in [(chrome.join(SHEETS[0]), IMPORT), (chrome.join(SHEETS[1]), IMPORT), (profile.join("user.js"), ALLOW)] {
        let known = read(&file)?;
        let rest: String = known.split_inclusive('\n').filter(|known| known.trim() != line).collect();

        if rest == known {
            continue;
        }

        if rest.trim().is_empty() {
            fs::remove_file(&file)?;
        } else {
            save(&file, &rest, if line == ALLOW { write_privately } else { write_atomically })?;
        }
    }

    let _ = fs::remove_dir(&chrome);

    Ok(())
}

fn read(file: &Path) -> io::Result<String> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

fn save(file: &Path, text: &str, write: fn(&Path, &str) -> io::Result<()>) -> io::Result<()> {
    if file.exists() && read(file)? == text {
        return Ok(());
    }

    let target = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());

    write(&target, text)
}

fn with_line(text: &str, line: &str, first: bool) -> String {
    if text.lines().any(|known| known.trim() == line) {
        return String::from(text);
    }

    if first {
        return format!("{line}\n{text}");
    }

    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };

    format!("{text}{gap}{line}\n")
}

fn style(scheme: &Scheme, mode: Mode) -> String {
    let colors: String = scheme.named().into_iter().map(|(role, color)| format!("  --amend4-{}: {};\n", role.replace('_', "-"), color.hex())).collect();

    let look = if mode == Mode::Dark { "dark" } else { "light" };

    let pages = "@-moz-document regexp(\"(chrome|moz-extension):.*\"), regexp(\"about:(?!blank|srcdoc).*\")";
    let mails = "@-moz-document regexp(\"(imap|mailbox|s?news|(x-moz-)?ews)(-message)?:.*\"), regexp(\"about:blank\\\\?compose\")";

    let style = include_str!("thunderbird.css");

    format!("{pages} {{\n:root {{\n{colors}  color-scheme: {look} !important;\n}}\n}}\n\n{mails} {{\n:root {{\n{colors}}}\n}}\n\n{style}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_there_stays() {
        let home = std::env::temp_dir().join(format!("amend4-thunderbird-{}", std::process::id()));
        let (used, empty) = (home.join("a.default-release"), home.join("b.default"));

        fs::create_dir_all(used.join("chrome")).unwrap();
        fs::create_dir_all(&empty).unwrap();
        fs::write(home.join("profiles.ini"), "[Profile0]\nPath=a.default-release\n[Profile1]\nPath=b.default\n").unwrap();
        fs::write(used.join("prefs.js"), "").unwrap();
        fs::write(used.join("user.js"), "user_pref(\"mine\", 1);").unwrap();
        fs::write(used.join("chrome/userChrome.css"), "body { color: red; }\n").unwrap();

        let found = profiles(&home);

        put_in(&used, "one").unwrap();
        put_in(&used, "two").unwrap();

        let chrome = |name: &str| fs::read_to_string(used.join("chrome").join(name)).unwrap();

        let on = (chrome(STYLE), chrome(SHEETS[0]), chrome(SHEETS[1]), fs::read_to_string(used.join("user.js")).unwrap());

        take_out(&used).unwrap();

        let off = (chrome(SHEETS[0]), used.join("chrome").join(SHEETS[1]).exists(), fs::read_to_string(used.join("user.js")).unwrap());

        fs::remove_dir_all(&home).unwrap();

        assert_eq!(found, [used]);
        assert_eq!(on.0, "two");
        assert_eq!(on.1, format!("{IMPORT}\nbody {{ color: red; }}\n"));
        assert_eq!(on.2, format!("{IMPORT}\n"));
        assert_eq!(on.3, format!("user_pref(\"mine\", 1);\n{ALLOW}\n"));
        assert_eq!(off, (String::from("body { color: red; }\n"), false, String::from("user_pref(\"mine\", 1);\n")));
    }

    #[test]
    fn every_color_in_the_style_is_there() {
        let (scheme, _) = crate::theme::of_picture(Path::new("/nowhere"));

        let style = style(&scheme, Mode::Dark);

        assert_eq!(style.matches('{').count(), style.matches('}').count());

        for used in style.split("var(--amend4-").skip(1) {
            let name = used.split(')').next().unwrap();

            assert!(style.contains(&format!("  --amend4-{name}: #")), "there is no {name}");
        }
    }
}
