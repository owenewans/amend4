//! Open windows as pictures, most recently used first.

use std::cell::Cell;
use std::time::{Duration, Instant};

use amane::{Apps, Center, Column, Held, Key, Rectangle, Service, Start, children};

use super::inset;
use crate::i18n::t;
use crate::services::held::{held, shared};
use crate::services::snapshots::Snapshots;
use crate::services::windows::{self, Window, Windows, close, focus_and};
use crate::services::window_name;
use crate::state::{Panel, Panels, focused_output};
use crate::theme::Scheme;
use crate::ui::strip::{self, Piece};
use crate::ui::{self, Look, icons, motion};

/// The line under the pictures.
const LINE: f32 = 44.0;

#[derive(Default)]
pub struct Chosen {
    index: usize,
    /// The windows as they were when this came up. Going to one of them changes the order they
    /// were used in, which must not be seen while the panel goes.
    order: Vec<String>,
    /// Counts how often it came up.
    times: u32,
    /// It came up with a key that is held, and letting go of that one chooses.
    held: bool,
    /// When that happened the last time.
    left: Option<Instant>,
}

shared!(Chosen);

impl Service for Chosen {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// Comes up for as long as Alt or whatever else is held with the key.
pub fn hold() {
    /// A compositor that repeats the key starts the command again and again, and the last one of
    /// them may only get here after the key was let go of. It would lead away again.
    const LATE: Duration = Duration::from_millis(80);

    if Chosen::read().left.is_some_and(|left| left.elapsed() < LATE) {
        return;
    }

    Panels::show(Panel::Windows, &focused_output());

    Chosen::write().held = true;
}

/// Told which keys are held, as soon as the panel has the keyboard. Where the key was let go of
/// before that, there was no time to look at anything, and it goes back to the window before.
pub fn let_go(keys: Held) {
    if Chosen::read().held && !(keys.alt || keys.logo || keys.ctrl) && Panels::read().is_open(Panel::Windows) {
        Chosen::write().left = Some(Instant::now());

        commit();
    }
}

/// Starts on the previous window, so opening and pressing Enter goes back to it.
pub fn reset() {
    let order: Vec<String> = Windows::read().list.iter().map(|window| window.id.clone()).collect();

    let mut chosen = Chosen::write();

    chosen.index = usize::from(order.len() > 1);
    chosen.order = order;
    chosen.times = chosen.times.wrapping_add(1);
    chosen.held = false;
}

/// The windows in the order they had, and those that were opened since after them.
fn listed(windows: &[Window], order: &[String]) -> Vec<Window> {
    let mut list = windows.to_vec();

    list.sort_by_key(|window| order.iter().position(|id| *id == window.id).unwrap_or(order.len()));

    list
}

fn current() -> Vec<Window> {
    listed(&Windows::read().list, &Chosen::read().order)
}

pub fn step(by: isize) {
    let count = Windows::read().list.len();

    if count > 0 {
        let mut chosen = Chosen::write();

        chosen.index = (chosen.index as isize + by).rem_euclid(count as isize) as usize;
    }
}

fn pick(id: &str) {
    // the window comes to the front while the panel still has the keyboard. The other way around the
    // one before it would get that back first and light up for a moment
    focus_and(id, Panels::close);
}

/// Goes to the chosen window.
pub fn commit() {
    let index = Chosen::read().index;

    let id = current().get(index).map(|window| window.id.clone());

    match id {
        Some(id) => pick(&id),
        None => Panels::close(),
    }
}

pub fn key(key: Key) {
    match key {
        Key::Tab | Key::Right | Key::Down => step(1),
        Key::BackTab | Key::Left | Key::Up => step(-1),
        Key::Enter | Key::Space => commit(),
        Key::Backspace | Key::Delete => {
            let index = Chosen::read().index;

            if let Some(window) = current().get(index) {
                close(&window.id);
            }
        }
        _ => {}
    }
}

thread_local! {
    /// For which time it came up something was drawn.
    static DRAWN: Cell<u32> = const { Cell::new(0) };
}

pub fn view(c: &Scheme, screen: (f32, f32)) -> Rectangle {
    let windows = current();

    let (chosen, times) = {
        let chosen = Chosen::read();

        (chosen.index.min(windows.len().saturating_sub(1)), chosen.times)
    };

    // begins anew when it comes up again
    if DRAWN.replace(times) != times {
        strip::forget("windows");
    }

    let Some(window) = windows.get(chosen) else {
        let detail = if windows::are_listed() {
            ""
        } else {
            t("This compositor does not list its windows", "Этот композитор не сообщает список окон")
        };

        return ui::sheet(c, 420.0, 200.0, inset()).child(ui::empty(c, icons::WINDOW, t("No open windows", "Нет открытых окон"), detail));
    };

    let height = (screen.1 * 0.34).clamp(160.0, 460.0).round();

    let pieces = windows.iter().enumerate().map(|(index, window)| piece_of(c, window, index == chosen)).collect();

    let order: Vec<String> = windows.iter().map(|window| window.id.clone()).collect();

    let strip = strip::view(c, "windows", pieces, chosen, (height, screen.0 * 0.84), move |index| pick(&order[index]));

    let (width, pad) = (strip.width.max(400.0), inset());

    ui::sheet(c, width + pad * 2.0, height + LINE + 8.0 + pad * 2.0, pad).align_child(Center, Start).child(
        Column::new(children![
            strip.drawn,
            strip::caption(c, &window.id, ui::app(c, &window.app, 28.0), title_of(window), &window.workspace, (width, LINE)),
        ])
        .gap(8.0)
        .align(Center),
    )
}

fn piece_of(c: &Scheme, window: &Window, chosen: bool) -> Piece {
    let id = format!("window {}", window.id);
    let closing = format!("{id} close");

    // comes up under the pointer, and stays while the pointer is on it
    let near = if chosen { motion::hover(&id).max(motion::hover(&closing)) } else { 0.0 };

    let corner = (near > 0.0).then(|| {
        let target = window.id.clone();

        ui::icon_button(c, &closing, icons::CLOSE, 40.0, Look::Tonal, move || close(&target)).opacity(near)
    });

    window_piece(c, window, id, corner)
}

/// A window as a piece of a strip.
pub fn window_piece(c: &Scheme, window: &Window, id: String, corner: Option<Rectangle>) -> Piece {
    let snapshots = Snapshots::read();
    let snapshot = snapshots.windows.get(&window.id);

    let (c, app) = (*c, window.app.clone());

    Piece {
        picture: strip::picture(&id, snapshot.map(|snapshot| snapshot.path.as_path())),
        any: snapshot.is_some(),
        shape: snapshot.map_or(1.6, |snapshot| snapshot.shape),
        id,
        sign: Box::new(move |size| ui::app(&c, &app, size)),
        corner,
    }
}

pub fn title_of(window: &Window) -> String {
    if window.title.is_empty() { window_name(&held::<Apps>(), &window.app, &window.title) } else { window.title.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_to_a_window_leaves_the_others_in_their_places() {
        let window = |id: &str| Window { id: String::from(id), ..Default::default() };

        let order = ["a", "b", "c"].map(String::from);

        // b was gone to, d was opened meanwhile and a was closed
        let list = listed(&[window("b"), window("d"), window("c")], &order);

        assert_eq!(list.iter().map(|window| window.id.as_str()).collect::<Vec<_>>(), ["b", "c", "d"]);
    }
}
