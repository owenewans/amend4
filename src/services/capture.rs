//! Screenshots, recordings, text, codes and colours from the screen. The screen is frozen first, so
//! what is chosen on it is what was there, and choosing happens in [`crate::shell::capture`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use amane::{Animation, Color, Service};
use chrono::Local;

use crate::config::Settings;
use crate::i18n::t;
use crate::paths;
use crate::services::held::shared;
use crate::state::Panels;
use crate::ui::{icons, motion};

use super::frames::{Area, Frame};
use super::marks::{Mark, Tool, render};
use super::notify::{self, Note};
use super::places::{Place, places};
use super::clipboard::Clips;
use super::{has, pointer, quote, snapshots, windows};

/// What the screen was frozen for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Shot {
    #[default]
    Region,
    Screen,
    Edit,
    Text,
    Code,
    Color,
    Record,
}

/// What to do with the chosen area.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Copy,
    Save,
    Text,
    Code,
    Record,
}

/// A monitor as it was when it was frozen.
#[derive(Clone)]
pub struct Still {
    pub path: PathBuf,
    pub frame: Arc<Frame>,
    pub size: (f32, f32),
    pub places: Vec<Place>,
}

impl Still {
    pub fn scale(&self) -> f32 {
        self.frame.width as f32 / self.size.0
    }

    pub fn whole(&self) -> Area {
        Area::new(0.0, 0.0, self.size.0, self.size.1)
    }

    /// How round the corners of an area are. The whole screen has none.
    pub fn corners(&self, area: &Area) -> f32 {
        if *area == self.whole() {
            return 0.0;
        }

        Settings::read().config.capture.radius.clamp(0.0, area.width.min(area.height) / 2.0)
    }

    /// The window in front at this point.
    pub fn window_at(&self, x: f32, y: f32) -> Option<&Place> {
        self.places.iter().rev().find(|place| place.area.holds(x, y))
    }

    pub fn color_at(&self, x: f32, y: f32) -> Color {
        let at = |value: f32, most: usize| ((value * self.scale()) as usize).min(most.saturating_sub(1));

        let [red, green, blue] = self.frame.at(at(x, self.frame.width), at(y, self.frame.height));

        Color::rgb(red, green, blue)
    }
}

/// The frozen screen, what is chosen on it and what is drawn there.
pub struct Capture {
    pub shot: Shot,
    pub stills: HashMap<String, Still>,
    /// The monitor the area is on.
    pub output: String,
    /// Nothing chosen means all of it.
    pub area: Option<Area>,
    pub tool: Option<Tool>,
    pub ink: usize,
    pub marks: Vec<Mark>,
    busy: bool,
    veil: Veil,
}

/// The shade that is on its way out after the screen was let go of.
struct Veil {
    outputs: Vec<String>,
    part: Animation,
    since: Option<Instant>,
}

/// Milliseconds for the shade to leave.
const LEAVES: u64 = 260;

impl Veil {
    fn none() -> Self {
        Self { outputs: Vec::new(), part: motion::animation(LEAVES), since: None }
    }

    fn from(outputs: Vec<String>) -> Self {
        let mut part = motion::animation(LEAVES);

        part.to(1.0);

        Self { outputs, part, since: Some(Instant::now()) }
    }
}

shared!(Capture, Recording);

impl Service for Capture {
    fn new() -> Self {
        let _ = std::fs::remove_dir_all(folder());

        Self {
            shot: Shot::Region,
            stills: HashMap::new(),
            output: String::new(),
            area: None,
            tool: None,
            ink: 0,
            marks: Vec::new(),
            busy: false,
            veil: Veil::none(),
        }
    }

    fn listen() {}
}

fn folder() -> PathBuf {
    paths::runtime("capture")
}

/// Whether it is known where the pointer is on the frozen screen.
pub static FOUND: AtomicBool = AtomicBool::new(false);

static SERIAL: AtomicU32 = AtomicU32::new(0);

