//! The desktop's right-click menu, and the menus of tray items.

use std::rc::Rc;

use amane::{Rectangle, Service};

use crate::config::{Edge, Mode, Settings};
use crate::i18n::t;
use crate::services::capture::{self, Recording, Shot};
use crate::services::tray::{self, Entry as TrayEntry, Tray};
use crate::services::wallpapers;
use crate::services::own_symbol;
use crate::services::windows::{close, focus};
use crate::shell::{arrange, desktop as widgets, dock, frame};
use crate::state::{Panel, Panels};
use crate::theme::Scheme;
use crate::ui::icons;
use crate::ui::menu::{Entry, Quick, Tail, menu};
use crate::windows;

const LEAST: f32 = 236.0;

/// Closes the menu before doing what it was opened for.
fn then(act: impl Fn() + 'static) -> impl Fn() + 'static {
    move || {
        Panels::close();

        act();
    }
}

pub fn desktop(c: &Scheme, output: &str) -> Rectangle {
    let show = |panel: Panel| {
        let output = String::from(output);

        move || Panels::show(panel, &output)
    };

    let dark = Settings::read().config.theme.mode == Mode::Dark;

    let quick = vec![
        Quick { symbol: icons::PHOTO_CAMERA, on: false, act: Box::new(then(|| capture::screenshot(Shot::Region))) },
        Quick {
            symbol: icons::VIDEOCAM,
            on: Recording::read().active(),
            act: Box::new(then(|| capture::toggle_recording(false))),
        },
        Quick { symbol: icons::COLORIZE, on: false, act: Box::new(then(capture::pick_color)) },
        Quick {
            symbol: icons::DARK_MODE,
            on: dark,
            act: Box::new(move || {
                Settings::change(|config| config.theme.mode = if dark { Mode::Light } else { Mode::Dark });
            }),
        },
    ];

    let groups = vec![
        vec![
            Entry::new(icons::IMAGE, t("Wallpaper", "Обои"), show(Panel::Wallpapers))
                .tail(Tail::Button(icons::SHUFFLE, Rc::new(wallpapers::random))),
            Entry::new(icons::WIDGETS, t("Widgets", "Виджеты"), then(|| widgets::set_editing(true))),
        ],
        vec![
            Entry::new(icons::TIMER, t("Tools", "Инструменты"), then(windows::tools::open)),
            Entry::new(icons::MONITORING, t("Task manager", "Диспетчер задач"), then(windows::tasks::open)),
            Entry::new(icons::SETTINGS, t("Settings", "Настройки"), then(windows::settings::open)),
        ],
        vec![Entry::new(icons::POWER_SETTINGS_NEW, t("Power", "Питание"), show(Panel::Power))],
    ];

    menu(c, LEAST, quick, groups)
}

/// What a right click between the items of the bar opens.
pub fn bar(c: &Scheme, _: &str) -> Rectangle {
    let config = Settings::read().config.clone();

    let bottom = config.bar.edge == Edge::Bottom;
    let bordered = config.frame.width > 0.0;

    let (symbol, name) = if bottom {
        (icons::VERTICAL_ALIGN_TOP, t("Move to the top", "Перенести наверх"))
    } else {
        (icons::VERTICAL_ALIGN_BOTTOM, t("Move to the bottom", "Перенести вниз"))
    };

    let groups = vec![
        vec![
            Entry::new(icons::DASHBOARD_CUSTOMIZE, t("Arrange", "Расставить"), then(|| arrange::set(true))),
            Entry::new(symbol, name, then(move || {
                Settings::change(|config| config.bar.edge = if bottom { Edge::Top } else { Edge::Bottom });
            })),
            Entry::new(icons::BORDER_OUTER, t("Screen border", "Обводка экрана"), move || {
                Settings::change(|config| config.frame.width = if bordered { 0.0 } else { frame::USUAL });
            })
            .tail(Tail::Check(bordered)),
        ],
        vec![Entry::new(icons::SETTINGS, t("Settings", "Настройки"), then(|| windows::settings::open_at(windows::settings::Page::Bar)))],
    ];

    menu(c, LEAST, Vec::new(), groups)
}

/// What a right click on a program in the dock opens: its windows, and what can be done with it.
pub fn dock(c: &Scheme, app: &'static str) -> Rectangle {
    if app.is_empty() {
        return dock_itself(c);
    }

    let windows = dock::windows_of(app);
    let pinned = dock::is_pinned(app);

    let several = windows.len() > 1;

    let list = windows.iter().take(8).map(|window| {
        let (id, other) = (window.id.clone(), window.id.clone());

        let title = if window.title.is_empty() { window.app.as_str() } else { window.title.as_str() };

        let mut entry = Entry::new(if window.focused { icons::CHECK } else { icons::WEB_ASSET }, title, then(move || focus(&id)));

        entry.id = format!("dock window {}", window.id);

        entry.tail(Tail::Button(icons::CLOSE, Rc::new(move || close(&other))))
    });

    let (symbol, name) =
        if pinned { (icons::KEEP_OFF, t("Unpin", "Открепить")) } else { (icons::KEEP, t("Pin", "Закрепить")) };

    let open = match windows.len() {
        0 => Some((icons::OPEN_IN_NEW, t("Open", "Открыть"))),
        // there is only one of each of ours
        _ if own_symbol(app).is_some() => None,
        _ => Some((icons::ADD, t("New window", "Новое окно"))),
    };

    let mut last: Vec<Entry> = open.map(|(symbol, name)| Entry::new(symbol, name, then(move || dock::launch(app)))).into_iter().collect();

    last.push(Entry::new(symbol, name, then(move || dock::pin(app, !pinned))));

    if several {
        last.push(Entry::new(icons::CANCEL, t("Close all", "Закрыть все"), then(move || dock::close_all(app))));
    }

    menu(c, LEAST, Vec::new(), vec![list.collect(), last])
}

/// What a right click beside the programs opens.
fn dock_itself(c: &Scheme) -> Rectangle {
    let hides = Settings::read().config.dock.hide;

    let hide = Entry::new(
        icons::VISIBILITY_OFF,
        t("Hide by itself", "Скрывать"),
        then(move || Settings::change(|config| config.dock.hide = !hides)),
    )
    .tail(Tail::Check(hides));

    let settings = Entry::new(icons::SETTINGS, t("Settings", "Настройки"), then(|| crate::windows::settings::open_at(crate::windows::settings::Page::Dock)));

    menu(c, LEAST, Vec::new(), vec![vec![hide], vec![settings]])
}

/// Leaves a submenu. False when there is none to leave.
pub fn back() -> bool {
    Tray::write().trail.pop().is_some()
}

pub fn tray(c: &Scheme) -> Rectangle {
    let tray = Tray::read();

    let Some((item, entries)) = &tray.menu else {
        return menu(c, LEAST, Vec::new(), Vec::new());
    };

    let mut entries: &[TrayEntry] = entries;
    let mut title = "";

    for id in &tray.trail {
        if let Some(entry) = entries.iter().find(|entry| entry.id == *id) {
            entries = &entry.children;
            title = &entry.label;
        }
    }

    let mut groups: Vec<Vec<Entry>> = Vec::new();

    if !tray.trail.is_empty() {
        groups.push(vec![Entry::new(icons::ARROW_BACK, title, || {
            back();
        })]);
    }

    // the program's separators become the gaps between groups
    for part in entries.split(|entry| entry.separator) {
        groups.push(part.iter().map(|entry| tray_row(item, entry)).collect());
    }

    menu(c, LEAST, Vec::new(), groups)
}

fn tray_row(item: &tray::Item, entry: &TrayEntry) -> Entry {
    let (item, id) = (item.clone(), entry.id);
    let deeper = !entry.children.is_empty();

    let row = Entry::bare(format!("tray entry {id}"), &entry.label, move || {
        if deeper {
            Tray::write().trail.push(id);

            return;
        }

        tray::choose(&item, id);

        Panels::close();
    });

    let tail = match entry.checked {
        Some(checked) => Tail::Check(checked),
        None if deeper => Tail::Deeper,
        None => Tail::None,
    };

    row.tail(tail).enabled(entry.enabled)
}
