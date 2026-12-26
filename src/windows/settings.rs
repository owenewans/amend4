//! Settings. Every change shows and is saved at once.

use amane::{
    Center, Column, Image, Key, Parent, Rectangle, Row, ScrollArea, Service, Stack, Start, TextInput, Widget, Window, children,
    close_window, open_window, window_size,
};

use crate::config::{
    BarItem, BarStyle, Config, Corner, Edge, Gradients, Language, LoadStyle, Mode, Numerals, Pace, Settings, Side, Transition,
};
use crate::i18n::t;
use crate::panels::wallpapers::swatches;
use crate::shell::desktop;
use crate::state::{Panel, Panels, focused_output};
use crate::theme::{SCHEMES, Scheme, Theme, alpha, mix, parse_hex};
use crate::ui::motion::{QUICK, glide};
use crate::ui::{
    self, BODY, Items, Look, SMALL, icon, icons, line_icon, lit, segmented, slider, squeezed, strong, surface, switch, tap, text,
};

const NAME: &str = "settings";

/// The list of pages, and what is left of it in a narrow window.
const SIDEBAR: f32 = 212.0;
const RAIL: f32 = 72.0;

/// Cards stand in as many columns as fit at this width.
const COLUMN: f32 = 420.0;
const WIDEST: f32 = 600.0;
const GAP: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Look,
    Wallpaper,
    Bar,
    Desktop,
    Notifications,
    Weather,
    General,
}

const PAGES: [(Page, &str, &str, &str); 7] = [
    (Page::Look, icons::PALETTE, "Appearance", "Вид"),
    (Page::Wallpaper, icons::IMAGE, "Wallpaper", "Обои"),
    (Page::Bar, icons::TOOLBAR, "Bar", "Панель"),
    (Page::Desktop, icons::WIDGETS, "Desktop", "Рабочий стол"),
    (Page::Notifications, icons::NOTIFICATIONS, "Notifications", "Уведомления"),
    (Page::Weather, icons::PARTLY_CLOUDY_DAY, "Weather", "Погода"),
    (Page::General, icons::TUNE, "General", "Общие"),
];

pub struct Shown {
    page: Page,
}

impl Service for Shown {
    fn new() -> Self {
        Self { page: Page::Look }
    }

    fn listen() {}
}

pub fn open() {
    let settings = Settings::read();

    let fields = [
        ("settings accent", settings.config.theme.accent.clone()),
        ("settings folder", settings.config.wallpaper.folder.clone()),
        ("settings city", settings.config.weather.city.clone()),
        ("settings search", settings.config.search_url.clone()),
        ("settings hook", settings.config.theme.hook.clone()),
    ];

    drop(settings);

    for (field, value) in fields {
        TextInput::set_text(field, &value);
    }

    open_window(NAME, view);
}

pub fn open_at(page: Page) {
    Shown::write().page = page;

    open();
}

pub fn view() -> Window {
    let c = Theme::colors();
    let page = Shown::read().page;

    let (width, height) = match window_size() {
        (width, height) if width > 1.0 => (width, height),
        _ => (900.0, 640.0),
    };

    let narrow = width < 720.0;
    let side = if narrow { RAIL } else { SIDEBAR };

    let mut names: Items = Vec::new();

    for (known, symbol, english, russian) in PAGES {
        let id = format!("settings {known:?}");

        let chosen = known == page;

        let ink = if chosen { c.on_secondary_container } else { c.on_surface_variant };

        let amount = glide(format!("{id} chosen"), if chosen { 1.0 } else { 0.0 }, QUICK);

        let symbol = if chosen { icon(symbol, 24.0, ink) } else { line_icon(symbol, 24.0, ink) };

        let mut inside: Items = vec![Box::new(symbol)];

        if !narrow {
            inside.push(Box::new(strong(t(english, russian), BODY, ink)));
        }

        let row = Rectangle::new()
            .width(side - 24.0)
            .height(48.0)
            .radius(squeezed(&id, 24.0, 14.0))
            .fill(if amount > 0.0 { mix(lit(&id, c.surface_container_low, c.on_surface), c.secondary_container, amount) } else { lit(&id, alpha(c.surface, 0.0), c.on_surface) })
            .padding(amane::Padding { left: 12.0, right: 12.0, ..Default::default() })
            .align_child(Start, Center)
            .child(Row::new(inside).gap(12.0).align(Center));

        names.push(Box::new(tap(row, &id, move || Shown::write().page = known)));
    }

    let sidebar = Rectangle::new().width(side).height(height).padding(amane::Padding { top: 16.0, right: 12.0, bottom: 12.0, left: 12.0 }).child(
        Column::new(names).gap(2.0),
    );

    let room = width - side - GAP;

    let columns = (((room + GAP) / (COLUMN + GAP)).floor() as usize).clamp(1, 3);

    let make = |width: f32| match page {
        Page::Look => look(&c, width),
        Page::Wallpaper => wallpaper(&c, width),
        Page::Bar => bar(&c, width),
        Page::Desktop => desk(&c, width),
        Page::Notifications => notifications(&c, width),
        Page::Weather => weather(&c, width),
        Page::General => general(&c, width),
    };

    // a page with one card has no use for a second column
    let first = make(COLUMN);
    let columns = columns.min(first.len()).max(1);

    let each = ((room - GAP * (columns - 1) as f32) / columns as f32).min(WIDEST).floor();

    let content = flow(&c, make(each), columns, each);

    let total = each * columns as f32 + GAP * (columns - 1) as f32;

    let page = Rectangle::new()
        .width(room)
        .height(height)
        .child(Rectangle::new().width(total).height(height).child(ScrollArea::new(scroll_name(page), content)));

    Window::new()
        .title(t("Settings", "Настройки"))
        .size(1120.0, 720.0)
        .resizable(true)
        .on_key(|key| {
            if key == Key::Escape {
                close_window(NAME);
            }
        })
        .child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(c.surface)
                .child(Row::new(children![sidebar, page])),
        )
}