impl Capture {
    pub fn open(&self) -> bool {
        !self.stills.is_empty()
    }

    fn still(&self) -> Option<&Still> {
        self.stills.get(&self.output).or_else(|| self.stills.values().next())
    }

    /// How far the shade has left a monitor, while it is on its way out.
    pub fn leaving(&self, output: &str) -> Option<f32> {
        if !self.veil.outputs.iter().any(|name| name == output) {
            return None;
        }

        let part = self.veil.part.value();

        if part < 1.0 {
            motion::moves();
        }

        (part < 1.0).then_some(part)
    }

    /// Waits until the shade of the last time is gone, or it would be in the next picture.
    fn settle() {
        // the slowest pace of movement, and a frame for it to be drawn
        const GONE: Duration = Duration::from_millis(LEAVES * 17 / 10 + 40);

        let since = Self::read().veil.since.map_or(GONE, |since| since.elapsed());

        std::thread::sleep(GONE.saturating_sub(since));
    }

    /// Lets go of the screen and hands over what was on it.
    fn close(shade: bool) -> Self {
        let mut capture = Self::write();

        let mut taken = Self::new_like(&capture);

        // a picked colour has no shade around it
        if shade && capture.shot != Shot::Color {
            taken.veil = Veil::from(capture.stills.keys().cloned().collect());
        }

        std::mem::swap(&mut *capture, &mut taken);

        taken
    }

    // the files stay for as long as the picture may still be needed
    fn new_like(old: &Self) -> Self {
        Self {
            shot: old.shot,
            stills: HashMap::new(),
            output: String::new(),
            area: None,
            tool: None,
            ink: old.ink,
            marks: Vec::new(),
            busy: false,
            veil: Veil::none(),
        }
    }

    fn clean(&self) {
        for still in self.stills.values() {
            let _ = std::fs::remove_file(&still.path);
        }
    }

    pub fn cancel() {
        let old = Self::close(true);

        old.clean();
    }
}

/// Freezes the screen, to choose something on it.
fn freeze(shot: Shot) {
    if missing(&["grim"]) {
        return;
    }

    {
        let mut capture = Capture::write();

        if capture.busy || capture.open() {
            return;
        }

        capture.busy = true;
        capture.shot = shot;
    }

    std::thread::spawn(move || {
        // whatever asked for this goes out of the picture first
        Panels::clear();
        Capture::settle();

        let frames = snapshots::grab();
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);

        let stills: HashMap<String, Still> = std::thread::scope(|scope| {
            let threads: Vec<_> = frames
                .into_iter()
                .map(|(output, frame, size)| {
                    scope.spawn(move || {
                        let path = folder().join(format!("{serial}-{output}.png"));

                        frame.save(&path, true).ok()?;

                        let places = places(&output, &frame, size);

                        Some((output, Still { path, frame: Arc::new(frame), size, places }))
                    })
                })
                .collect();

            threads.into_iter().filter_map(|thread| thread.join().ok().flatten()).collect()
        });

        let failed = stills.is_empty();

        FOUND.store(false, Ordering::Relaxed);

        let mut capture = Capture::write();

        capture.busy = false;
        capture.output = crate::state::focused_output();
        capture.stills = stills;
        capture.tool = if shot == Shot::Edit { Some(Tool::Pen) } else { None };

        drop(capture);

        if failed {
            tell(t("The screen could not be captured", "Не удалось снять экран"), "");

            return;
        }

        // the window under the pointer is offered before anything moves
        for _ in 0..12 {
            pointer::nudge();

            std::thread::sleep(Duration::from_millis(40));

            if FOUND.load(Ordering::Relaxed) || !Capture::read().open() {
                break;
            }
        }
    });
}

