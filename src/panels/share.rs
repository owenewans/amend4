//! What a program may show of the screen: a monitor or a window, as the pictures they are now.

use std::cell::Cell;

use amane::{Apps, Center, Column, Key, Rectangle, Row, Service, Start, children};

use super::inset;
use super::switcher::{title_of, window_piece};
use crate::i18n::t;
use crate::services::held::held;
use crate::services::share::{Page, Share, Source};
use crate::services::snapshots::Snapshots;
use crate::services::window_name;
use crate::services::windows::{Window, Windows};
use crate::state::Panels;
use crate::theme::Scheme;
use crate::ui::strip::{self, Piece};
use crate::ui::{self, BODY, Ends, Items, icon, icons, segmented, strong, surface};

const GAP: f32 = 12.0;

/// The line with the name under the pictures.
const LINE: f32 = 44.0;

/// How tall the buttons are under all of it, and how wide together: like the pictures, but from one end
/// of many pictures to the other there would be nothing to see on them.
const PRESS: f32 = 48.0;
const FOOT: (f32, f32) = (560.0, 720.0);

struct Listed {
    source: Source,
    window: Option<Window>,
}

/// Everything on this page, in the order it had when this came up.
fn listed(share: &Share) -> Vec<Listed> {
    match share.page {
        Page::Screens => {
            let screens = crate::shell::monitors().into_iter();

            screens.map(|(name, _)| Listed { source: Source::Screen(name), window: None }).collect()
        }
        Page::Windows => {
            let windows = Windows::read();

            let known = share.windows.iter().filter_map(|id| windows.list.iter().find(|window| window.id == *id));

            known.map(|window| Listed { source: Source::Window(window.id.clone()), window: Some(window.clone()) }).collect()
        }
    }
}

fn chosen(share: &Share, count: usize) -> usize {
    share.index[share.page as usize].min(count.saturating_sub(1))
}

/// The one that is large.
fn large() -> Option<Source> {
    let share = Share::read();
    let mut list = listed(&share);

    let chosen = chosen(&share, list.len());

    (chosen < list.len()).then(|| list.swap_remove(chosen).source)
}

fn step(by: isize) {
    let (page, now, count) = {
        let share = Share::read();
        let count = listed(&share).len();

        (share.page as usize, chosen(&share, count), count)
    };

    if count > 0 {
        Share::write().index[page] = (now as isize + by).rem_euclid(count as isize) as usize;
    }
}

pub fn key(key: Key) {
    if Share::is_missed() {
        return;
    }

    let (both, several) = {
        let share = Share::read();

        (share.ask.screens && share.ask.windows, share.ask.several)
    };

    match key {
        Key::Tab | Key::BackTab if both => {
            let mut share = Share::write();

            share.page = if share.page == Page::Screens { Page::Windows } else { Page::Screens };
        }
        Key::Tab | Key::Right | Key::Down => step(1),
        Key::BackTab | Key::Left | Key::Up => step(-1),
        Key::Space if several => {
            if let Some(source) = large() {
                Share::mark(source);
            }
        }
        Key::Enter | Key::Space => Share::allow(large()),
        _ => {}
    }
}

thread_local! {
    /// For which time it came up something was drawn.
    static DRAWN: Cell<u32> = const { Cell::new(0) };
}

pub fn view(c: &Scheme, screen: (f32, f32)) -> Rectangle {
    let share = Share::read();

    if DRAWN.replace(share.times) != share.times {
        strip::forget("share");
    }

    let list = listed(&share);
    let chosen = chosen(&share, list.len());
    let page = share.page;

    let height = (screen.1 * 0.32).clamp(160.0, 420.0).round();
    let most = screen.0 * 0.76;

    let head = headline(c, &share.ask.app, most);
    // both pages are there, so that going from one to the other does not move the buttons
    let least = ui::width_of(&head).max(FOOT.0);

    let (body, width) = match list.get(chosen) {
        Some(large) => {
            let pieces = list.iter().enumerate().map(|(index, one)| piece_of(c, &share, one, index == chosen)).collect();

            let strip = strip::view(c, "share", pieces, chosen, (height, most), move |index| {
                Share::write().index[page as usize] = index;
            });

            let width = strip.width.max(least);

            (Column::new(children![strip.drawn, caption(c, large, width)]).gap(UNDER).align(Center), width)
        }
        None => {
            let nothing = ui::empty(c, icons::WINDOW, t("No open windows", "Нет открытых окон"), "");

            (Column::new(children![ui::boxed(least, height + UNDER + LINE, nothing)]), least)
        }
    };

    let pad = inset();

    let mut parts: Items = vec![Box::new(head)];
    let mut tall = pad * 2.0 + HEAD + GAP * 2.0 + height + UNDER + LINE + PRESS;

    if share.ask.screens && share.ask.windows {
        let pages =
            [(Page::Screens, String::from(t("Screens", "Экраны"))), (Page::Windows, String::from(t("Windows", "Окна")))];

        parts.push(Box::new(segmented(c, "share page", &pages, page, |page| Share::write().page = page)));

        tall += ui::BUTTON + GAP;
    }

    parts.push(Box::new(body));
    parts.push(Box::new(foot(c, &share, list.get(chosen).map(|one| one.source.clone()), width.min(FOOT.1))));

    ui::sheet(c, width + pad * 2.0, tall, pad).align_child(Center, Start).child(Column::new(parts).gap(GAP).align(Center))
}