fn scroll_name(page: Page) -> &'static str {
    match page {
        Page::Look => "settings look",
        Page::Wallpaper => "settings wallpaper",
        Page::Bar => "settings bar",
        Page::Desktop => "settings desktop",
        Page::Notifications => "settings notifications",
        Page::Weather => "settings weather",
        Page::General => "settings general",
    }
}

/// Settings that belong together: one card, with a name unless it is the only one.
struct Section {
    name: &'static str,
    rows: Vec<Rectangle>,
}

fn section(name: &'static str, rows: Vec<Rectangle>) -> Section {
    Section { name, rows }
}

/// Puts each card into the column that is the shortest so far.
fn flow(c: &Scheme, sections: Vec<Section>, columns: usize, width: f32) -> Row {
    const HEADING: f32 = 32.0;

    let mut stacks: Vec<(f32, Items)> = (0..columns).map(|_| (GAP, vec![Box::new(ui::space(1.0, GAP)) as Box<dyn Widget>])).collect();

    for Section { name, rows } in sections {
        let Some((height, items)) = stacks.iter_mut().min_by(|a, b| a.0.total_cmp(&b.0)) else {
            continue;
        };

        if !name.is_empty() {
            let heading = Rectangle::new()
                .width(width)
                .height(HEADING)
                .padding(amane::Padding { left: 4.0, bottom: 6.0, ..Default::default() })
                .align_child(Start, Center)
                .child(strong(name, BODY, c.primary));

            items.push(Box::new(heading));

            *height += HEADING;
        }

        *height += ui::rows_height(&rows) + GAP;

        items.push(Box::new(ui::rows(rows)));
        items.push(Box::new(ui::space(1.0, GAP)));
    }

    let stacks = stacks.into_iter().map(|(_, items)| Box::new(Column::new(items).width(width)) as Box<dyn Widget>);

    Row::new(stacks.collect()).gap(GAP)
}

/// The box a setting stands in.
fn cell(c: &Scheme, height: f32) -> Rectangle {
    ui::fill_width(height)
        .fill(surface::inner(c.surface_container))
        .padding(amane::Padding { left: 18.0, right: 14.0, ..Default::default() })
        .align_child(Start, Center)
}

/// A setting: its name, and the control beside it, or below when they do not fit on one line.
fn line(c: &Scheme, width: f32, name: &str, control: Rectangle) -> Rectangle {
    detailed(c, width, name, "", control)
}

fn detailed(c: &Scheme, width: f32, name: &str, detail: &str, control: Rectangle) -> Rectangle {
    let inside = width - 32.0;

    let title = strong(name, BODY, c.on_surface);

    if ui::width_of(&title) + 16.0 + ui::width_of(&control) <= inside {
        let words = ui::two_lines(c, name, detail);

        return cell(c, if detail.is_empty() { 58.0 } else { 66.0 })
            .child(Row::new(children![words, control]).width(Parent).gap(16.0).align(Center));
    }

    let (title_height, control_height) = (ui::height_of(&title), ui::height_of(&control));

    cell(c, title_height + control_height + 10.0 + 28.0).child(Column::new(children![title, control]).gap(10.0))
}

