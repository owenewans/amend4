//! Data the views read. Slow work, like the network, always happens outside the locks.

pub mod calc;
pub mod capture;
pub mod clock;
pub mod devices;
pub mod emoji;
pub mod files;
pub mod processes;
pub mod stats;
pub mod timers;
pub mod todo;
pub mod toggles;
pub mod track;
pub mod tray;
pub mod visualizer;
pub mod wallpapers;
pub mod weather;
pub mod web;
pub mod windows;

use std::path::PathBuf;

use amane::Apps;

/// Whether a program is installed.
pub fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|folder| folder.join(program).is_file()))
}

/// Quotes text so the shell passes it on as one argument, whatever is in it.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The icon of the program a window belongs to.
pub fn app_icon(apps: &Apps, app_id: &str) -> Option<PathBuf> {
    find_app(apps, app_id).and_then(|app| app.icon_path().map(PathBuf::from))
}

/// What a program calls itself, for the id its windows carry.
fn app_name(apps: &Apps, app_id: &str) -> Option<String> {
    find_app(apps, app_id).map(|app| String::from(app.name()))
}

/// What to call a window: by its program, or by its title when it is one of ours.
pub fn window_name(apps: &Apps, app_id: &str, title: &str) -> String {
    // amane gives every window it opens its own id
    if app_id == "amane" {
        return String::from(title);
    }

    app_name(apps, app_id).unwrap_or_else(|| String::from(app_id))
}

fn find_app<'a>(apps: &'a Apps, app_id: &str) -> Option<&'a amane::DesktopApp> {
    let wanted = app_id.to_lowercase();

    if wanted.is_empty() {
        return None;
    }

    // com.example.Editor also answers to "editor"
    let short = wanted.rsplit('.').next().unwrap_or(&wanted);

    let program = |exec: &str| {
        let first = exec.split_whitespace().next().unwrap_or("");

        first.rsplit('/').next().unwrap_or("").to_lowercase()
    };

    let rank = |app: &amane::DesktopApp| {
        let icon = app.icon().unwrap_or("").to_lowercase();
        let name = app.name().to_lowercase();

        match () {
            () if icon == wanted => 5,
            () if program(app.exec()) == wanted => 4,
            () if name == wanted => 3,
            () if icon == short || program(app.exec()) == short => 2,
            () if name == short => 1,
            () => 0,
        }
    };

    apps.list()
        .iter()
        .filter(|app| app.icon_path().is_some())
        .map(|app| (rank(app), app))
        .filter(|(rank, _)| *rank > 0)
        // foot and "Foot Server" run the same program; the plain one has the shorter name
        .max_by_key(|(rank, app)| (*rank, std::cmp::Reverse(app.name().len())))
        .map(|(_, app)| app)
}

#[cfg(test)]
mod tests {
    #[test]
    fn quoting_survives_quotes() {
        assert_eq!(super::quote("it's $HOME"), r"'it'\''s $HOME'");
    }
}
