//! The desktop's right-click menu, and the menus of tray items.

use amane::{Center, Column, Parent, Rectangle, Row, Service, Widget, children};

use crate::i18n::t;
use crate::services::tray::{self, Entry, Tray};
use crate::services::wallpapers;
use crate::shell::desktop as widgets;
use crate::state::{Panel, Panels};
use crate::theme::{Scheme, alpha};
use crate::ui::{self, BODY, Items, icon, icons, list_row, text};
use crate::windows;

const ROW: f32 = 44.0;

pub fn desktop(c: &Scheme, output: &str) -> Rectangle {
    const WIDTH: f32 = 270.0;

    type Act = Box<dyn Fn()>;

    let output = String::from(output);

    let choices: Vec<(&str, &str, Act)> = vec![
        (icons::IMAGE, t("Choose a wallpaper", "Выбрать обои"), Box::new(move || Panels::show(Panel::Wallpapers, &output))),
        (icons::SHUFFLE, t("Random wallpaper", "Случайные обои"), Box::new(|| {
            Panels::close();
            wallpapers::random();
        })),
        (icons::WIDGETS, t("Arrange widgets", "Расставить виджеты"), Box::new(|| {
            Panels::close();
            widgets::set_editing(true);
        })),
        (icons::TIMER, t("Tools", "Инструменты"), Box::new(|| {
            Panels::close();
            windows::tools::open();
        })),
        (icons::MONITORING, t("Task manager", "Диспетчер задач"), Box::new(|| {
            Panels::close();
            windows::tasks::open();
        })),
        (icons::SETTINGS, t("Settings", "Настройки"), Box::new(|| {
            Panels::close();
            windows::settings::open();
        })),
    ];

    let height = choices.len() as f32 * ROW + 16.0;

    let mut rows: Items = Vec::new();

    for (symbol, label, act) in choices {
        let row = Row::new(children![icon(symbol, 20.0, c.on_surface_variant), text(label, BODY, c.on_surface).elide()])
            .gap(12.0)
            .align(Center)
            .width(Parent);

        rows.push(Box::new(list_row(c, &format!("desktop menu {label}"), false, ROW, row, move |_| act())));
    }

    ui::sheet(c, WIDTH, height, 8.0).radius(24.0).child(Column::new(rows).width(Parent))
}

/// Leaves a submenu. False when there is none to leave.
pub fn back() -> bool {
    Tray::write().trail.pop().is_some()
}

pub fn tray(c: &Scheme) -> Rectangle {
    const WIDTH: f32 = 290.0;

    let tray = Tray::read();

    let Some((item, entries)) = &tray.menu else {
        return ui::sheet(c, WIDTH, 60.0, 8.0);
    };

    let mut entries: &[Entry] = entries;
    let mut title = item.title.as_str();

    for id in &tray.trail {
        if let Some(entry) = entries.iter().find(|entry| entry.id == *id) {
            entries = &entry.children;
            title = &entry.label;
        }
    }

    let inside = !tray.trail.is_empty();

    let heading = Row::new(children![
        icon(if inside { icons::ARROW_BACK } else { icons::MORE_VERT }, 20.0, c.on_surface_variant),
        ui::strong(title, BODY, c.on_surface_variant).elide(),
    ])
    .gap(12.0)
    .align(Center)
    .width(Parent);

    let mut rows: Items = Vec::new();
    let mut height = 16.0;

    if inside {
        rows.push(Box::new(list_row(c, "tray back", false, ROW, heading, |_| {
            back();
        })));

        height += ROW;
    }

    for entry in entries {
        if entry.separator {
            rows.push(Box::new(ui::fill_width(9.0).align_child(Center, Center).child(ui::divider(c))));

            height += 9.0;

            continue;
        }

        height += ROW;

        let ink = if entry.enabled { c.on_surface } else { alpha(c.on_surface, 0.45) };

        let mut row: Items = Vec::new();

        if let Some(checked) = entry.checked {
            let symbol = if checked { icons::CHECK_CIRCLE } else { icons::RADIO_BUTTON_UNCHECKED };

            row.push(Box::new(if checked { icon(symbol, 22.0, c.primary) } else { ui::line_icon(symbol, 22.0, c.outline) }) as Box<dyn Widget>);
        }

        row.push(Box::new(text(entry.label.as_str(), BODY, ink).elide()));

        if !entry.children.is_empty() {
            row.push(Box::new(icon(icons::CHEVRON_RIGHT, 20.0, ink)));
        }

        let (item, id) = (item.clone(), entry.id);
        let (enabled, deeper) = (entry.enabled, !entry.children.is_empty());

        rows.push(Box::new(list_row(
            c,
            &format!("tray entry {id}"),
            false,
            ROW,
            Row::new(row).gap(12.0).align(Center).width(Parent),
            move |_| {
                if !enabled {
                    return;
                }

                if deeper {
                    Tray::write().trail.push(id);

                    return;
                }

                tray::choose(&item, id);

                Panels::close();
            },
        )));
    }

    ui::sheet(c, WIDTH, height, 8.0).radius(24.0).child(Column::new(rows).width(Parent))
}