fn toggle(c: &Scheme, width: f32, id: &str, name: &str, on: bool, change: fn(&mut Config, bool)) -> Rectangle {
    line(c, width, name, switch(c, id, on, move |on| Settings::change(|config| change(config, on))))
}

/// A few choices beside a name.
fn pick<T: Copy + PartialEq + 'static>(
    c: &Scheme,
    width: f32,
    id: &str,
    name: &str,
    list: &[(T, &str)],
    chosen: T,
    change: fn(&mut Config, T),
) -> Rectangle {
    let list: Vec<(T, String)> = list.iter().map(|(value, label)| (*value, String::from(*label))).collect();

    line(c, width, name, segmented(c, id, &list, chosen, move |value| Settings::change(|config| change(config, value))))
}

/// A share from `from` to 100 percent.
fn percent(c: &Scheme, width: f32, id: &'static str, name: &str, value: u8, from: u8, change: fn(&mut Config, u8)) -> Rectangle {
    const NUMBER: f32 = 52.0;

    let long = (width * 0.42).clamp(140.0, 240.0);

    let (low, span) = (f32::from(from), 100.0 - f32::from(from));

    let slider = slider(c, id, (f32::from(value) - low) / span, long, 16.0, move |part| {
        Settings::change(|config| change(config, (low + part * span).round() as u8));
    });

    let number = Rectangle::new()
        .width(NUMBER)
        .height(20.0)
        .align_child(amane::End, Center)
        .child(text(format!("{value}%"), BODY, c.on_surface_variant));

    let control = Rectangle::new()
        .width(long + NUMBER)
        .height(40.0)
        .align_child(Start, Center)
        .child(Row::new(children![slider, number]).align(Center));

    line(c, width, name, control)
}

/// Choices that go on to the next line when they run out of room.
fn options<T: Copy + PartialEq + 'static>(
    c: &Scheme,
    id: &str,
    title: &str,
    list: &[(T, &str)],
    chosen: T,
    width: f32,
    choose: impl Fn(T) + Clone + 'static,
) -> Rectangle {
    const PADDING: f32 = 14.0;
    const GAP: f32 = 6.0;

    let mut rows: Items = Vec::new();
    let mut row: Items = Vec::new();
    let mut used = 0.0;
    let mut height = PADDING * 2.0;

    if !title.is_empty() {
        rows.push(Box::new(ui::fill_width(24.0).padding(amane::Padding { left: 4.0, ..Default::default() }).child(strong(title, BODY, c.on_surface))));

        height += 24.0 + GAP;
    }

    let mut lines = 1.0;

    for (value, label) in list {
        let choose = choose.clone();
        let value = *value;

        let button = ui::choice(c, &format!("{id} {label}"), label, value == chosen, move || choose(value));

        let size = ui::width_of(&button);

        if used + size > width - PADDING * 2.0 && !row.is_empty() {
            rows.push(Box::new(Row::new(std::mem::take(&mut row)).gap(GAP)));

            used = 0.0;
            lines += 1.0;
        }

        used += size + GAP;

        row.push(Box::new(button));
    }

    rows.push(Box::new(Row::new(row).gap(GAP)));

    height += lines * 36.0 + (lines - 1.0) * GAP;

    ui::fill_width(height).fill(surface::inner(c.surface_container)).padding(PADDING).child(Column::new(rows).gap(GAP))
}

fn input(c: &Scheme, id: &'static str, placeholder: &str, width: f32, save: impl Fn(String) + 'static) -> Rectangle {
    ui::field(c, None, width, 40.0, TextInput::new(id).placeholder(placeholder).on_submit(save))
}

/// The width of a field that stands beside its name.
fn beside(width: f32) -> f32 {
    (width * 0.55).min(320.0)
}

