//! Open windows, most recently used first.

use amane::{Apps, Center, Column, Key, Parent, Rectangle, Row, Service, Widget, children};

use crate::i18n::t;
use crate::services::{app_icon, window_name};
use crate::services::windows::{Compositor, Windows, close, compositor, focus};
use crate::state::Panels;
use crate::theme::Scheme;
use crate::ui::{self, Items, SMALL, icons};

const WIDTH: f32 = 560.0;
const ROW: f32 = 56.0;
const SHOWN: usize = 10;

#[derive(Default)]
pub struct Chosen {
    index: usize,
}

impl Service for Chosen {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// Starts on the previous window, so opening and pressing Enter goes back to it.
pub fn reset() {
    let count = Windows::read().list.len();

    Chosen::write().index = usize::from(count > 1);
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

    let id = Windows::read().list.get(index).map(|window| window.id.clone());

    match id {
        Some(id) => pick(&id),
        None => Panels::close(),
    }
}

pub fn key(key: Key) {
    match key {
        Key::Down | Key::Tab | Key::Right => step(1),
        Key::Up | Key::Left => step(-1),
        Key::Enter | Key::Space => commit(),
        _ => {}
    }
}

/// The program and the workspace a window is on.
fn place(apps: &Apps, window: &crate::services::windows::Window) -> String {
    let name = if window.app == "amane" { String::from("amend4") } else { window_name(apps, &window.app, &window.title) };

    if window.workspace.is_empty() {
        return name;
    }

    format!("{name}, {} {}", t("workspace", "стол"), window.workspace)
}

pub fn view(c: &Scheme) -> Rectangle {
    let windows = Windows::read();
    let apps = Apps::read();

    let chosen = Chosen::read().index.min(windows.list.len().saturating_sub(1));

    if windows.list.is_empty() {
        let detail = match compositor() {
            Compositor::Mango | Compositor::Unknown => {
                t("This compositor does not list its windows", "Этот композитор не сообщает список окон")
            }
            _ => "",
        };

        return ui::sheet(c, WIDTH, 180.0, 12.0).child(ui::empty(c, icons::WINDOW, t("No open windows", "Нет открытых окон"), detail));
    }

    let top = (chosen + 1).saturating_sub(SHOWN);

    let mut rows: Items = Vec::new();

    for (index, window) in windows.list.iter().enumerate().skip(top).take(SHOWN) {
        let id = format!("window {}", window.id);

        let picture: Box<dyn Widget> = match app_icon(&apps, &window.app) {
            Some(path) => Box::new(ui::tint::picture(c, &path, 32.0)),
            None => Box::new(ui::initial(c, ui::letter(&window_name(&apps, &window.app, &window.title)), 32.0)),
        };

        let (target, closing) = (window.id.clone(), window.id.clone());

        let row = Row::new(children![
            Row::new(vec![picture]),
            ui::two_lines(c, &window.title, &place(&apps, window)),
            ui::icon_button(c, &format!("{id} close"), icons::CLOSE, 34.0, ui::Look::Plain, move || close(&closing)),
        ])
        .gap(14.0)
        .align(Center)
        .width(Parent);

        rows.push(Box::new(ui::list_row(c, &id, index == chosen, ROW, row, move |_| pick(&target))));
    }

    let hidden = windows.list.len().saturating_sub(SHOWN);

    let mut height = rows.len() as f32 * ROW + 24.0;

    if hidden > 0 {
        height += 26.0;

        rows.push(Box::new(ui::boxed(
            WIDTH - 24.0,
            26.0,
            ui::text(format!("+{hidden}"), SMALL, c.on_surface_variant),
        )));
    }

    ui::sheet(c, WIDTH, height, 12.0).child(Column::new(rows).width(Parent))
}
