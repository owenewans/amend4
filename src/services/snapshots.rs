//! Small pictures of open windows. A window is only drawn while it can be seen, so its picture is
//! from the last time it was.

use std::any::TypeId;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use amane::{Service, Watch};

use crate::paths;
use crate::services::held::shared;
use crate::state::Panels;

use super::capture::Capture;
use super::frames::Frame;
use super::has;
use super::overview::Overview;
use super::places::places;
use super::windows::Windows;

#[derive(Clone, PartialEq)]
pub struct Snapshot {
    pub path: PathBuf,
    /// Width over height.
    pub shape: f32,
    /// Shows only a part of the window.
    cut: bool,
    taken: Instant,
}

#[derive(Default)]
pub struct Snapshots {
    /// By the id of the window.
    pub windows: HashMap<String, Snapshot>,
    /// By the name of the monitor.
    pub screens: HashMap<String, Snapshot>,
}

const SIZE: (usize, usize) = (960, 600);

/// How long nothing may have moved before a picture is taken without anybody asking for it. The
/// compositor has to stop for a moment to give it, which can be seen while windows still move.
const CALM: Duration = Duration::from_millis(2500);

/// Until then a picture of a window is good enough. The windows on the screen get new ones whenever
/// they are about to be shown, so this is only about those that went out of sight in another way.
const GOOD: Duration = Duration::from_secs(120);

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

        let news = Watch::new([TypeId::of::<Windows>(), TypeId::of::<Panels>(), TypeId::of::<Capture>(), TypeId::of::<Overview>()]);

        // the window it was done for the last time. It may be one that cannot be found on the screen,
        // which is not looked for again and again
        let mut done = String::new();

        let mut clear = Instant::now();

        loop {
            if busy() {
                news.wait(None);

                clear = Instant::now();

                continue;
            }

            let front = Windows::read().focused().map(|window| window.id.clone()).unwrap_or_default();

            if !front.is_empty() && front != done {
                done.clear();
            }

            if front.is_empty() || front == done || is_known(&front) {
                news.wait(None);

                continue;
            }

            let rests = clear.elapsed().min(Windows::read().rests());

            if rests < CALM {
                news.wait(Some(CALM - rests));

                continue;
            }

            let taken = Instant::now();
            let frames = grab();

            if !busy() {
                keep(&frames, taken, false);
            }

            done = front;
        }
    }
}

/// Something covers the windows, or shows them smaller.
fn busy() -> bool {
    Panels::read().open() || Capture::read().open() || Overview::read().open
}

/// Whether there is a picture of all of this window that is not too old.
fn is_known(id: &str) -> bool {
    Snapshots::read().windows.get(id).is_some_and(|known| !known.cut && known.taken.elapsed() < GOOD)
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
        let taken = Instant::now();

        std::thread::spawn(move || {
            let _ = sender.send(if has("grim") { grab() } else { Vec::new() });
        });

        // whoever waits for this would rather see an old picture than nothing
        let ready = frames.recv_timeout(Duration::from_millis(250));

        then();

        if let Ok(frames) = ready.or_else(|_| frames.recv()) {
            keep(&frames, taken, true);
        }
    });
}

fn save(picture: &Frame, cut: bool) -> Option<Snapshot> {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let path = folder().join(format!("{serial}.png"));

    picture.save(&path, true).ok()?;

    Some(Snapshot { path, shape: picture.width as f32 / picture.height.max(1) as f32, cut, taken: Instant::now() })
}

/// Keeps a picture of every window that can be seen, and of the monitors where they are wanted too.
fn keep(frames: &[(String, Frame, (f32, f32))], taken: Instant, screens: bool) {
    let still = || Windows::read().stood_still(taken);

    let mut fresh = Vec::new();

    for (output, frame, size) in frames {
        if !still() {
            break;
        }

        let scale = frame.width as f32 / size.0;

        let found = places(output, frame, *size);

        for (index, place) in found.iter().enumerate() {
            // one that is mostly covered would show the window on top of it
            let covered = found[index + 1..].iter().any(|above| {
                let (x, y) = (place.area.x + place.area.width / 2.0, place.area.y + place.area.height / 2.0);

                above.area.holds(x, y)
            });

            let cut = place.cut || found[index + 1..].iter().any(|above| above.area.meets(&place.area));

            // all of a window a while ago says more than what is left of it on the screen
            let known = Snapshots::read().windows.get(&place.id).is_some_and(|known| !known.cut);

            if covered || place.unsure || (cut && known) {
                continue;
            }

            let picture = frame.crop(place.area.times(scale)).shrunk(SIZE.0, SIZE.1);

            fresh.extend(save(&picture, cut).map(|snapshot| (place.id.clone(), snapshot)));
        }
    }

    let mut shown = HashMap::new();

    if screens {
        for (output, frame, _) in frames {
            shown.extend(save(&frame.shrunk(SIZE.0, SIZE.1), false).map(|snapshot| (output.clone(), snapshot)));
        }
    }

    // the compositor was asked after the pictures were taken, and may have meant other places
    if !still() {
        for (_, snapshot) in fresh.drain(..) {
            let _ = std::fs::remove_file(snapshot.path);
        }
    }

    if fresh.is_empty() && shown.is_empty() {
        return;
    }

    let open: Vec<String> = Windows::read().list.iter().map(|window| window.id.clone()).collect();

    let mut snapshots = Snapshots::write();

    let mut old: Vec<PathBuf> = Vec::new();

    for (id, snapshot) in fresh {
        old.extend(snapshots.windows.insert(id, snapshot).map(|before| before.path));
    }

    if screens {
        let before = std::mem::replace(&mut snapshots.screens, shown);

        old.extend(before.into_values().map(|before| before.path));
    }

    snapshots.windows.retain(|id, snapshot| {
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