fn look(c: &Scheme, width: f32) -> Vec<Section> {
    let settings = Settings::read();
    let config = &settings.config;
    let theme = &config.theme;
    let made_of = &config.surface;

    let mut schemes: Vec<(&'static str, &str)> = vec![("", t("Wallpaper", "Из обоев"))];

    schemes.extend(SCHEMES.iter().map(|(id, name, _)| (*id, *name)));

    let scheme = SCHEMES.iter().map(|(id, ..)| *id).find(|id| *id == theme.scheme).unwrap_or("");

    vec![
        section(t("Colors", "Цвета"), vec![
            pick(
                c,
                width,
                "settings mode",
                t("Theme", "Тема"),
                &[(Mode::Dark, t("Dark", "Тёмная")), (Mode::Light, t("Light", "Светлая"))],
                theme.mode,
                |config, mode| config.theme.mode = mode,
            ),
            cell(c, 68.0).child(swatches(c, "settings", width - 32.0)),
            options(c, "scheme", "", &schemes, scheme, width, |scheme| {
                Settings::change(|config| config.theme.scheme = String::from(scheme));
            }),
            line(
                c,
                width,
                t("Accent", "Акцент"),
                input(c, "settings accent", "#7aa2f7", 150.0, |accent| {
                    if accent.trim().is_empty() || parse_hex(&accent).is_some() {
                        Settings::change(|config| config.theme.accent = String::from(accent.trim()));
                    }
                }),
            ),
            toggle(c, width, "tint icons", t("Tint app icons", "Перекрашивать иконки программ"), config.tint_icons, |config, on| {
                config.tint_icons = on;
            }),
        ]),
        section(t("Surfaces", "Поверхности"), vec![
            pick(
                c,
                width,
                "gradients",
                t("Gradients", "Градиенты"),
                &[
                    (Gradients::Off, t("Off", "Нет")),
                    (Gradients::Weather, t("Weather", "Погода")),
                    (Gradients::Cards, t("All cards", "Все карточки")),
                ],
                made_of.gradients,
                |config, gradients| config.surface.gradients = gradients,
            ),
            percent(c, width, "surface opacity", t("Opacity", "Непрозрачность"), made_of.opacity.max(30), 30, |config, value| {
                config.surface.opacity = value;
            }),
            toggle(c, width, "surface blur", t("Blur", "Размытие"), made_of.blur, |config, on| config.surface.blur = on),
            toggle(c, width, "surface shadows", t("Shadows", "Тени"), made_of.shadows, |config, on| config.surface.shadows = on),
        ]),
        section(t("Motion", "Движение"), vec![
            toggle(c, width, "motion", t("Animations", "Анимации"), config.motion, |config, on| config.motion = on),
            pick(
                c,
                width,
                "pace",
                t("Speed", "Скорость"),
                &[(Pace::Slow, t("Slow", "Медленно")), (Pace::Normal, t("Normal", "Обычно")), (Pace::Fast, t("Fast", "Быстро"))],
                config.pace,
                |config, pace| config.pace = pace,
            ),
            pick(
                c,
                width,
                "waves",
                t("Live widgets", "Живые виджеты"),
                &[
                    ((false, false), t("Off", "Нет")),
                    ((true, false), t("When visible", "Когда видны")),
                    ((true, true), t("Always", "Всегда")),
                ],
                (config.waves, config.waves && config.waves_covered),
                |config, waves| (config.waves, config.waves_covered) = waves,
            ),
        ]),
        section(t("Other apps", "Другие программы"), vec![
            toggle(c, width, "sync apps", t("Follow light and dark", "Следуют за темой"), theme.sync_apps, |config, on| {
                config.theme.sync_apps = on;
            }),
            line(
                c,
                width,
                t("Theme hook", "Команда при смене"),
                input(c, "settings hook", "pkill -USR1 kitty", beside(width), |hook| {
                    Settings::change(|config| config.theme.hook = hook);
                }),
            ),
        ]),
    ]
}

fn wallpaper(c: &Scheme, width: f32) -> Vec<Section> {
    let settings = Settings::read();
    let wallpaper = &settings.config.wallpaper;

    let name = wallpaper.path.rsplit('/').next().unwrap_or("");

    let height = (width * 0.5).min(260.0).floor();

    let choose = ui::button(c, "settings choose", None, t("Change", "Сменить"), Look::Filled, || {
        Panels::show(Panel::Wallpapers, &focused_output());
    });

    let mut current: Vec<Rectangle> = Vec::new();

    if !name.is_empty() {
        current.push(
            ui::fill_width(height).clip().fill(Image::cover(crate::paths::expand(&wallpaper.path)).thumbnail(1200, 600)),
        );
    }

    current.push(line(c, width, if name.is_empty() { t("Wallpaper", "Обои") } else { name }, choose));

    vec![
        section("", current),
        section("", vec![
            line(
                c,
                width,
                t("Folder", "Папка"),
                input(c, "settings folder", "~/Pictures", beside(width), |folder| {
                    Settings::change(|config| config.wallpaper.folder = folder);
                }),
            ),
            options(
                c,
                "transition",
                t("Transition", "Переход"),
                &[
                    (Transition::Grow, t("Circle", "Круг")),
                    (Transition::Fade, t("Fade", "Растворение")),
                    (Transition::Slide, t("Slide", "Сдвиг")),
                    (Transition::None, t("None", "Нет")),
                ],
                wallpaper.transition,
                width,
                |transition| Settings::change(|config| config.wallpaper.transition = transition),
            ),
            options(
                c,
                "rotate",
                t("Shuffle", "Менять каждые"),
                &[
                    (0, t("Never", "Никогда")),
                    (10, t("10 min", "10 мин")),
                    (30, t("30 min", "30 мин")),
                    (60, t("1 h", "1 ч")),
                    (180, t("3 h", "3 ч")),
                ],
                wallpaper.rotate,
                width,
                |minutes| Settings::change(|config| config.wallpaper.rotate = minutes),
            ),
            toggle(c, width, "draw", t("Drawn by amend4", "Рисует amend4"), wallpaper.draw, |config, on| config.wallpaper.draw = on),
        ]),
    ]
}

/// A small drawing of what a bar style looks like.
fn sketch(c: &Scheme, style: BarStyle, name: &str, chosen: bool, width: f32) -> Column {
    const HEIGHT: f32 = 64.0;

    let id = format!("bar style {style:?}");

    let piece = |x: f32, y: f32, w: f32, radius: f32| {
        Rectangle::new().width(w).height(14.0).radius(radius).fill(c.primary).translate(x, y)
    };

    let full = width - 8.0;

    let pieces: Items = match style {
        BarStyle::Hug => vec![
            Box::new(piece(4.0, 4.0, full, 0.0)),
            Box::new(ui::at(4.0, 18.0, ui::boxed(10.0, 10.0, ui::shapes::inner_corner(10.0, ui::shapes::Side::TopLeft, c.primary)))),
            Box::new(ui::at(
                width - 14.0,
                18.0,
                ui::boxed(10.0, 10.0, ui::shapes::inner_corner(10.0, ui::shapes::Side::TopRight, c.primary)),
            )),
        ],
        BarStyle::Panel => vec![Box::new(piece(4.0, 4.0, full, 0.0))],
        BarStyle::Float => vec![Box::new(piece(10.0, 10.0, width - 20.0, 7.0))],
        BarStyle::Islands => vec![
            Box::new(piece(8.0, 7.0, width * 0.24, 7.0)),
            Box::new(piece(width * 0.38, 7.0, width * 0.24, 7.0)),
            Box::new(piece(width * 0.76 - 8.0, 7.0, width * 0.24, 7.0)),
        ],
        BarStyle::Notch => vec![Box::new(
            Rectangle::new()
                .width(width * 0.4)
                .height(16.0)
                .radius_bottom_left(8.0)
                .radius_bottom_right(8.0)
                .fill(c.primary)
                .translate(width * 0.3, 4.0),
        )],
        BarStyle::SplitHug => vec![
            Box::new(Rectangle::new().width(width * 0.3).height(16.0).radius_bottom_right(8.0).fill(c.primary).translate(4.0, 4.0)),
            Box::new(
                Rectangle::new()
                    .width(width * 0.3)
                    .height(16.0)
                    .radius_bottom_left(8.0)
                    .fill(c.primary)
                    .translate(width * 0.7 - 4.0, 4.0),
            ),
        ],
    };

    let screen = Rectangle::new()
        .width(width)
        .height(HEIGHT)
        .radius(14.0)
        .clip()
        .fill(lit(&id, c.surface_container_highest, c.on_surface))
        .border(if chosen { 2.5 } else { 0.0 }, c.primary)
        .child(Stack::new(pieces));

    Column::new(children![
        tap(screen, &id, move || Settings::change(|config| config.bar.style = style)),
        ui::boxed(width, 24.0, text(name, SMALL, if chosen { c.on_surface } else { c.on_surface_variant })),
    ])
    .gap(4.0)
}

fn item_name(item: BarItem) -> &'static str {
    match item {
        BarItem::Launcher => t("Search", "Поиск"),
        BarItem::Workspaces => t("Workspaces", "Рабочие столы"),
        BarItem::ActiveWindow => t("Active program", "Активная программа"),
        BarItem::Weather => t("Weather", "Погода"),
        BarItem::Resources => t("Load", "Нагрузка"),
        BarItem::Media => t("Player", "Плеер"),
        BarItem::Visualizer => t("Visualizer", "Визуализатор"),
        BarItem::Actions => t("Capture tools", "Захват экрана"),
        BarItem::Tray => t("Tray", "Трей"),
        BarItem::Volume => t("Volume", "Громкость"),
        BarItem::Network => t("Network", "Сеть"),
        BarItem::Bluetooth => "Bluetooth",
        BarItem::Battery => t("Battery", "Батарея"),
        BarItem::Clock => t("Clock", "Часы"),
        BarItem::Notifications => t("Notifications", "Уведомления"),
        BarItem::Tools => t("Settings and tools", "Настройки и инструменты"),
        BarItem::Settings => t("Settings", "Настройки"),
        BarItem::Power => t("Power", "Питание"),
    }
}

