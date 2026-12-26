//! Screenshots, recordings, text and codes from the screen, with the usual Wayland programs.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use amane::Service;
use chrono::Local;

use crate::i18n::t;
use crate::paths;

use super::{has, quote};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shot {
    Region,
    Screen,
    Edit,
    Text,
    Code,
}

/// The recording in progress.
#[derive(Default)]
pub struct Recording {
    child: Option<Child>,
    started: Option<Instant>,
    file: PathBuf,
}

impl Service for Recording {
    fn new() -> Self {
        Self::default()
    }

    fn interval() -> Duration {
        Duration::from_secs(1)
    }

    fn update(&mut self) -> bool {
        let Some(child) = &mut self.child else {
            return false;
        };

        // the recorder can stop by itself, like when picking an area was cancelled
        if matches!(child.try_wait(), Ok(Some(_))) {
            self.child = None;
            self.started = None;
        }

        true
    }
}

impl Recording {
    pub fn active(&self) -> bool {
        self.child.is_some()
    }

    pub fn elapsed(&self) -> Duration {
        self.started.map_or(Duration::ZERO, |started| started.elapsed())
    }
}

/// Shows a message as a notification of our own.
pub fn tell(title: &str, body: &str) {
    amane::spawn(&format!("notify-send -a amend4 {} {}", quote(title), quote(body)));
}

fn missing(programs: &[&str]) -> bool {
    let absent: Vec<&str> = programs.iter().copied().filter(|program| !has(program)).collect();

    if absent.is_empty() {
        return false;
    }

    tell(t("Something is not installed", "Не хватает программ"), &absent.join(", "));

    true
}

fn stamp() -> String {
    Local::now().format("%Y-%m-%d %H-%M-%S").to_string()
}

pub fn screenshot(shot: Shot) {
    let needed: &[&str] = match shot {
        Shot::Region => &["grim", "slurp", "wl-copy"],
        Shot::Screen => &["grim", "wl-copy"],
        Shot::Edit => &["grim", "slurp", "satty"],
        Shot::Text => &["grim", "slurp", "tesseract", "wl-copy"],
        Shot::Code => &["grim", "slurp", "zbarimg", "wl-copy"],
    };

    if missing(needed) {
        return;
    }

    let folder = paths::home().join("Pictures/Screenshots");
    let file = folder.join(format!("{}.png", stamp()));

    let folder = quote(&folder.to_string_lossy());
    let path = quote(&file.to_string_lossy());

    let saved = quote(t("Screenshot copied", "Снимок скопирован"));
    let copied = quote(t("Text copied", "Текст скопирован"));
    let nothing = quote(t("Nothing recognised", "Ничего не распознано"));

    // a moment for the panel that asked to fade away
    let command = match shot {
        Shot::Region => format!(
            "area=$(slurp) && mkdir -p {folder} && grim -g \"$area\" {path} && wl-copy -t image/png < {path} && notify-send -a amend4 -i {path} {saved} {path}"
        ),
        Shot::Screen => format!(
            "sleep 0.4; mkdir -p {folder} && grim {path} && wl-copy -t image/png < {path} && notify-send -a amend4 -i {path} {saved} {path}"
        ),
        Shot::Edit => {
            format!("area=$(slurp) && mkdir -p {folder} && grim -g \"$area\" - | satty -f - -o {path} --copy-command wl-copy")
        }
        Shot::Text => format!(
            "area=$(slurp) && text=$(grim -g \"$area\" - | tesseract - - -l \"$(tesseract --list-langs | grep -xE 'eng|rus' | paste -sd+)\" 2>/dev/null) && [ -n \"$text\" ] && printf %s \"$text\" | wl-copy && notify-send -a amend4 {copied} \"$text\" || {{ [ -n \"$area\" ] && notify-send -a amend4 {nothing}; }}"
        ),
        Shot::Code => format!(
            "area=$(slurp) && text=$(grim -g \"$area\" - | zbarimg -q --raw -) && [ -n \"$text\" ] && printf %s \"$text\" | wl-copy && notify-send -a amend4 {copied} \"$text\" || {{ [ -n \"$area\" ] && notify-send -a amend4 {nothing}; }}"
        ),
    };

    amane::spawn(&command);
}

pub fn pick_color() {
    if missing(&["hyprpicker", "wl-copy"]) {
        return;
    }

    amane::spawn(&format!(
        "color=$(hyprpicker -a) && [ -n \"$color\" ] && notify-send -a amend4 {} \"$color\"",
        quote(t("Color copied", "Цвет скопирован"))
    ));
}

/// Starts recording the screen or an area, or stops the recording there is.
pub fn toggle_recording(region: bool) {
    let mut recording = Recording::write();

    if let Some(mut child) = recording.child.take() {
        recording.started = None;

        let file = recording.file.clone();

        drop(recording);

        std::thread::spawn(move || {
            // an interrupt lets the recorder finish the file
            let _ = Command::new("kill").args(["-INT", &format!("-{}", child.id())]).status();
            let _ = child.wait();

            if file.is_file() {
                tell(t("Recording saved", "Запись сохранена"), &file.to_string_lossy());
            }
        });

        return;
    }

    drop(recording);

    if missing(if region { &["wf-recorder", "slurp"] } else { &["wf-recorder"] }) {
        return;
    }

    let folder = paths::home().join("Videos/Recordings");
    let file = folder.join(format!("{}.mp4", stamp()));

    if std::fs::create_dir_all(&folder).is_err() {
        return;
    }

    let area = if region { "area=$(slurp) && " } else { "" };
    let option = if region { "-g \"$area\" " } else { "" };

    let mut command = Command::new("sh");

    command
        .args(["-c", &format!("{area}exec wf-recorder {option}-f {}", quote(&file.to_string_lossy()))])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // its own group, so the interrupt reaches the recorder and not the shell
    std::os::unix::process::CommandExt::process_group(&mut command, 0);

    let Ok(child) = command.spawn() else {
        return;
    };

    let mut recording = Recording::write();

    recording.child = Some(child);
    recording.started = Some(Instant::now());
    recording.file = file;
}
