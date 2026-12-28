//! Open windows as pictures, most recently used first.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use amane::{Apps, Center, Column, Image, Key, Rectangle, Row, Service, Stack, Widget, children};

use crate::i18n::t;
use crate::services::held::{held, shared};
use crate::services::snapshots::Snapshots;
use crate::services::windows::{Compositor, Window, Windows, close, compositor, focus};
use crate::services::window_name;
use crate::state::Panels;
use crate::theme::Scheme;
use crate::ui::motion::{self, spring};
use crate::ui::{self, BODY, Items, SMALL, icons, strong, text};

const PAD: f32 = 16.0;
const GAP: f32 = 6.0;

/// Around the picture in a card, and the line with the title under it.
const EDGE: f32 = 8.0;
const TITLE: f32 = 40.0;

#[derive(Default)]
pub struct Chosen {
    index: usize,
    /// The windows as they were when this came up. Going to one of them changes the order they
    /// were used in, which must not be seen while the panel goes.
    order: Vec<String>,
    /// Counts how often it came up.
    times: u32,
}

shared!(Chosen);

impl Service for Chosen {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// Starts on the previous window, so opening and pressing Enter goes back to it.
pub fn reset() {
    let order: Vec<String> = Windows::read().list.iter().map(|window| window.id.clone()).collect();

    let mut chosen = Chosen::write();

    chosen.index = usize::from(order.len() > 1);
    chosen.order = order;
    chosen.times = chosen.times.wrapping_add(1);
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
    Panels::close();

    focus(id);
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
        Key::Tab | Key::Right => step(1),
        Key::Left => step(-1),
        Key::Down => row(1),
        Key::Up => row(-1),
        Key::Enter | Key::Space => commit(),
        Key::Backspace => {
            let index = Chosen::read().index;

            if let Some(window) = current().get(index) {
                close(&window.id);
            }
        }
        _ => {}
    }
}

/// Goes to the card above or below, whichever is closest to the middle of this one.
fn row(by: isize) {
    let output = Panels::read().output.clone();

    let monitors = crate::shell::monitors();

    let Some((_, screen)) = monitors.iter().find(|(name, _)| *name == output).or(monitors.first()) else {
        return;
    };

    let plan = plan(&shapes(&current()), *screen);
    let index = Chosen::read().index;

    if let Some(next) = beside(&plan.rows, index, by) {
        Chosen::write().index = next;
    }
}

fn beside(rows: &[Vec<Card>], index: usize, by: isize) -> Option<usize> {
    let at = rows.iter().position(|row| row.iter().any(|card| card.index == index))?;
    let card = rows[at].iter().find(|card| card.index == index)?;

    let next = rows.get(at.checked_add_signed(by)?)?;

    next.iter().min_by(|a, b| (a.middle - card.middle).abs().total_cmp(&(b.middle - card.middle).abs())).map(|card| card.index)
}

struct Card {
    index: usize,
    /// How wide the picture is, and where the middle of the card is, counted from that of its row.
    width: f32,
    middle: f32,
}

struct Plan {
    rows: Vec<Vec<Card>>,
    /// The height of every picture.
    height: f32,
    /// The widest row.
    width: f32,
}

/// The shape of every window, 16 to 10 for one that has no picture yet.
fn shapes(windows: &[Window]) -> Vec<f32> {
    let snapshots = Snapshots::read();

    windows.iter().map(|window| snapshots.0.get(&window.id).map_or(1.6, |snapshot| snapshot.shape)).collect()
}

thread_local! {
    /// The pictures that are on the screen, by window, and for which time it came up.
    static SHOWN: RefCell<(u32, HashMap<String, PathBuf>)> = RefCell::default();
}

/// Begins anew when the panel comes up again: nothing moves over from where it was the last time.
fn begin(times: u32) {
    SHOWN.with_borrow_mut(|(known, pictures)| {
        if *known != times {
            *known = times;

            pictures.clear();

            motion::forget_all("windows ");
        }
    });
}