/// Items that can be switched on and off, and the side they come back to.
const ITEMS: [(BarItem, usize); 14] = [
    (BarItem::ActiveWindow, 0),
    (BarItem::Weather, 0),
    (BarItem::Resources, 0),
    (BarItem::Media, 1),
    (BarItem::Visualizer, 1),
    (BarItem::Actions, 2),
    (BarItem::Tray, 2),
    (BarItem::Network, 2),
    (BarItem::Bluetooth, 2),
    (BarItem::Volume, 2),
    (BarItem::Battery, 2),
    (BarItem::Clock, 2),
    (BarItem::Notifications, 2),
    (BarItem::Power, 2),
];

fn toggle_item(item: BarItem, side: usize, on: bool) {
    Settings::change(|config| {
        let default = crate::config::Bar::default();

        let bar = &mut config.bar;

        if !on {
            for list in [&mut bar.left, &mut bar.center, &mut bar.right] {
                list.retain(|known| *known != item);
            }

            return;
        }

        let (list, order) = match side {
            0 => (&mut bar.left, default.left),
            1 => (&mut bar.center, default.center),
            _ => (&mut bar.right, default.right),
        };

        // goes back next to its old neighbours, or to the end when it never had any
        let place = order.iter().position(|known| *known == item).map_or(list.len(), |at| {
            order[..at].iter().rev().find_map(|before| list.iter().position(|known| known == before)).map_or(0, |at| at + 1)
        });

        list.insert(place, item);
    });
}

