//! What the running shell can be asked to do, from a key bind or a terminal.

use amane::{App, Audio, Brightness, Lock, Notifications};

use crate::config::{self, Mode, Settings};
use crate::panels::{control, launcher, switcher};
use crate::plugins;
use crate::restart;
use crate::services::capture::{self, Shot};
use crate::services::{self, filling};
use crate::services::held::held;
use crate::services::locking::Locking;
use crate::services::memory::{Memory, Report};
use crate::services::player::Media;
use crate::services::timers::{Timers, parse};
use crate::services::todo::{Task, Todo};
use crate::services::{brightness, password, updates, wallpapers};
use crate::shell::{arrange, desktop};
use crate::state::{Panel, Panels, focused_output};
use crate::windows;

pub struct Command {
    pub name: &'static str,
    pub usage: &'static str,
    pub does: &'static str,
    run: fn(&[String]) -> String,
}

fn ok() -> String {
    String::from("ok")
}

fn first(words: &[String]) -> &str {
    words.first().map_or("", String::as_str)
}

pub fn toggle_mode() {
    Settings::change(|config| {
        config.theme.mode = if config.theme.mode == Mode::Dark { Mode::Light } else { Mode::Dark };
    });
}

/// "40", "+5" or "-5", worked out from where the level is now.
fn level(word: &str, now: u8) -> Option<u8> {
    let number: i32 = word.trim_start_matches('+').parse().ok()?;

    let relative = word.starts_with(['+', '-']);

    Some((if relative { i32::from(now) + number } else { number }).clamp(0, 100) as u8)
}

impl Command {
    pub fn run(&self, words: &[String]) -> String {
        (self.run)(words)
    }
}