/// The picture to show for a window, and whether there is one at all: it may still be on its way
/// into memory. A newer one takes over once it can be drawn, and until then the one before it stays.
fn picture_of(id: &str) -> (Option<PathBuf>, bool) {
    let newest = Snapshots::read().0.get(id).map(|snapshot| snapshot.path.clone());
    let any = newest.is_some();

    SHOWN.with_borrow_mut(|(_, pictures)| {
        if let Some(newest) = newest.filter(|newest| pictures.get(id) != Some(newest) && Image::loaded(newest)) {
            pictures.insert(String::from(id), newest);
        }

        (pictures.get(id).cloned(), any)
    })
}

/// Lays the windows out in rows, as large as they fit on the screen.
fn plan(shapes: &[f32], screen: (f32, f32)) -> Plan {
    let (most, tall) = ((screen.0 * 0.84).min(1640.0), screen.1 * 0.8);

    let mut best = None;

    for height in [208.0, 176.0, 148.0, 124.0, 102.0, 84.0_f32] {
        let mut rows: Vec<Vec<(usize, f32)>> = vec![Vec::new()];
        let mut along = 0.0;

        for (index, shape) in shapes.iter().enumerate() {
            let width = (height * shape).clamp(height * 0.8, height * 2.4).round();
            let step = width + EDGE * 2.0 + GAP;

            if along + step > most && !rows[rows.len() - 1].is_empty() {
                rows.push(Vec::new());

                along = 0.0;
            }

            let last = rows.len() - 1;

            rows[last].push((index, width));

            along += step;
        }

        let fits = rows.len() as f32 * (height + TITLE + EDGE * 2.0 + GAP) <= tall;

        best = Some((rows, height));

        if fits {
            break;
        }
    }

    let (rows, height) = best.unwrap_or_default();

    let length = |row: &[(usize, f32)]| row.iter().map(|(_, width)| width + EDGE * 2.0 + GAP).sum::<f32>() - GAP;

    let width = rows.iter().map(|row| length(row)).fold(0.0, f32::max);

    let rows = rows
        .into_iter()
        .map(|row| {
            let mut x = -length(&row) / 2.0;

            row.into_iter()
                .map(|(index, width)| {
                    let whole = width + EDGE * 2.0;
                    let middle = x + whole / 2.0;

                    x += whole + GAP;

                    Card { index, width, middle }
                })
                .collect()
        })
        .collect();

    Plan { rows, height, width }
}

pub fn view(c: &Scheme, screen: (f32, f32)) -> Rectangle {
    let apps = held::<Apps>();

    let windows = current();

    let (chosen, times) = {
        let chosen = Chosen::read();

        (chosen.index.min(windows.len().saturating_sub(1)), chosen.times)
    };

    begin(times);

    if windows.is_empty() {
        let detail = match compositor() {
            Compositor::Mango | Compositor::Unknown => {
                t("This compositor does not list its windows", "Этот композитор не сообщает список окон")
            }
            _ => "",
        };

        return ui::sheet(c, 420.0, 200.0, 12.0).child(ui::empty(c, icons::WINDOW, t("No open windows", "Нет открытых окон"), detail));
    }

    let plan = plan(&shapes(&windows), screen);

    let rows: Items = plan
        .rows
        .iter()
        .map(|row| {
            let cards = row.iter().map(|card| {
                Box::new(tile(c, &apps, &windows[card.index], card, plan.height, card.index == chosen)) as Box<dyn Widget>
            });

            Box::new(Row::new(cards.collect()).gap(GAP)) as Box<dyn Widget>
        })
        .collect();

    let height = rows.len() as f32 * (plan.height + TITLE + EDGE * 2.0 + GAP) - GAP + PAD * 2.0;

    let height = motion::glide("windows height", height, motion::STEADY);
    let width = motion::glide("windows width", plan.width.max(280.0) + PAD * 2.0, motion::STEADY);

    ui::sheet(c, width, height, PAD).align_child(Center, amane::Start).child(Column::new(rows).gap(GAP).align(Center))
}

