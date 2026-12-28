//! Data the views read. Slow work, like the network, always happens outside the locks.

pub mod calc;
pub mod capture;
pub mod clipboard;
pub mod clock;
pub mod devices;
pub mod emoji;
pub mod files;
pub mod held;
pub mod frames;
pub mod layout;
pub mod marks;
pub mod movie;
pub mod notify;
pub mod places;
pub mod player;
pub mod pointer;
pub mod processes;
pub mod scenery;
pub mod snapshots;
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

use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::{Apps, Bus, DesktopApp, arguments};

use crate::paths;

/// Distributions without systemd run elogind, which has the same tools under other names.
fn has_systemd() -> bool {
    std::path::Path::new("/run/systemd/system").is_dir()
}

/// The command that suspends, reboots or powers off the machine.
pub fn power_command(verb: &str) -> String {
    let program = if has_systemd() { "systemctl" } else { "loginctl" };

    format!("{program} {verb}")
}

/// The program that keeps the machine from going idle for as long as it runs.
pub fn inhibitor() -> &'static str {
    if has_systemd() { "systemd-inhibit" } else { "elogind-inhibit" }
}

/// Whether a program is installed.
pub fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|folder| folder.join(program).is_file()))
}

/// Quotes text so the shell passes it on as one argument, whatever is in it.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The icon of a program.
///
/// Amane only looks into folders with a list of what is in them. Flatpak has none where
/// gtk-update-icon-cache is not installed, so its icons are looked for by their names.
pub fn icon_of(app: &DesktopApp) -> Option<PathBuf> {
    const AGAIN: Duration = Duration::from_secs(60);

    type Known = HashMap<String, (Option<PathBuf>, Instant)>;

    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);

    if let Some(path) = app.icon_path() {
        return Some(path.to_path_buf());
    }

    let name = app.icon()?;

    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);

    if let Some((path, since)) = known.get(name)
        && (path.is_some() || since.elapsed() < AGAIN)
    {
        return path.clone();
    }

    let sizes = ["scalable", "512x512", "256x256", "128x128", "64x64", "48x48"];

    let found = paths::flatpaks()
        .iter()
        .flat_map(|folder| sizes.map(|size| folder.join("icons/hicolor").join(size).join("apps")))
        .flat_map(|folder| ["svg", "png"].map(|kind| folder.join(format!("{name}.{kind}"))))
        .find(|path| path.is_file());

    known.insert(String::from(name), (found.clone(), Instant::now()));

    found
}

/// The icon of the program a window belongs to.
pub fn app_icon(apps: &Apps, app_id: &str) -> Option<PathBuf> {
    find_app(apps, app_id).and_then(icon_of)
}

/// What a program calls itself, for the id its windows carry.
pub fn app_name(apps: &Apps, app_id: &str) -> Option<String> {
    find_app(apps, app_id).map(|app| String::from(app.name()))
}

/// The windows of the shell itself: an id for each, its symbol, and what it is called.
const OWN: [(&str, &str, &str, &str); 3] = [
    ("amend4-settings", crate::ui::icons::SETTINGS, "Settings", "Настройки"),
    ("amend4-tasks", crate::ui::icons::MONITORING, "Task manager", "Диспетчер задач"),
    ("amend4-tools", crate::ui::icons::CONSTRUCTION, "Tools", "Инструменты"),
];

/// Amane gives every window it opens its own id, and the title tells which one it is.
pub fn own_id(app_id: String, title: &str) -> String {
    match OWN.iter().find(|(_, _, english, russian)| app_id == "amane" && (title == *english || title == *russian)) {
        Some((id, ..)) => String::from(*id),
        None => app_id,
    }
}

/// The symbol of a window of ours.
pub fn own_symbol(app_id: &str) -> Option<&'static str> {
    OWN.iter().find(|(id, ..)| *id == app_id).map(|(_, symbol, ..)| *symbol)
}

/// What to call a window: by its program, or by its title when it is one of ours.
pub fn window_name(apps: &Apps, app_id: &str, title: &str) -> String {
    if let Some((_, _, english, russian)) = OWN.iter().find(|(id, ..)| *id == app_id) {
        return String::from(crate::i18n::t(english, russian));
    }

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
        .filter(|app| icon_of(app).is_some())
        .map(|app| (rank(app), app))
        .filter(|(rank, _)| *rank > 0)
        // foot and "Foot Server" run the same program; the plain one has the shorter name
        .max_by_key(|(rank, app)| (*rank, std::cmp::Reverse(app.name().len())))
        .map(|(_, app)| app)
}

/// Starts a program that lives on by itself. What it prints stays out of the terminal the shell was
/// started from, and Ctrl+C there ends the shell but not the program.
pub fn start(command: &str) {
    let mut shell = Command::new("sh");

    shell.arg("-c").arg(command).process_group(0);

    match shell.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        // one that has finished stays behind until somebody asks how it ended
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(error) => eprintln!("amend4: could not start {command}: {error}"),
    }
}

/// Tells programs what an object on the session bus can do. Some of them ask for that before
/// anything else, and hang until they hear it.
pub fn describe(path: &str, interface: &str, members: &str) {
    let questions = Bus::session().methods(path, "org.freedesktop.DBus.Introspectable");

    let answer = format!("<node>\n  <interface name=\"{interface}\">{members}\n  </interface>\n</node>");

    std::thread::spawn(move || {
        for question in questions {
            question.reply(&arguments![answer.as_str()]);
        }
    });
}

/// The notifications themselves are amane's, which does not say what they can do.
pub fn describe_notifications() {
    const MEMBERS: &str = r#"
    <method name="Notify">
      <arg name="app_name" type="s" direction="in"/>
      <arg name="replaces_id" type="u" direction="in"/>
      <arg name="app_icon" type="s" direction="in"/>
      <arg name="summary" type="s" direction="in"/>
      <arg name="body" type="s" direction="in"/>
      <arg name="actions" type="as" direction="in"/>
      <arg name="hints" type="a{sv}" direction="in"/>
      <arg name="expire_timeout" type="i" direction="in"/>
      <arg name="id" type="u" direction="out"/>
    </method>
    <method name="CloseNotification"><arg name="id" type="u" direction="in"/></method>
    <method name="GetCapabilities"><arg name="capabilities" type="as" direction="out"/></method>
    <method name="GetServerInformation">
      <arg name="name" type="s" direction="out"/>
      <arg name="vendor" type="s" direction="out"/>
      <arg name="version" type="s" direction="out"/>
      <arg name="spec_version" type="s" direction="out"/>
    </method>
    <signal name="NotificationClosed"><arg name="id" type="u"/><arg name="reason" type="u"/></signal>
    <signal name="ActionInvoked"><arg name="id" type="u"/><arg name="action_key" type="s"/></signal>"#;

    describe("/org/freedesktop/Notifications", "org.freedesktop.Notifications", MEMBERS);
}

#[cfg(test)]
mod tests {
    #[test]
    fn quoting_survives_quotes() {
        assert_eq!(super::quote("it's $HOME"), r"'it'\''s $HOME'");
    }
}