/// A number with a button on each side.
fn stepper(c: &Scheme, id: &str, value: u32, range: (u32, u32), change: fn(&mut Config, u32)) -> Rectangle {
    let button = |name: &str, symbol: &str, next: Option<u32>| {
        let ink = if next.is_some() { c.on_surface } else { alpha(c.on_surface, 0.35) };

        let id = format!("{id} {name}");

        let button = Rectangle::new()
            .width(44.0)
            .height(36.0)
            .fill(lit(&id, c.surface_container_highest, ink))
            .align_child(Center, Center)
            .child(icon(symbol, 20.0, ink));

        let button = ui::joined(button, (name == "less", name == "more"), 18.0, squeezed(&id, 6.0, 4.0));

        tap(button, &id, move || {
            if let Some(next) = next {
                Settings::change(|config| change(config, next));
            }
        })
    };

    let less = button("less", icons::REMOVE, (value > range.0).then(|| value - 1));
    let more = button("more", icons::ADD, (value < range.1).then(|| value + 1));

    let number = Rectangle::new()
        .width(44.0)
        .height(36.0)
        .radius(6.0)
        .fill(c.surface_container_highest)
        .align_child(Center, Center)
        .child(strong(value.to_string(), BODY, c.on_surface));

    Rectangle::new().width(136.0).height(36.0).child(Row::new(children![less, number, more]).gap(2.0))
}

