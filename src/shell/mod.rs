//! The surfaces that are always there.

pub mod arrange;
pub mod ask;
pub mod background;
pub mod bar;
pub mod bubble;
pub mod capture;
pub mod chooser;
pub mod corners;
pub mod desktop;
pub mod dock;
pub mod doubt;
pub mod frame;
pub mod level;
pub mod lock;
pub mod overlay;
pub mod pick;
pub mod toasts;
pub mod typing;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use amane::{Layer, LayerWindow, Monitor, Rectangle, Service, Zone};

static MONITORS: Mutex<Vec<(String, (f32, f32))>> = Mutex::new(Vec::new());

/// Changes along with the monitors, for those who wait for that.
pub struct Monitors;

impl Service for Monitors {
    fn new() -> Self {
        Self
    }

    fn listen() {}
}

/// Remembers a monitor, for what runs outside of a window and has to know them all.
fn note(monitor: &Monitor) {
    let mut known = MONITORS.lock().unwrap_or_else(PoisonError::into_inner);

    let size = (monitor.width as f32, monitor.height as f32);

    match known.iter_mut().find(|(name, _)| *name == monitor.name) {
        Some((_, before)) if *before == size => return,
        Some((_, before)) => *before = size,
        None => known.push((monitor.name.clone(), size)),
    }

    drop(known);

    drop(Monitors::write());
}

/// The monitors by name, with the size they have for widgets.
pub fn monitors() -> Vec<(String, (f32, f32))> {
    MONITORS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

thread_local! {
    /// Whether the view that runs now has nothing to show.
    static AWAY: Cell<bool> = const { Cell::new(false) };

    /// The windows that have been on screen, by view and monitor.
    static OPENED: RefCell<HashSet<(&'static str, String)>> = RefCell::new(HashSet::new());
}

/*
 * a window with nothing to show is not opened until it has something. some compositors tell
 * every layer window its size again when one of them changes, and each answer is a new frame
 */
pub fn keep(name: &'static str, view: fn(&Monitor) -> LayerWindow, monitor: &Monitor) -> LayerWindow {
    AWAY.set(false);

    let window = view(monitor);

    OPENED.with_borrow_mut(|opened| {
        let id = (name, monitor.name.clone());

        if !AWAY.get() {
            opened.insert(id);

            return window;
        }

        let known = opened.contains(&id);

        window.visible(known)
    })
}

/*
 * a window that is out of sight again stays mapped as one clear pixel; hiding it for real
 * takes the connection down when the compositor has just sent it a new size
 */
pub fn away(namespace: &'static str, layer: Layer) -> LayerWindow {
    AWAY.set(true);

    LayerWindow::new()
        .width(1.0)
        .height(1.0)
        .layer(layer)
        .space(Zone::Ignore)
        .namespace(namespace)
        .click_through()
        .child(Rectangle::new().width(1.0).height(1.0))
}