const HEAD: f32 = 44.0;
const SIGN: f32 = 32.0;

/// Between the pictures and the name under them.
const UNDER: f32 = 4.0;

/// Who asks.
fn headline(c: &Scheme, app: &str, most: f32) -> Rectangle {
    if app.is_empty() {
        let words = strong(t("What to share?", "Что показать?"), 22.0, c.on_surface);

        return ui::boxed(ui::width_of(&words), HEAD, words);
    }

    let name = window_name(&held::<Apps>(), app, "");

    let words = match t("en", "ru") {
        "ru" => format!("Что показать в {name}?"),
        _ => format!("What to share with {name}?"),
    };

    let words = strong(words, 22.0, c.on_surface);
    let wide = ui::width_of(&words).min(most - SIGN - 12.0);

    let words = Rectangle::new().width(wide).height(HEAD).align_child(Start, Center).child(words.elide());

    ui::boxed(SIGN + 12.0 + wide, HEAD, Row::new(children![ui::app(c, app, SIGN), words]).gap(12.0).align(Center))
}

/// What to do with it, as one bar.
fn foot(c: &Scheme, share: &Share, large: Option<Source>, width: f32) -> Rectangle {
    let label = match share.marked.len() {
        0 | 1 => String::from(t("Share", "Показать")),
        count => format!("{} {count}", t("Share", "Показать")),
    };

    let quiet = (surface::inner(c.surface_container_highest), c.on_surface);

    let keep = share.ask.keeps.then(|| {
        let words = strong(t("Do not ask again", "Больше не спрашивать"), BODY, quiet.1);
        let on = share.keep;

        let wide = ui::width_of(&words) + 52.0 + 12.0 + 36.0;

        let switch = ui::switch(c, "share keep", on, |on| Share::write().keep = on);

        (Row::new(children![words, switch]).gap(12.0).align(Center), wide, on)
    });

    let count = 2 + usize::from(keep.is_some());
    let ends = |index: usize| Ends::ALL.beside(index, count);

    let mut row: Items = Vec::new();
    let mut left = width - ui::ROW_GAP * (count - 1) as f32;

    if let Some((line, wide, on)) = keep {
        left -= wide;

        row.push(Box::new(ui::piece("share keep line", (wide, PRESS), ends(0), quiet, line, move || Share::write().keep = !on)));
    }

    let each = (left / 2.0).floor();

    let cancel = strong(t("Cancel", "Отмена"), BODY, quiet.1);

    row.push(Box::new(ui::piece("share cancel", (each, PRESS), ends(count - 2), quiet, cancel, Panels::close)));

    let allow = Row::new(children![icon(icons::SCREEN_SHARE, 20.0, c.on_primary), strong(label, BODY, c.on_primary)]).gap(8.0).align(Center);

    let nothing = large.is_none() && share.marked.is_empty();

    let allow = ui::piece("share allow", (each, PRESS), ends(count - 1), (c.primary, c.on_primary), allow, move || {
        Share::allow(large.clone());
    });

    row.push(Box::new(allow.opacity(if nothing { 0.4 } else { 1.0 })));

    ui::boxed(width, PRESS, Row::new(row).gap(ui::ROW_GAP))
}

fn piece_of(c: &Scheme, share: &Share, one: &Listed, chosen: bool) -> Piece {
    let marked = share.marked.contains(&one.source);

    let id = match &one.source {
        Source::Screen(name) => format!("share screen {name}"),
        Source::Window(window) => format!("share window {window}"),
    };

    let corner = (share.ask.several && (chosen || marked)).then(|| {
        let source = one.source.clone();

        ui::icon_toggle(c, &format!("{id} mark"), if marked { icons::CHECK } else { icons::ADD }, 40.0, marked, move || {
            Share::mark(source.clone());
        })
    });

    if let Some(window) = &one.window {
        return window_piece(c, window, id, corner);
    }

    let snapshots = Snapshots::read();

    let snapshot = match &one.source {
        Source::Screen(name) => snapshots.screens.get(name),
        Source::Window(_) => None,
    };

    let ink = c.on_surface;

    Piece {
        picture: strip::picture(&id, snapshot.map(|snapshot| snapshot.path.as_path())),
        any: snapshot.is_some(),
        shape: snapshot.map_or(1.78, |snapshot| snapshot.shape),
        id,
        sign: Box::new(move |size| ui::boxed(size, size, icon(icons::MONITOR, (size * 0.6).round(), ink))),
        corner,
    }
}

fn caption(c: &Scheme, one: &Listed, width: f32) -> Rectangle {
    match (&one.source, &one.window) {
        (_, Some(window)) => {
            let sign = ui::app(c, &window.app, 28.0);

            strip::caption(c, &window.id, sign, title_of(window), &window.workspace, (width, LINE))
        }
        (Source::Screen(name) | Source::Window(name), None) => {
            let sign = ui::boxed(28.0, 28.0, icon(icons::MONITOR, 24.0, c.on_surface));

            let size = size_of(name);

            strip::caption(c, name, sign, name.clone(), &size, (width, LINE))
        }
    }
}

/// How many points a monitor has across and down.
fn size_of(name: &str) -> String {
    let monitors = crate::shell::monitors();
    let scale = crate::config::scale();

    let size = monitors.iter().find(|(known, _)| known == name).map(|(_, size)| *size);

    size.map(|(width, height)| format!("{:.0} × {:.0}", width * scale, height * scale)).unwrap_or_default()
}