pub fn screenshot(shot: Shot) {
    if shot != Shot::Screen {
        freeze(shot);

        return;
    }

    if missing(&["grim"]) {
        return;
    }

    // no need to show anything for this one
    std::thread::spawn(move || {
        Panels::clear();
        Capture::settle();

        let focused = crate::state::focused_output();

        let mut frames = snapshots::grab();

        let at = frames.iter().position(|(name, ..)| *name == focused).unwrap_or(0);

        if at < frames.len() {
            // it goes dark for a moment, to tell that the picture was taken
            Capture::write().veil = Veil::from(vec![frames[at].0.clone()]);

            deliver(&frames.swap_remove(at).1, 0.0, true);
        }
    });
}

/// Does something with the chosen area and lets go of the screen.
pub fn finish(act: Act) {
    let needed: &[&str] = match act {
        Act::Copy | Act::Save => &[],
        Act::Text => &["tesseract"],
        Act::Code => &["zbarimg"],
        Act::Record => &["wf-recorder"],
    };

    let absent = missing(needed);

    // the recording begins at once, and the shade has no business in it
    let capture = Capture::close(act != Act::Record);

    if absent {
        capture.clean();

        return;
    }

    std::thread::spawn(move || {
        if let Some(still) = capture.still() {
            let area = capture.area.unwrap_or(still.whole());

            match act {
                Act::Copy => deliver(&render(&still.frame, area, still.scale(), &capture.marks), still.corners(&area) * still.scale(), true),
                Act::Save => deliver(&render(&still.frame, area, still.scale(), &capture.marks), still.corners(&area) * still.scale(), false),
                Act::Text | Act::Code => read(&render(&still.frame, area, still.scale(), &[]), act),
                Act::Record => record(&capture.output, capture.area),
            }
        }

        capture.clean();
    });
}

/// Copies a picture and saves it, as far as that is wanted, and says so.
fn deliver(picture: &Frame, radius: f32, copy: bool) {
    let settings = Settings::read().config.capture.clone();

    let keep = settings.keep || !copy;

    let folder = if keep { paths::expand(&settings.folder) } else { folder() };

    let path = folder.join(format!("{}.png", stamp()));

    let saved = if settings.round && radius > 0.0 { picture.save_round(&path, radius) } else { picture.save(&path, false) };

    if let Err(error) = saved {
        tell(t("The screenshot could not be saved", "Не удалось сохранить снимок"), &error.to_string());

        return;
    }

    if copy {
        Clips::copy_picture(&path);
    }

    let title = if copy { t("Screenshot copied", "Снимок скопирован") } else { t("Screenshot saved", "Снимок сохранён") };

    if !keep {
        Note::new(title, "").symbol(icons::SCREENSHOT_REGION).picture(&path).send();

        return;
    }

    let old = path.clone();

    // only ever deletes the file that was just made
    about(title, &path)
        .picture(&path)
        .action("delete", t("Delete", "Удалить"), move || drop(std::fs::remove_file(&old)))
        .send();
}

/// Says that a file was made, with the ways to get to it.
fn about(title: &str, file: &Path) -> Note {
    let name = file.file_name().unwrap_or_default().to_string_lossy();

    let folder = file.parent().unwrap_or(Path::new("/")).to_path_buf();
    let file = file.to_path_buf();

    Note::new(title, &name)
        .symbol(icons::SCREENSHOT_REGION)
        .action("default", t("Open", "Открыть"), move || notify::open(&file))
        .action("folder", t("Show in folder", "Показать в папке"), move || notify::open(&folder))
}

/// Finds text or a code in a picture and copies it.
fn read(picture: &Frame, act: Act) {
    let path = folder().join("read.png");

    if picture.save(&path, true).is_err() {
        return;
    }

    let file = quote(&path.to_string_lossy());

    // every language that is installed, apart from the one that only finds the direction of text
    let command = if act == Act::Text {
        format!("tesseract {file} - -l \"$(tesseract --list-langs | tail -n +2 | grep -vx osd | paste -sd+)\" 2>/dev/null")
    } else {
        format!("zbarimg -q --raw {file}")
    };

    let found = amane::output(&command);
    let found = found.trim();

    let _ = std::fs::remove_file(&path);

    if found.is_empty() {
        let nothing = if act == Act::Text { t("No text found", "Текст не найден") } else { t("No code found", "Код не найден") };

        tell(nothing, "");

        return;
    }

    Clips::copy_text(found);

    tell(if act == Act::Text { t("Text copied", "Текст скопирован") } else { t("Code copied", "Код скопирован") }, found);
}