pub const COMMANDS: &[Command] = &[
    Command {
        name: "toggle",
        usage: "toggle <panel>",
        does: "open or close launcher, clipboard, todo, control, notifications, media, calendar, weather, resources, power, windows or wallpapers",
        run: |words| match Panel::named(first(words)) {
            Some(panel) => {
                Panels::toggle(panel, &focused_output());

                ok()
            }
            None => {
                let names: Vec<&str> = Panel::ALL.iter().map(|(name, _)| *name).collect();

                format!("no such panel, try {}", names.join(", "))
            }
        },
    },
    Command {
        name: "close",
        usage: "close",
        does: "close the open panel",
        run: |_| {
            Panels::close();

            ok()
        },
    },
    Command {
        name: "launcher",
        usage: "launcher [text]",
        does: "open the launcher with text in it; \";\" or @clipboard is the clipboard, \":\" or @emoji emoji, \"~\" or @files files, \"/\" or @actions actions",
        run: |words| {
            Panels::show(Panel::Launcher, &focused_output());

            launcher::open_with(&words.join(" "));

            ok()
        },
    },
    Command {
        name: "control",
        usage: "control [wifi|bluetooth|sound]",
        does: "open the control center on a page",
        run: |words| {
            Panels::show(Panel::Control, &focused_output());

            match first(words) {
                "wifi" => control::go(control::Page::Wifi),
                "bluetooth" => control::go(control::Page::Bluetooth),
                "sound" => control::go(control::Page::Sound),
                _ => {}
            }

            ok()
        },
    },
    Command {
        name: "windows",
        usage: "windows next|previous|commit",
        does: "step through open windows, for Alt+Tab",
        run: |words| {
            let open = Panels::read().is_open(Panel::Windows);

            match (first(words), open) {
                ("commit", true) => switcher::commit(),
                ("commit", false) => {}
                ("previous", true) => switcher::step(-1),
                (_, true) => switcher::step(1),
                (_, false) => switcher::hold(),
            }

            ok()
        },
    },
    Command {
        name: "volume",
        usage: "volume [40|+5|-5|mute]",
        does: "print or set the volume",
        run: |words| {
            let now = held::<Audio>().volume();

            match (first(words), level(first(words), now)) {
                ("", _) => return now.to_string(),
                ("mute", _) => Audio::toggle_mute(),
                (_, Some(level)) => Audio::set_volume(level),
                (_, None) => return String::from("usage: volume [40|+5|-5|mute]"),
            }

            ok()
        },
    },
    Command {
        name: "brightness",
        usage: "brightness [40|+5|-5]",
        does: "print or set the brightness",
        run: |words| {
            let now = held::<Brightness>().percent();

            match (first(words), level(first(words), now)) {
                ("", _) => return now.to_string(),
                (_, Some(level)) => brightness::set(level),
                (_, None) => return String::from("usage: brightness [40|+5|-5]"),
            }

            ok()
        },
    },
    Command {
        name: "media",
        usage: "media play|next|previous",
        does: "control the player",
        run: |words| {
            match first(words) {
                "play" => Media::play_pause(),
                "next" => Media::next(),
                "previous" => Media::previous(),
                _ => return String::from("usage: media play|next|previous"),
            }

            ok()
        },
    },
    Command {
        name: "screenshot",
        usage: "screenshot [region|screen|edit|code]",
        does: "take a screenshot or read a QR code",
        run: |words| {
            let shot = match first(words) {
                "" | "region" => Shot::Region,
                "screen" => Shot::Screen,
                "edit" => Shot::Edit,
                "code" => Shot::Code,
                _ => return String::from("usage: screenshot [region|screen|edit|code]"),
            };

            capture::screenshot(shot);

            ok()
        },
    },
    Command {
        name: "record",
        usage: "record [region]",
        does: "start or stop recording the screen",
        run: |words| {
            capture::toggle_recording(first(words) == "region");

            ok()
        },
    },
    Command {
        name: "wallpaper",
        usage: "wallpaper <file>|random",
        does: "change the wallpaper",
        run: |words| {
            let path = std::path::PathBuf::from(words.join(" "));

            if first(words) == "random" {
                wallpapers::random();
            } else if path.is_absolute() && path.is_file() {
                wallpapers::choose(&path);
            } else {
                return String::from("usage: wallpaper <absolute path>|random");
            }

            ok()
        },
    },
    Command {
        name: "mode",
        usage: "mode [dark|light]",
        does: "switch between dark and light",
        run: |words| {
            match first(words) {
                "dark" => Settings::change(|config| config.theme.mode = Mode::Dark),
                "light" => Settings::change(|config| config.theme.mode = Mode::Light),
                _ => toggle_mode(),
            }

            ok()
        },
    },
    Command {
        name: "quiet",
        usage: "quiet [on|off]",
        does: "do not disturb",
        run: |words| {
            Settings::change(|config| {
                config.notifications.quiet = match first(words) {
                    "on" => true,
                    "off" => false,
                    _ => !config.notifications.quiet,
                };
            });

            ok()
        },
    },
    Command {
        name: "todo",
        usage: "todo [add <text>|done <number>]",
        does: "print the to-do list, add to it with a time in the text (\"tomorrow 9:00 call mum\"), or tick something off",
        run: |words| {
            match first(words) {
                "" => {
                    let today = chrono::Local::now().date_naive();

                    let line = |task: &Task| {
                        let due = task.due.map(|due| format!("  ({})", due.text(today))).unwrap_or_default();

                        format!("{} {}  {}{due}", if task.done { "x" } else { "-" }, task.id, task.text)
                    };

                    return Todo::read().sorted().into_iter().map(line).collect::<Vec<_>>().join("\n");
                }
                "add" if words.len() > 1 => Todo::add(&words[1..].join(" ")),
                "done" => match words.get(1).and_then(|number| number.parse().ok()) {
                    Some(id) if Todo::read().tasks.iter().any(|task| task.id == id) => Todo::toggle(id),
                    _ => return String::from("no such task"),
                },
                _ => return String::from("usage: todo [add <text>|done <number>]"),
            }

            ok()
        },
    },
    Command {
        name: "dismiss",
        usage: "dismiss",
        does: "dismiss every notification",
        run: |_| {
            Notifications::clear();

            ok()
        },
    },
    Command {
        name: "timer",
        usage: "timer <10m> [name]",
        does: "start a timer",
        run: |words| match parse(&words.join(" ")) {
            Some((time, label)) => {
                Timers::add(&label, time);

                ok()
            }
            None => String::from("usage: timer <10m> [name]"),
        },
    },
    Command {
        name: "widgets",
        usage: "widgets [edit|done]",
        does: "arrange the desktop widgets",
        run: |words| {
            let editing = desktop::Editing::read().active;

            desktop::set_editing(match first(words) {
                "edit" => true,
                "done" => false,
                _ => !editing,
            });

            ok()
        },
    },
    Command {
        name: "bar",
        usage: "bar [edit|done]",
        does: "arrange what is on the bar",
        run: |words| {
            let editing = arrange::active();

            arrange::set(match first(words) {
                "edit" => true,
                "done" => false,
                _ => !editing,
            });

            ok()
        },
    },
    Command {
        name: "plugin",
        usage: "plugin [reload | <name> <command> ...]",
        does: "list the plugins, load them again, or run a command of one",
        run: |words| match first(words) {
            "" => plugins::told(),
            "reload" if words.len() == 1 => {
                plugins::reload();

                ok()
            }
            name => plugins::command(name, &words[1..]),
        },
    },
    Command {
        name: "scale",
        usage: "scale [120|+10|-10]",
        does: "print or set how large everything is, in percent",
        run: |words| {
            let now = (config::scale() * 100.0).round();

            let word = first(words);

            if word.is_empty() {
                return now.to_string();
            }

            let Ok(number) = word.trim_start_matches('+').parse::<f32>() else {
                return String::from("usage: scale [120|+10|-10]");
            };

            config::set_scale(if word.starts_with(['+', '-']) { now + number } else { number } / 100.0);

            ok()
        },
    },
    Command {
        name: "settings",
        usage: "settings",
        does: "open the settings",
        run: |_| {
            windows::settings::open();

            ok()
        },
    },
    Command {
        name: "tools",
        usage: "tools",
        does: "open timers, to-do, units and QR codes",
        run: |_| {
            windows::tools::open();

            ok()
        },
    },
    Command {
        name: "tasks",
        usage: "tasks",
        does: "open the task manager",
        run: |_| {
            windows::tasks::open();

            ok()
        },
    },
    Command {
        name: "memory",
        usage: "memory [text]",
        does: "open the report about the last time the memory was full, or print it",
        run: |words| {
            if first(words) != "text" {
                windows::memory::open();

                return ok();
            }

            Memory::read().report.as_ref().map_or_else(|| String::from("the memory has never been full"), Report::text)
        },
    },
    Command {
        name: "passwords",
        usage: "passwords",
        does: "choose an entry of KeePassXC and type it into the window in front",
        run: |_| {
            filling::toggle();

            ok()
        },
    },
    Command {
        name: "files",
        usage: "files [folder]",
        does: "open Dolphin in the colors of the shell",
        run: |words| {
            if !services::has("dolphin") {
                return String::from("no such program: dolphin");
            }

            let folder = words.join(" ");

            services::start(&if folder.is_empty() { String::from("dolphin") } else { format!("dolphin -- {}", services::quote(&folder)) });

            ok()
        },
    },
    Command {
        name: "lock",
        usage: "lock [now|try]",
        does: "lock the screen, without moving anything, or only show what that looks like",
        run: |words| match words.first().map(String::as_str) {
            None => {
                password::lock();

                ok()
            }
            Some("now") => {
                std::thread::spawn(|| password::lock_now(false));

                ok()
            }
            Some("try") => {
                Locking::try_out();

                ok()
            }
            Some(other) => format!("usage: lock [now|try], not \"{other}\""),
        },
    },
    Command {
        name: "update",
        usage: "update",
        does: "get and install the newest version of the chosen branch",
        run: |_| {
            if updates::packaged() {
                return String::from("installed by a package manager, which updates it");
            }

            updates::update();
            windows::settings::open_at(windows::settings::Page::General);

            ok()
        },
    },
    Command {
        name: "restart",
        usage: "restart",
        does: "start the shell again, which after an update is the new version",
        run: |_| {
            restart::again();

            if Lock::active() {
                return String::from("the screen is locked, the shell starts again once it is unlocked");
            }

            ok()
        },
    },
    Command {
        name: "quit",
        usage: "quit",
        does: "stop the shell",
        run: |_| {
            if Lock::active() {
                return String::from("the screen is locked, and without the shell nobody could unlock it");
            }

            Settings::save();

            // the reply has to leave before the process does
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));

                crate::restart::end();
            });

            ok()
        },
    },
];

pub fn register(mut app: App) -> App {
    for command in COMMANDS {
        app = app.ipc(command.name, command.run);
    }

    app
}

pub fn help() -> String {
    let lines: Vec<String> =
        COMMANDS.iter().map(|command| format!("  {:<44} {}", command.usage, command.does)).collect();

    format!(
        "amend4 starts the shell. With a command it talks to the one that is running.\n\n{}\n  {:<44} {}\n  {:<44} {}\n  {:<44} {}",
        lines.join("\n"),
        "share",
        "asks for a monitor or a window and prints it, for a portal",
        "help",
        "this text",
        "--version",
        "the version",
    )
}

#[cfg(test)]
mod tests {
    use super::level;

    #[test]
    fn levels_are_absolute_or_relative() {
        assert_eq!(level("40", 10), Some(40));
        assert_eq!(level("+5", 98), Some(100));
        assert_eq!(level("-20", 10), Some(0));
        assert_eq!(level("loud", 10), None);
    }
}