fn bar(c: &Scheme, width: f32) -> Vec<Section> {
    let settings = Settings::read();
    let config = &settings.config;
    let bar = &config.bar;

    let styles = [
        (BarStyle::Hug, t("Hug", "Обнимает")),
        (BarStyle::Panel, t("Panel", "Полоса")),
        (BarStyle::Float, t("Float", "Парит")),
        (BarStyle::Islands, t("Islands", "Острова")),
        (BarStyle::Notch, t("Notch", "Вырез")),
        (BarStyle::SplitHug, t("Corners", "Углы")),
    ];

    const APART: f32 = 10.0;

    let across = if width >= 560.0 { 6 } else { 3 };
    let sketch_width = ((width - 32.0 - (across - 1) as f32 * APART) / across as f32).floor();

    let lines: Items = styles
        .chunks(across)
        .map(|styles| {
            let line = styles
                .iter()
                .map(|(style, name)| Box::new(sketch(c, *style, name, bar.style == *style, sketch_width)) as Box<dyn Widget>);

            Box::new(Row::new(line.collect()).gap(APART)) as Box<dyn Widget>
        })
        .collect();

    let count = lines.len() as f32;

    let sketches = ui::fill_width(count * 92.0 + (count - 1.0) * APART + 28.0)
        .fill(surface::inner(c.surface_container))
        .padding(amane::Padding { top: 16.0, right: 16.0, bottom: 12.0, left: 16.0 })
        .child(Column::new(lines).gap(APART));

    let mut items: Vec<Rectangle> = Vec::new();

    for (item, side) in ITEMS {
        let shown = [&bar.left, &bar.center, &bar.right].iter().any(|list| list.contains(&item));

        items.push(line(
            c,
            width,
            item_name(item),
            switch(c, &format!("item {item:?}"), shown, move |on| toggle_item(item, side, on)),
        ));
    }

    vec![
        section(t("Style", "Стиль"), vec![
            sketches,
            pick(
                c,
                width,
                "edge",
                t("Position", "Положение"),
                &[(Edge::Top, t("Top", "Сверху")), (Edge::Bottom, t("Bottom", "Снизу"))],
                bar.edge,
                |config, edge| config.bar.edge = edge,
            ),
            percent(c, width, "bar opacity", t("Opacity", "Непрозрачность"), bar.opacity, 0, |config, value| {
                config.bar.opacity = value;
            }),
            toggle(c, width, "frame", t("Screen frame", "Рамка экрана"), config.frame.width > 0.0, |config, on| {
                config.frame.width = if on { 4.0 } else { 0.0 };
            }),
            toggle(c, width, "labels", t("Tooltips", "Подсказки"), bar.labels, |config, on| config.bar.labels = on),
            toggle(c, width, "date", t("Date", "Дата"), bar.date, |config, on| config.bar.date = on),
        ]),
        section(t("Workspaces", "Рабочие столы"), vec![
            line(
                c,
                width,
                t("Always shown", "Показаны всегда"),
                stepper(c, "workspaces", bar.workspaces, (0, 10), |config, count| config.bar.workspaces = count),
            ),
            pick(
                c,
                width,
                "numerals",
                t("Marks", "Знаки"),
                &[(Numerals::Arabic, "1 2 3"), (Numerals::Dots, "•••"), (Numerals::Kanji, "一二三")],
                bar.numerals,
                |config, numerals| config.bar.numerals = numerals,
            ),
        ]),
        section(t("Items", "Элементы"), items),
    ]
}

fn desk(c: &Scheme, width: f32) -> Vec<Section> {
    let settings = Settings::read();
    let config = &settings.config;

    let mut widgets: Vec<Rectangle> = Vec::new();

    for placement in &config.widgets {
        let kind = placement.kind;

        let switch = switch(c, &format!("shown {kind:?}"), placement.shown, move |_| desktop::toggle_widget(kind));

        widgets.push(line(c, width, desktop::name_of(kind), switch));
    }

    widgets.push(line(
        c,
        width,
        t("Layout", "Расположение"),
        ui::button(c, "settings arrange", None, t("Arrange", "Расставить"), Look::Filled, || {
            close_window(NAME);
            desktop::set_editing(true);
        }),
    ));

    widgets.push(pick(
        c,
        width,
        "load style",
        t("System style", "Вид системы"),
        &[(LoadStyle::Rings, t("Rings", "Кольца")), (LoadStyle::Liquid, t("Liquid", "Жидкость"))],
        config.load_style,
        |config, style| config.load_style = style,
    ));

    let choices = [
        (Corner::Off, t("Off", "Нет")),
        (Corner::Launcher, t("Search", "Поиск")),
        (Corner::Control, t("Controls", "Управление")),
        (Corner::Media, t("Player", "Плеер")),
        (Corner::Wallpapers, t("Wallpapers", "Обои")),
        (Corner::Windows, t("Windows", "Окна")),
    ];

    type Pick = fn(&mut crate::config::Corners) -> &mut Corner;

    let corners: [(&str, &str, Pick); 4] = [
        ("tl", t("Top left", "Слева сверху"), |corners| &mut corners.top_left),
        ("tr", t("Top right", "Справа сверху"), |corners| &mut corners.top_right),
        ("bl", t("Bottom left", "Слева снизу"), |corners| &mut corners.bottom_left),
        ("br", t("Bottom right", "Справа снизу"), |corners| &mut corners.bottom_right),
    ];

    let mut now = config.corners.clone();

    let corners = corners.into_iter().map(|(id, name, pick)| {
        options(c, id, name, &choices, *pick(&mut now), width, move |corner| {
            Settings::change(|config| *pick(&mut config.corners) = corner);
        })
    });

    vec![
        section(t("Widgets", "Виджеты"), widgets),
        section(t("Hot corners", "Активные углы"), corners.collect()),
        section(t("Apps", "Программы"), vec![
            toggle(c, width, "dock", t("Dock", "Док"), config.dock.shown, |config, on| config.dock.shown = on),
        ]),
    ]
}

