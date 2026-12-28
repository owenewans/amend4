//! Small pictures of open windows. A window is only drawn while it can be seen, so its picture is
//! from the last time it was.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use amane::Service;

use crate::paths;
use crate::services::held::shared;
use crate::state::Panels;

use super::frames::Frame;
use super::has;
use super::places::places;
use super::windows::Windows;

#[derive(Clone, PartialEq)]
pub struct Snapshot {
    pub path: PathBuf,
    /// Width over height.
    pub shape: f32,
    /// Shows only a part of the window.
    cut: bool,
}

/// By the id of the window.
#[derive(Default)]
pub struct Snapshots(pub HashMap<String, Snapshot>);

const SIZE: (usize, usize) = (640, 400);

/// Pictures are not taken more often than this.
const EVERY: Duration = Duration::from_secs(3);

static SERIAL: AtomicU32 = AtomicU32::new(0);

shared!(Snapshots);

impl Service for Snapshots {
    fn new() -> Self {
        // what a shell that crashed has left behind
        let _ = std::fs::remove_dir_all(folder());

        Self::default()
    }

    fn listen() {
        if !has("grim") {
            loop {
                std::thread::park();
            }
        }

        let mut seen = Vec::new();
        let mut last = None::<Instant>;

        loop {
            std::thread::sleep(Duration::from_millis(500));

            // the order they were used in, which changes with the focus and with every new window
            let now: Vec<String> = Windows::read().list.iter().map(|window| window.id.clone()).collect();

            if now == seen || last.is_some_and(|last| last.elapsed() < EVERY) || busy() {
                continue;
            }

            // a window that has just come up is still moving into its place
            std::thread::sleep(Duration::from_millis(400));

            if !busy() {
                keep(&grab());
            }

            seen = now;
            last = Some(Instant::now());
        }
    }
}

/// Something of ours covers the windows.
fn busy() -> bool {
    Panels::read().open() || super::capture::Capture::read().open()
}

fn folder() -> PathBuf {
    paths::runtime("windows")
}

/// A picture of every monitor, with its name and the size it has for widgets.
pub fn grab() -> Vec<(String, Frame, (f32, f32))> {
    let outputs = crate::shell::monitors();

    std::thread::scope(|scope| {
        let threads: Vec<_> = outputs
            .into_iter()
            .map(|(name, size)| scope.spawn(move || Frame::grab(&name).map(|frame| (name, frame, size))))
            .collect();

        threads.into_iter().filter_map(|thread| thread.join().ok().flatten()).collect()
    })
}

/// Takes new pictures of what can be seen. Runs `then` as soon as the screen may change again.
pub fn renew(then: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let (sender, frames) = mpsc::channel();

        std::thread::spawn(move || {
            let _ = sender.send(if has("grim") { grab() } else { Vec::new() });
        });

        // whoever waits for this would rather see an old picture than nothing
        let ready = frames.recv_timeout(Duration::from_millis(250));

        then();

        if let Ok(frames) = ready.or_else(|_| frames.recv()) {
            keep(&frames);
        }
    });
}

fn keep(frames: &[(String, Frame, (f32, f32))]) {
    let mut fresh = Vec::new();

    for (output, frame, size) in frames {
        let scale = frame.width as f32 / size.0;

        let found = places(output, frame, *size);

        for (index, place) in found.iter().enumerate() {
            // one that is mostly covered would show the window on top of it
            let covered = found[index + 1..].iter().any(|above| {
                let (x, y) = (place.area.x + place.area.width / 2.0, place.area.y + place.area.height / 2.0);

                above.area.holds(x, y)
            });

            // all of a window a while ago says more than the strip of it that is left on the screen
            let known = Snapshots::read().0.get(&place.id).is_some_and(|known| !known.cut);

            if covered || (place.cut && known) {
                continue;
            }

            let picture = frame.crop(place.area.times(scale)).shrunk(SIZE.0, SIZE.1);

            let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
            let path = folder().join(format!("{serial}.png"));

            if picture.save(&path, true).is_ok() {
                fresh.push((place.id.clone(), Snapshot { path, shape: picture.width as f32 / picture.height.max(1) as f32, cut: place.cut }));
            }
        }
    }

    if fresh.is_empty() {
        return;
    }

    let open: Vec<String> = Windows::read().list.iter().map(|window| window.id.clone()).collect();

    let mut snapshots = Snapshots::write();

    let mut old: Vec<PathBuf> = Vec::new();

    for (id, snapshot) in fresh {
        old.extend(snapshots.0.insert(id, snapshot).map(|before| before.path));
    }

    snapshots.0.retain(|id, snapshot| {
        let stays = open.contains(id);

        if !stays {
            old.push(snapshot.path.clone());
        }

        stays
    });

    drop(snapshots);

    for path in old {
        let _ = std::fs::remove_file(path);
    }
}