fn tile(c: &Scheme, apps: &Apps, window: &Window, card: &Card, height: f32, chosen: bool) -> Rectangle {
    let id = format!("window {}", window.id);

    // a picture of another shape does not push the others aside at once
    let wide = motion::glide(format!("windows {id} width"), card.width, motion::STEADY);

    let on = spring(format!("windows {id} chosen"), if chosen { 1.0 } else { 0.0 });
    let amount = on.clamp(0.0, 1.0);

    let icon = |size: f32| ui::app(c, &window.app, size);

    let (picture, any) = picture_of(&window.id);

    // the picture comes in over a plain card, the icon is for a window that has none
    let seen = motion::glide(format!("windows {id} seen"), if picture.is_some() { 1.0 } else { 0.0 }, motion::QUICK);

    let frame = || Rectangle::new().width(wide).height(height).radius(12.0);

    let mut layers: Items = Vec::new();

    if seen < 1.0 {
        let card = frame().fill(c.surface_container_highest);

        layers.push(Box::new(if any { card } else { card.align_child(Center, Center).child(icon((height * 0.36).round())) }));
    }

    if let Some(path) = picture {
        layers.push(Box::new(frame().fill(Image::cover(path)).opacity(seen)));
    }

    let closing = format!("{id} close");

    // comes up under the pointer, and stays while the pointer is on it
    let near = motion::hover(&id).max(motion::hover(&closing));

    if near > 0.0 {
        let target = window.id.clone();

        let button = Rectangle::new()
            .width(32.0)
            .height(32.0)
            .radius(ui::squeezed(&closing, 16.0, 10.0))
            .fill(ui::lit(&closing, c.surface_container, c.on_surface))
            .align_child(Center, Center)
            .child(ui::icon(icons::CLOSE, 20.0, c.on_surface));

        layers.push(Box::new(ui::at(wide - 40.0, 8.0, ui::tap(button, &closing, move || close(&target)).opacity(near))));
    }

    let ink = crate::theme::mix(c.on_surface, c.on_secondary_container, amount);
    let quiet = crate::theme::mix(c.on_surface_variant, c.on_secondary_container, amount);

    let title = if window.title.is_empty() { window_name(apps, &window.app, &window.title) } else { window.title.clone() };

    let mut line: Items = vec![Box::new(icon(22.0)), Box::new(strong(title, BODY, ink).elide())];

    if !window.workspace.is_empty() {
        line.push(Box::new(text(window.workspace.as_str(), SMALL, quiet)));
    }

    let line = Rectangle::new()
        .width(wide)
        .height(TITLE)
        .padding(amane::Padding { top: EDGE, right: 6.0, bottom: 0.0, left: 4.0 })
        .align_child(amane::Start, Center)
        .child(Row::new(line).gap(10.0).align(Center).width(wide - 10.0));

    let target = window.id.clone();

    let body = Rectangle::new()
        .width(wide + EDGE * 2.0)
        .height(height + TITLE + EDGE * 2.0)
        .radius(ui::squeezed(&id, 14.0 + 8.0 * on.max(0.0), 14.0))
        .fill(crate::theme::mix(ui::lit(&id, crate::theme::alpha(c.on_surface, 0.0), c.on_surface), c.secondary_container, amount))
        .padding(EDGE)
        .child(Column::new(children![Stack::new(layers).width(wide).height(height), line]));

    ui::tap(body, &id, move || pick(&target))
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

    #[test]
    fn a_few_windows_stand_in_one_row() {
        let plan = plan(&[1.6, 1.0, 1.6], (1920.0, 1080.0));

        assert_eq!(plan.rows.len(), 1);
        assert_eq!(plan.height, 208.0);
    }

    #[test]
    fn many_windows_still_fit_on_the_screen() {
        let screen = (1920.0, 1080.0);

        let plan = plan(&[1.6; 24], screen);

        assert!(plan.rows.len() as f32 * (plan.height + TITLE + EDGE * 2.0 + GAP) <= screen.1);
        assert_eq!(plan.rows.iter().map(Vec::len).sum::<usize>(), 24);
    }

    #[test]
    fn up_and_down_go_to_the_nearest_card() {
        let plan = plan(&[1.6; 9], (1300.0, 1080.0));

        assert!(plan.rows.len() > 1);

        let below = beside(&plan.rows, 0, 1).unwrap();

        assert_eq!(below, plan.rows[1][0].index);
        assert_eq!(beside(&plan.rows, below, -1), Some(0));
        assert_eq!(beside(&plan.rows, 0, -1), None);
    }
}