/// Copies the colour of a point.
pub fn take_color(color: Color) {
    Capture::cancel();

    let hex = color.hex();

    Clips::copy_text(&hex);

    // the colour itself says more than its name
    // and every colour has a file of its own, as pictures are not read twice
    let path = folder().join(format!("color {}.png", hex.trim_start_matches('#')));

    let picture = Frame { width: 64, height: 64, pixels: [color.red(), color.green(), color.blue()].repeat(64 * 64) };

    if picture.save(&path, true).is_ok() {
        Note::new(&hex, t("Copied", "Скопировано")).symbol(icons::COLORIZE).picture(&path).send();
    }
}

pub fn pick_color() {
    freeze(Shot::Color);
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

        // the recorder can stop by itself, like when the disk is full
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
    Note::new(title, body).symbol(icons::SCREENSHOT_REGION).send();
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

/// Starts recording the screen or an area, or stops the recording there is.
pub fn toggle_recording(region: bool) {
    if stop_recording() {
        return;
    }

    if missing(&["wf-recorder"]) {
        return;
    }

    if region {
        freeze(Shot::Record);

        return;
    }

    std::thread::spawn(|| {
        // the menu this was started from should not be the first thing in it
        Panels::clear();

        record(&crate::state::focused_output(), None);
    });
}

fn stop_recording() -> bool {
    let mut recording = Recording::write();

    let Some(mut child) = recording.child.take() else {
        return false;
    };

    recording.started = None;

    let file = recording.file.clone();

    drop(recording);

    std::thread::spawn(move || {
        // an interrupt lets the recorder finish the file
        let _ = Command::new("kill").args(["-INT", &child.id().to_string()]).status();
        let _ = child.wait();

        if file.is_file() {
            about(t("Recording saved", "Запись сохранена"), &file).send();
        }
    });

    true
}

/// The part of the screen to record, as the recorder wants it: whole numbers, and even sizes, which
/// is all that video can have.
fn geometry(area: Area, (x, y): (f64, f64), ours: f64) -> String {
    let place = |value: f32, origin: f64| (f64::from(value) * ours + origin).round() as i64;
    let size = |value: f32| ((f64::from(value) * ours).round() as i64 / 2 * 2).max(2);

    format!("{},{} {}x{}", place(area.x, x), place(area.y, y), size(area.width), size(area.height))
}

fn record(output: &str, area: Option<Area>) {
    let folder = paths::expand(&Settings::read().config.capture.videos);
    let file = folder.join(format!("{}.mp4", stamp()));

    if let Err(error) = std::fs::create_dir_all(&folder) {
        tell(t("Recording did not start", "Запись не началась"), &error.to_string());

        return;
    }

    let mut command = Command::new("wf-recorder");

    match area {
        Some(area) => {
            command.args(["-g", &geometry(area, windows::origin(output), f64::from(crate::config::scale()))]);
        }
        None if !output.is_empty() => {
            command.args(["-o", output]);
        }
        None => {}
    }

    let child = command.arg("-f").arg(&file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();

    let Ok(child) = child else {
        return;
    };

    let mut recording = Recording::write();

    recording.child = Some(child);
    recording.started = Some(Instant::now());
    recording.file = file;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_areas_are_even_and_start_where_the_monitor_does() {
        assert_eq!(geometry(Area::new(10.0, 20.4, 301.0, 200.0), (1920.0, 0.0), 1.0), "1930,20 300x200");
        assert_eq!(geometry(Area::new(10.0, 20.0, 100.0, 50.0), (0.0, 0.0), 1.5), "15,30 150x74");
    }
}