fn notifications(c: &Scheme, width: f32) -> Vec<Section> {
    let notifications = Settings::read().config.notifications.clone();

    vec![section("", vec![
        toggle(c, width, "settings quiet", t("Do not disturb", "Не беспокоить"), notifications.quiet, |config, on| {
            config.notifications.quiet = on;
        }),
        pick(
            c,
            width,
            "side",
            t("Position", "Положение"),
            &[(Side::Left, t("Left", "Слева")), (Side::Center, t("Center", "По центру")), (Side::Right, t("Right", "Справа"))],
            notifications.side,
            |config, side| config.notifications.side = side,
        ),
        pick(
            c,
            width,
            "seconds",
            t("Duration", "Длительность"),
            &[(3, t("3 s", "3 с")), (5, t("5 s", "5 с")), (8, t("8 s", "8 с")), (15, t("15 s", "15 с"))],
            notifications.seconds,
            |config, seconds| config.notifications.seconds = seconds,
        ),
    ])]
}

fn weather(c: &Scheme, width: f32) -> Vec<Section> {
    let weather = Settings::read().config.weather.clone();
    let state = crate::services::weather::Weather::read().state;

    use crate::services::weather::State;

    let detail = match state {
        State::NotFound => t("Not found", "Не найден"),
        State::Offline => t("No connection", "Нет связи"),
        _ => "",
    };

    vec![section("", vec![
        detailed(
            c,
            width,
            t("City", "Город"),
            detail,
            input(c, "settings city", t("Berlin", "Москва"), beside(width), |city| {
                Settings::change(|config| config.weather.city = String::from(city.trim()));
            }),
        ),
        pick(
            c,
            width,
            "units",
            t("Units", "Единицы"),
            &[(false, "°C"), (true, "°F")],
            weather.fahrenheit,
            |config, fahrenheit| config.weather.fahrenheit = fahrenheit,
        ),
        // the licence of the data asks for it
        fact(c, width, t("Data", "Данные"), "Open-Meteo.com"),
    ])]
}

fn fact(c: &Scheme, width: f32, name: &str, value: &str) -> Rectangle {
    let value = text(value, BODY, c.on_surface_variant);

    line(c, width, name, Rectangle::new().width(ui::width_of(&value) + 1.0).height(ui::height_of(&value)).child(value))
}

fn general(c: &Scheme, width: f32) -> Vec<Section> {
    let settings = Settings::read();
    let config = &settings.config;

    vec![
        section(t("Region", "Регион"), vec![
            pick(
                c,
                width,
                "language",
                t("Language", "Язык"),
                &[(Language::English, "English"), (Language::Russian, "Русский"), (Language::Auto, t("System", "Системный"))],
                config.language,
                |config, language| config.language = language,
            ),
            toggle(c, width, "24h", t("24-hour clock", "24-часовой формат"), config.clock_24h, |config, on| config.clock_24h = on),
            pick(
                c,
                width,
                "monday",
                t("Week starts on", "Начало недели"),
                &[(true, t("Monday", "Понедельник")), (false, t("Sunday", "Воскресенье"))],
                config.monday_first,
                |config, monday| config.monday_first = monday,
            ),
        ]),
        section(t("Online", "Интернет"), vec![
            detailed(
                c,
                width,
                t("Lyrics", "Тексты песен"),
                "lrclib.net",
                switch(c, "lyrics", config.lyrics, |on| Settings::change(|config| config.lyrics = on)),
            ),
            line(
                c,
                width,
                t("Search engine", "Поисковик"),
                input(c, "settings search", "https://duckduckgo.com/?q=", beside(width), |address| {
                    if address.starts_with("https://") {
                        Settings::change(|config| config.search_url = address);
                    }
                }),
            ),
        ]),
        section(t("System", "Система"), vec![
            detailed(
                c,
                width,
                t("Size", "Размер"),
                t("After a restart", "После перезапуска"),
                segmented(
                    c,
                    "scale",
                    &[(0.9, "90%"), (1.0, "100%"), (1.15, "115%"), (1.3, "130%")].map(|(scale, name)| (scale, String::from(name))),
                    config.scale,
                    |scale: f32| Settings::change(|config| config.scale = scale),
                ),
            ),
            fact(c, width, "amend4", env!("CARGO_PKG_VERSION")),
        ]),
    ]
}
