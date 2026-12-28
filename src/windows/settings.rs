//! Settings. Every change shows and is saved at once.

use std::sync::LazyLock;

use amane::{
    Center, Color, Column, End, Full, Image, Key, Padding, Parent, Rectangle, Row, ScrollArea, Service, Stack, Start, TextInput,
    Widget, Window, children, close_window, open_window, window_size,
};
use serde_json::json;

use crate::config::{
    BarStyle, Config, Corner, Corners, Edge, FrameColor, Gradients, Language, LoadStyle, Mode, Numerals, Pace, Settings, Side,
    Transition, keep,
};
use crate::i18n::t;
use crate::panels::wallpapers::{seeds, swatches, variant_name};
use crate::plugins::{self, ChoiceKind, Plugins, State as Running};
use crate::services::quote;
use crate::services::wallpapers::random;
use crate::shell::{arrange, desktop, frame};
use crate::state::{Panel, Panels, focused_output};
use crate::theme::{SCHEMES, Scheme, Theme, alpha, mix, parse_hex, ready_made};
use crate::ui::motion::{QUICK, glide, spring};
use crate::ui::{
    self, BODY, Items, Look, SMALL, icon, icons, line_icon, lit, segmented, slider, squeezed, strong, surface, switch, tap, text,
    width_of,
};

const NAME: &str = "settings";

/// The list of pages, and what is left of it in a narrow window.
const SIDEBAR: f32 = 264.0;
const RAIL: f32 = 76.0;

/// Lines longer than this are hard to follow from the name to the control.
const WIDEST: f32 = 720.0;

const EDGE: f32 = 20.0;

/// The height of a row, and the room at its ends.
const ROW: f32 = 60.0;
const PAD: f32 = 16.0;

/// Where the text of a row starts, after its symbol.
const TEXT: f32 = 24.0 + 16.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Style,
    Surfaces,
    Bar,
    Desktop,
    Dock,
    Notifications,
    Capture,
    Plugins,
    General,
}

const PAGES: [(Page, &str, &str, &str); 9] = [
    (Page::Style, icons::PALETTE, "Wallpaper and colors", "Обои и цвета"),
    (Page::Surfaces, icons::ANIMATION, "Surfaces and motion", "Поверхности и движение"),
    (Page::Bar, icons::TOOLBAR, "Bar and border", "Панель и обводка"),
    (Page::Desktop, icons::WIDGETS, "Desktop", "Рабочий стол"),
    (Page::Dock, icons::DOCK_TO_BOTTOM, "Dock", "Док"),
    (Page::Notifications, icons::NOTIFICATIONS, "Notifications", "Уведомления"),
    (Page::Capture, icons::SCREENSHOT_REGION, "Screenshots", "Снимки экрана"),
    (Page::Plugins, icons::EXTENSION, "Plugins", "Плагины"),
    (Page::General, icons::TUNE, "General", "Общие"),
];

/// Pages that are about the same thing stand together in the list.
const GROUPS: [usize; 4] = [2, 3, 2, 2];

pub struct Shown {
    page: Page,
    query: String,
    /// The corner of the screen whose action is being chosen.
    corner: usize,
}

impl Service for Shown {
    fn new() -> Self {
        Self { page: Page::Style, query: String::new(), corner: 0 }
    }

    fn listen() {}
}

pub fn open() {
    let settings = Settings::read();
    let config = &settings.config;

    let fields = [
        ("settings accent", config.theme.accent.clone()),
        ("settings folder", config.wallpaper.folder.clone()),
        ("settings city", config.weather.city.clone()),
        ("settings search", config.search_url.clone()),
        ("settings hook", config.theme.hook.clone()),
        ("settings shots", config.capture.folder.clone()),
        ("settings videos", config.capture.videos.clone()),
        ("settings find", String::new()),
    ];

    drop(settings);

    for (field, value) in fields {
        TextInput::set_text(field, &value);
    }

    for plugin in &Plugins::read().list {
        for option in plugin.options.iter().filter(|option| option.kind == ChoiceKind::Text) {
            TextInput::set_text(option_field(&plugin.name, &option.id), plugins::option(&plugin.name, option).as_str().unwrap_or(""));
        }
    }

    Shown::write().query.clear();

    open_window(NAME, view);
}

pub fn open_at(page: Page) {
    Shown::write().page = page;

    open();
}

pub fn view() -> Window {
    let c = Theme::colors();
    let shown = Shown::read();

    let (width, height) = match window_size() {
        (width, height) if width > 1.0 => (width, height),
        _ => (1040.0, 740.0),
    };

    let narrow = width < 760.0;
    let side = if narrow { RAIL } else { SIDEBAR };

    let room = width - side;
    let inside = (room - EDGE * 2.0).min(WIDEST);

    let searching = !shown.query.is_empty() && !narrow;

    let pen = Pen { c: &c, width: inside };

    let (title, sections) = if searching {
        (t("Search", "Поиск"), found(pen, &shown.query))
    } else {
        let name = PAGES.iter().find(|(page, ..)| *page == shown.page).map_or("", |(_, _, english, russian)| t(english, russian));

        (name, page(pen, shown.page))
    };

    let mut parts: Items = vec![Box::new(
        Rectangle::new()
            .width(inside)
            .height(64.0)
            .padding(Padding { left: 4.0, top: 10.0, ..Default::default() })
            .align_child(Start, Center)
            .child(strong(title, 26.0, c.on_surface)),
    )];

    if sections.is_empty() {
        parts.push(Box::new(ui::boxed(inside, 240.0, ui::empty(&c, icons::SEARCH_OFF, t("Nothing found", "Ничего не найдено"), ""))));
    }

    for Section { name, rows } in sections {
        if !name.is_empty() {
            parts.push(Box::new(
                Rectangle::new()
                    .width(inside)
                    .height(34.0)
                    .padding(Padding { left: 4.0, bottom: 6.0, ..Default::default() })
                    .align_child(Start, End)
                    .child(strong(name, 14.0, c.primary)),
            ));
        }

        parts.push(Box::new(ui::rows(rows.into_iter().map(|part| part.body).collect())));
        parts.push(Box::new(ui::space(1.0, 12.0)));
    }

    parts.push(Box::new(ui::space(1.0, EDGE - 12.0)));

    let scroll = if searching { "settings found" } else { keep(&format!("settings page {:?}", shown.page)) };

    let content = Rectangle::new().width(room).height(height).align_child(Center, Start).child(
        Rectangle::new().width(inside).height(height).child(ScrollArea::new(scroll, Column::new(parts).width(Parent))),
    );

    let sidebar = sidebar(&c, &shown, side, height, narrow, searching);

    Window::new()
        .title(t("Settings", "Настройки"))
        .size(1040.0, 740.0)
        .resizable(true)
        .on_key(|key| {
            if key == Key::Escape {
                close_window(NAME);
            }
        })
        .child(Rectangle::new().width(Parent).height(Parent).fill(c.surface).child(Row::new(children![sidebar, content])))
}

fn sidebar(c: &Scheme, shown: &Shown, side: f32, height: f32, narrow: bool, searching: bool) -> Rectangle {
    const BADGE: f32 = 36.0;
    const TALL: f32 = 56.0;

    let inside = side - 24.0;

    // each page keeps its colour, so it is found before its name is read
    let colors = [
        (c.primary_container, c.on_primary_container),
        (c.tertiary_container, c.on_tertiary_container),
        (c.secondary_container, c.on_secondary_container),
    ];

    let mut parts: Items = vec![Box::new(ui::space(1.0, 16.0))];

    if !narrow {
        let input = TextInput::new("settings find")
            .placeholder(t("Search", "Поиск"))
            .on_change(|query| Shown::write().query = query.trim().to_lowercase());

        parts.push(Box::new(ui::field(c, Some(icons::SEARCH), inside, 48.0, input)));
        parts.push(Box::new(ui::space(1.0, 12.0)));
    }

    let mut index = 0;

    for count in GROUPS {
        let rows = PAGES[index..index + count].iter().enumerate().map(|(place, (known, symbol, english, russian))| {
            let known = *known;

            let id = format!("settings {known:?}");

            let chosen = known == shown.page && !searching;

            let part = glide(format!("{id} chosen"), if chosen { 1.0 } else { 0.0 }, QUICK);

            let (fill, ink) = colors[(index + place) % colors.len()];

            let badge = Rectangle::new()
                .width(BADGE)
                .height(BADGE)
                .radius(Full)
                .fill(mix(fill, c.primary, part))
                .align_child(Center, Center)
                .child(icon(symbol, 20.0, mix(ink, c.on_primary, part)));

            let mut row: Items = vec![Box::new(badge)];

            if !narrow {
                row.push(Box::new(strong(t(english, russian), BODY, mix(c.on_surface, c.on_secondary_container, part)).elide()));
            }

            let base = mix(surface::inner(c.surface_container), c.secondary_container, part);

            let body = ui::fill_width(TALL)
                .fill(lit(&id, base, c.on_surface))
                .padding(Padding { left: if narrow { (inside - BADGE) / 2.0 } else { 12.0 }, right: 10.0, ..Default::default() })
                .align_child(Start, Center)
                .child(Row::new(row).gap(12.0).align(Center).width(Parent));

            tap(body, &id, move || {
                TextInput::set_text("settings find", "");

                let mut shown = Shown::write();

                shown.page = known;
                shown.query.clear();
            })
        });

        parts.push(Box::new(ui::rows(rows.collect())));
        parts.push(Box::new(ui::space(1.0, 10.0)));

        index += count;
    }

    Rectangle::new()
        .width(side)
        .height(height)
        .padding(Padding { left: 16.0, right: 8.0, ..Default::default() })
        .child(ScrollArea::new("settings pages", Column::new(parts).width(Parent)))
}

/// A row, with the words the search finds it by.
struct Part {
    words: String,
    body: Rectangle,
}

/// Settings that belong together.
struct Section {
    name: &'static str,
    rows: Vec<Part>,
}

fn section(name: &'static str, rows: Vec<Part>) -> Section {
    Section { name, rows }
}

fn page(pen: Pen, page: Page) -> Vec<Section> {
    match page {
        Page::Style => style(pen),
        Page::Surfaces => surfaces(pen),
        Page::Bar => bar(pen),
        Page::Desktop => desk(pen),
        Page::Dock => dock(pen),
        Page::Notifications => notifications(pen),
        Page::Capture => capture(pen),
        Page::Plugins => plugged(pen),
        Page::General => general(pen),
    }
}

/// The rows of all pages that fit what was typed, under the names of their pages.
fn found(pen: Pen, query: &str) -> Vec<Section> {
    PAGES
        .iter()
        .filter_map(|(known, _, english, russian)| {
            let name = t(english, russian);

            let whole = name.to_lowercase().contains(query);

            let rows: Vec<Part> = page(pen, *known)
                .into_iter()
                .flat_map(|section| {
                    let whole = whole || section.name.to_lowercase().contains(query);

                    section.rows.into_iter().filter(move |part| {
                        !part.words.is_empty() && (whole || part.words.to_lowercase().contains(query))
                    })
                })
                .collect();

            (!rows.is_empty()).then_some(Section { name, rows })
        })
        .collect()
}

/// What rows are drawn with, and how wide.
#[derive(Clone, Copy)]
struct Pen<'a> {
    c: &'a Scheme,
    width: f32,
}

type Edit<T> = fn(&mut Config, T);

impl Pen<'_> {
    /// The box a setting stands in.
    fn cell(self, height: f32) -> Rectangle {
        ui::fill_width(height)
            .fill(surface::inner(self.c.surface_container))
            .padding(Padding { left: PAD, right: PAD, ..Default::default() })
            .align_child(Start, Center)
    }

    /// The symbol and the name of a setting, with something small under it when there is any.
    fn words(self, symbol: &str, name: &str, detail: &str, width: f32) -> Rectangle {
        Rectangle::new().width(width).height(44.0).align_child(Start, Center).child(
            Row::new(children![
                Rectangle::new().width(24.0).height(24.0).align_child(Center, Center).child(line_icon(symbol, 24.0, self.c.on_surface_variant)),
                Rectangle::new()
                    .width((width - TEXT).max(0.0))
                    .height(44.0)
                    .align_child(Start, Center)
                    .child(ui::two_lines(self.c, name, detail)),
            ])
            .gap(TEXT - 24.0)
            .align(Center),
        )
    }

    /// A setting: its name, and the control beside it, or below when they do not fit on one line.
    fn line(self, symbol: &str, name: &str, control: Rectangle) -> Part {
        self.detailed(symbol, name, "", control)
    }

    fn detailed(self, symbol: &str, name: &str, detail: &str, control: Rectangle) -> Part {
        let inside = self.width - PAD * 2.0;

        let (wide, tall) = (width_of(&control), ui::height_of(&control));

        let least = TEXT + width_of(&strong(name, BODY, self.c.on_surface)).max(width_of(&text(detail, SMALL, self.c.on_surface))) + 16.0;

        let body = if least + wide <= inside {
            self.cell(ROW).child(Row::new(children![self.words(symbol, name, detail, inside - wide), control]).align(Center))
        } else {
            self.cell(44.0 + tall + 8.0 + 14.0).child(
                Column::new(children![
                    self.words(symbol, name, detail, inside),
                    Rectangle::new()
                        .width(inside)
                        .height(tall)
                        .padding(Padding { left: if TEXT + wide <= inside { TEXT } else { 0.0 }, ..Default::default() })
                        .child(control),
                ])
                .gap(2.0),
            )
        };

        Part { words: format!("{name} {detail}"), body }
    }

    /// A row that is a switch as a whole.
    fn toggle(self, id: &str, symbol: &str, name: &str, on: bool, change: Edit<bool>) -> Part {
        self.switched(id, symbol, name, "", on, move |on| Settings::change(|config| change(config, on)))
    }

    fn switched(self, id: &str, symbol: &str, name: &str, detail: &str, on: bool, change: impl Fn(bool) + Clone + 'static) -> Part {
        let row = format!("row {id}");

        let toggle = change.clone();

        let Part { words, body } = self.detailed(symbol, name, detail, switch(self.c, id, on, change));

        let body = body.fill(lit(&row, surface::inner(self.c.surface_container), self.c.on_surface));

        Part { words, body: tap(body, &row, move || toggle(!on)) }
    }

    /// A few choices beside a name.
    fn pick<T: Copy + PartialEq + 'static>(self, id: &str, symbol: &str, name: &str, list: &[(T, &str)], chosen: T, change: Edit<T>) -> Part {
        let list: Vec<(T, String)> = list.iter().map(|(value, label)| (*value, String::from(*label))).collect();

        self.line(symbol, name, segmented(self.c, id, &list, chosen, move |value| Settings::change(|config| change(config, value))))
    }

    /// A number between two others.
    fn number(
        self,
        id: &'static str,
        symbol: &str,
        name: &str,
        (value, least, most): (f32, f32, f32),
        unit: &str,
        change: impl Fn(f32) + Clone + 'static,
    ) -> Part {
        const NUMBER: f32 = 64.0;

        let long = ((self.width - PAD * 2.0) * 0.4).clamp(140.0, 280.0);

        let slider = slider(self.c, id, (value - least) / (most - least), long, 16.0, move |part| change(least + part * (most - least)));

        let number = Rectangle::new()
            .width(NUMBER)
            .height(20.0)
            .align_child(End, Center)
            .child(strong(format!("{value:.0}{unit}"), BODY, self.c.on_surface_variant));

        let control =
            Rectangle::new().width(long + NUMBER).height(40.0).align_child(Start, Center).child(Row::new(children![slider, number]).align(Center));

        self.line(symbol, name, control)
    }

    fn percent(self, id: &'static str, symbol: &str, name: &str, value: u8, from: u8, change: Edit<u8>) -> Part {
        self.number(id, symbol, name, (f32::from(value), f32::from(from), 100.0), "%", move |value| {
            Settings::change(|config| change(config, value.round() as u8));
        })
    }

    /// Choices that go on to the next line when they run out of room.
    fn options<T: Copy + PartialEq + 'static>(
        self,
        id: &str,
        symbol: &str,
        name: &str,
        list: &[(T, &str)],
        chosen: T,
        choose: impl Fn(T) + Clone + 'static,
    ) -> Part {
        let chips = list
            .iter()
            .map(|(value, label)| {
                let (choose, value) = (choose.clone(), *value);

                ui::choice(self.c, &format!("{id} {label}"), label, value == chosen, move || choose(value))
            })
            .collect();

        self.chips(symbol, name, chips)
    }

    fn chips(self, symbol: &str, name: &str, chips: Vec<Rectangle>) -> Part {
        const GAP: f32 = 6.0;

        let inside = self.width - PAD * 2.0 - TEXT;

        let mut lines: Vec<(Items, f32)> = vec![(Vec::new(), 0.0)];

        for chip in chips {
            let size = width_of(&chip);

            if lines.last().is_some_and(|(line, used)| !line.is_empty() && used + size > inside) {
                lines.push((Vec::new(), 0.0));
            }

            if let Some((line, used)) = lines.last_mut() {
                line.push(Box::new(chip));

                *used += size + GAP;
            }
        }

        let tall = lines.len() as f32 * (36.0 + GAP) - GAP;

        let lines = lines.into_iter().map(|(line, _)| Box::new(Row::new(line).gap(GAP)) as Box<dyn Widget>);

        let body = self.cell(44.0 + tall + 24.0).child(
            Column::new(children![
                self.words(symbol, name, "", self.width - PAD * 2.0),
                Rectangle::new()
                    .width(self.width - PAD * 2.0)
                    .height(tall)
                    .padding(Padding { left: TEXT, ..Default::default() })
                    .child(Column::new(lines.collect()).gap(GAP)),
            ])
            .gap(4.0),
        );

        Part { words: String::from(name), body }
    }

    fn input(self, id: &'static str, placeholder: &str, width: f32, save: impl Fn(String) + 'static) -> Rectangle {
        ui::field(self.c, None, width, 40.0, TextInput::new(id).placeholder(placeholder).on_submit(save))
    }

    /// The width of a field that stands beside its name.
    fn beside(self) -> f32 {
        (self.width * 0.5).min(320.0)
    }

    /// Something that is only told.
    fn fact(self, symbol: &str, name: &str, value: &str) -> Part {
        let value = text(value, BODY, self.c.on_surface_variant);

        self.line(symbol, name, Rectangle::new().width(width_of(&value) + 1.0).height(ui::height_of(&value)).child(value))
    }

    fn button(self, id: &str, symbol: &str, name: &str, label: &str, look: Look, act: impl Fn() + 'static) -> Part {
        self.line(symbol, name, ui::button(self.c, id, None, label, look, act))
    }
}

/// The colours of the ready-made schemes, for the dots on their chips.
static READY: LazyLock<Vec<(&str, &str, [Color; 3])>> = LazyLock::new(|| {
    SCHEMES
        .iter()
        .filter_map(|(id, name, _)| {
            let scheme = ready_made(id, Mode::Dark)?;

            Some((*id, *name, [scheme.primary, scheme.secondary, scheme.tertiary]))
        })
        .collect()
});

/// The wallpaper as it is, with what can be done to it lying on it.
fn picture(pen: Pen, path: &str) -> Part {
    let c = pen.c;

    let height = (pen.width * 0.4).min(280.0).floor();

    let change = ui::button(c, "settings choose", Some(icons::IMAGE), t("Change", "Сменить"), Look::Filled, || {
        Panels::show(Panel::Wallpapers, &focused_output());
    });

    let shuffle = ui::icon_button(c, "settings shuffle", icons::SHUFFLE, 40.0, Look::Tonal, random);

    let buttons = Row::new(children![shuffle, change]).gap(8.0);

    let body = ui::fill_width(height).clip().padding(14.0).align_child(End, End).child(buttons);

    let body = if path.is_empty() {
        body.fill(c.surface_container_high)
    } else {
        body.fill(Image::cover(crate::paths::expand(path)).thumbnail(1440, 580))
    };

    Part { words: String::from(t("Wallpaper", "Обои")), body }
}

/// Dark or light, as two large buttons in the colours they would bring.
fn modes(pen: Pen, mode: Mode) -> Part {
    const TALL: f32 = 72.0;

    let c = pen.c;

    let each = ((pen.width - PAD * 2.0 - 8.0) / 2.0).floor();

    let buttons = [(Mode::Light, icons::LIGHT_MODE, t("Light", "Светлая")), (Mode::Dark, icons::DARK_MODE, t("Dark", "Тёмная"))].map(
        |(known, symbol, name)| {
            let id = format!("settings mode {known:?}");

            let part = glide(format!("{id} chosen"), if known == mode { 1.0 } else { 0.0 }, QUICK);
            let shape = spring(format!("{id} shape"), if known == mode { 1.0 } else { 0.0 });

            let ink = mix(c.on_surface_variant, c.on_primary, part);

            let button = Rectangle::new()
                .width(each)
                .height(TALL)
                .radius(squeezed(&id, 16.0 + 20.0 * shape, 12.0))
                .fill(lit(&id, mix(c.surface_container_highest, c.primary, part), ink))
                .align_child(Center, Center)
                .child(Row::new(children![icon(symbol, 26.0, ink), strong(name, BODY, ink)]).gap(12.0).align(Center));

            Box::new(tap(button, &id, move || Settings::change(|config| config.theme.mode = known))) as Box<dyn Widget>
        },
    );

    Part {
        words: String::from(t("Theme dark light", "Тема тёмная светлая")),
        body: pen.cell(TALL + PAD * 2.0).child(Row::new(Vec::from(buttons)).gap(8.0)),
    }
}

fn style(pen: Pen) -> Vec<Section> {
    let c = pen.c;

    let settings = Settings::read();
    let config = &settings.config;
    let (theme, wallpaper) = (&config.theme, &config.wallpaper);

    let mut colors = vec![modes(pen, theme.mode)];

    if let Some(seeds) = seeds("settings") {
        let wide = width_of(&seeds);

        colors.push(pen.line(
            icons::COLORIZE,
            t("From the wallpaper", "Из обоев"),
            Rectangle::new().width(wide).height(40.0).child(seeds),
        ));
    }

    let inside = pen.width - PAD * 2.0;

    let palettes = swatches(c, "settings", inside - TEXT);

    colors.push(Part {
        words: String::from(t("Palette", "Палитра")),
        body: pen.cell(44.0 + 40.0 + 24.0).child(
            Column::new(children![
                pen.words(icons::FORMAT_PAINT, t("Palette", "Палитра"), if theme.scheme.is_empty() { variant_name(theme.variant) } else { "" }, inside),
                Rectangle::new().width(inside).height(40.0).padding(Padding { left: TEXT, ..Default::default() }).child(palettes),
            ])
            .gap(4.0),
        ),
    });

    let chips = READY
        .iter()
        .map(|(id, name, dots)| {
            let chosen = theme.scheme == *id;
            let ready = *id;

            scheme_chip(c, name, *dots, chosen, move || {
                Settings::change(|config| config.theme.scheme = if chosen { String::new() } else { String::from(ready) });
            })
        })
        .collect();

    colors.push(pen.chips(icons::CONTRAST, t("Ready-made", "Готовые"), chips));

    colors.push(pen.line(
        icons::EDIT,
        t("Accent", "Акцент"),
        pen.input("settings accent", "#7aa2f7", 150.0, |accent| {
            if accent.trim().is_empty() || parse_hex(&accent).is_some() {
                Settings::change(|config| {
                    config.theme.accent = String::from(accent.trim());

                    // a scheme has its own accent, and nothing would be seen of this one
                    config.theme.scheme.clear();
                });
            }
        }),
    ));

    colors.push(pen.toggle("tint icons", icons::APPS, t("Tint app icons", "Перекрашивать иконки программ"), config.tint_icons, |config, on| {
        config.tint_icons = on;
    }));

    vec![
        section("", vec![picture(pen, &wallpaper.path)]),
        section(t("Colors", "Цвета"), colors),
        section(t("Wallpaper", "Обои"), vec![
            pen.line(
                icons::FOLDER,
                t("Folder", "Папка"),
                pen.input("settings folder", "~/Pictures", pen.beside(), |folder| Settings::change(|config| config.wallpaper.folder = folder)),
            ),
            pen.pick(
                "transition",
                icons::ANIMATION,
                t("Transition", "Переход"),
                &[
                    (Transition::Grow, t("Circle", "Круг")),
                    (Transition::Fade, t("Fade", "Растворение")),
                    (Transition::Slide, t("Slide", "Сдвиг")),
                    (Transition::None, t("None", "Нет")),
                ],
                wallpaper.transition,
                |config, transition| config.wallpaper.transition = transition,
            ),
            pen.pick(
                "rotate",
                icons::SHUFFLE,
                t("Shuffle every", "Менять каждые"),
                &[
                    (0, t("Never", "Никогда")),
                    (10, t("10 min", "10 мин")),
                    (30, t("30 min", "30 мин")),
                    (60, t("1 h", "1 ч")),
                    (180, t("3 h", "3 ч")),
                ],
                wallpaper.rotate,
                |config, minutes| config.wallpaper.rotate = minutes,
            ),
            pen.toggle("draw", icons::WALLPAPER, t("Drawn by amend4", "Рисует amend4"), wallpaper.draw, |config, on| {
                config.wallpaper.draw = on;
            }),
        ]),
        section(t("Other apps", "Другие программы"), vec![
            pen.toggle("sync apps", icons::CONTRAST, t("Follow light and dark", "Следуют за темой"), theme.sync_apps, |config, on| {
                config.theme.sync_apps = on;
            }),
            pen.line(
                icons::TERMINAL,
                t("Theme hook", "Команда при смене"),
                pen.input("settings hook", "pkill -USR1 kitty", pen.beside(), |hook| Settings::change(|config| config.theme.hook = hook)),
            ),
        ]),
    ]
}

/// A scheme with its three colours in front of its name.
fn scheme_chip(c: &Scheme, name: &str, dots: [Color; 3], chosen: bool, act: impl Fn() + 'static) -> Rectangle {
    const DOT: f32 = 14.0;

    let id = format!("scheme {name}");

    let square = spring(format!("choice {id}"), if chosen { 1.0 } else { 0.0 });

    let (fill, ink) = if chosen { (c.primary, c.on_primary) } else { (c.surface_container_highest, c.on_surface_variant) };

    // they lie on each other like coins
    let coins = dots.into_iter().enumerate().map(|(index, color)| {
        Box::new(
            Rectangle::new().width(DOT).height(DOT).radius(Full).fill(color).border(1.5, fill).translate(index as f32 * 8.0, 0.0),
        ) as Box<dyn Widget>
    });

    let coins = Rectangle::new().width(DOT + 16.0).height(DOT).child(Stack::new(coins.collect()));

    let label = strong(name, BODY, ink);

    let chip = Rectangle::new()
        .width(width_of(&label) + DOT + 16.0 + 10.0 + 28.0)
        .height(36.0)
        .radius(squeezed(&id, 18.0 - 7.0 * square, 8.0))
        .fill(lit(&id, fill, ink))
        .align_child(Center, Center)
        .child(Row::new(children![coins, label]).gap(10.0).align(Center));

    tap(chip, &id, act)
}

fn surfaces(pen: Pen) -> Vec<Section> {
    let settings = Settings::read();
    let config = &settings.config;
    let made_of = &config.surface;

    vec![
        section(t("Surfaces", "Поверхности"), vec![
            pen.percent("surface opacity", icons::OPACITY, t("Opacity", "Непрозрачность"), made_of.opacity.max(30), 30, |config, value| {
                config.surface.opacity = value;
            }),
            pen.toggle("surface blur", icons::BLUR_ON, t("Blur", "Размытие"), made_of.blur, |config, on| config.surface.blur = on),
            pen.toggle("surface shadows", icons::SHADOW, t("Shadows", "Тени"), made_of.shadows, |config, on| config.surface.shadows = on),
            pen.pick(
                "gradients",
                icons::GRADIENT,
                t("Gradients", "Градиенты"),
                &[
                    (Gradients::Off, t("Off", "Нет")),
                    (Gradients::Weather, t("Weather", "Погода")),
                    (Gradients::Cards, t("All cards", "Все карточки")),
                ],
                made_of.gradients,
                |config, gradients| config.surface.gradients = gradients,
            ),
        ]),
        section(t("Motion", "Движение"), vec![
            pen.toggle("motion", icons::ANIMATION, t("Animations", "Анимации"), config.motion, |config, on| config.motion = on),
            pen.pick(
                "pace",
                icons::SPEED,
                t("Speed", "Скорость"),
                &[(Pace::Slow, t("Slow", "Медленно")), (Pace::Normal, t("Normal", "Обычно")), (Pace::Fast, t("Fast", "Быстро"))],
                config.pace,
                |config, pace| config.pace = pace,
            ),
            pen.pick(
                "waves",
                icons::BUBBLE_CHART,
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

fn bar(pen: Pen) -> Vec<Section> {
    let c = pen.c;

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

    let across = if pen.width >= 620.0 { 6 } else { 3 };
    let sketch_width = ((pen.width - PAD * 2.0 - (across - 1) as f32 * APART) / across as f32).floor();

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

    let sketches = Part {
        words: String::from(t("Style", "Стиль")),
        body: pen.cell(count * 92.0 + (count - 1.0) * APART + 28.0).child(Column::new(lines).gap(APART)),
    };

    let thick = frame::thickness(config);

    let mut border = vec![pen.toggle("frame", icons::BORDER_OUTER, t("Border", "Обводка"), thick > 0.0, |config, on| {
        config.frame.width = if on { frame::USUAL } else { 0.0 };
    })];

    // the rest says nothing while there is no border
    if thick > 0.0 {
        border.push(pen.number(
            "frame width",
            icons::LINE_WEIGHT,
            t("Thickness", "Толщина"),
            (thick, 1.0, frame::THICKEST),
            t(" px", " пикс."),
            |value| Settings::change(|config| config.frame.width = value.round()),
        ));

        border.push(pen.pick(
            "frame color",
            icons::PALETTE,
            t("Color", "Цвет"),
            &[
                (FrameColor::Bar, t("Bar", "Как панель")),
                (FrameColor::Black, t("Black", "Чёрный")),
                (FrameColor::Accent, t("Accent", "Акцент")),
            ],
            config.frame.color,
            |config, color| config.frame.color = color,
        ));
    }

    border.push(pen.number(
        "frame radius",
        icons::ROUNDED_CORNER,
        t("Corners", "Углы"),
        (frame::radius(config), 0.0, frame::ROUNDEST),
        t(" px", " пикс."),
        |value| Settings::change(|config| config.frame.radius = value.round()),
    ));

    vec![
        section(t("Style", "Стиль"), vec![
            sketches,
            pen.pick(
                "edge",
                icons::VERTICAL_ALIGN_TOP,
                t("Position", "Положение"),
                &[(Edge::Top, t("Top", "Сверху")), (Edge::Bottom, t("Bottom", "Снизу"))],
                bar.edge,
                |config, edge| config.bar.edge = edge,
            ),
            pen.percent("bar opacity", icons::OPACITY, t("Opacity", "Непрозрачность"), bar.opacity, 0, |config, value| {
                config.bar.opacity = value;
            }),
        ]),
        section(t("Items", "Элементы"), vec![
            pen.button(
                "settings bar arrange",
                icons::DASHBOARD_CUSTOMIZE,
                t("Buttons on the bar", "Кнопки на панели"),
                t("Arrange", "Расставить"),
                Look::Filled,
                || {
                    close_window(NAME);
                    arrange::set(true);
                },
            ),
            pen.toggle("labels", icons::LABEL, t("Tooltips", "Подсказки"), bar.labels, |config, on| config.bar.labels = on),
            pen.toggle("date", icons::CALENDAR_TODAY, t("Date", "Дата"), bar.date, |config, on| config.bar.date = on),
            pen.line(
                icons::GRID_VIEW,
                t("Workspaces always shown", "Столов видно всегда"),
                stepper(c, "workspaces", bar.workspaces, (0, 10), |config, count| config.bar.workspaces = count),
            ),
            pen.pick(
                "numerals",
                icons::FORMAT_SIZE,
                t("Workspace marks", "Знаки столов"),
                &[(Numerals::Arabic, "1 2 3"), (Numerals::Dots, "•••"), (Numerals::Kanji, "一二三")],
                bar.numerals,
                |config, numerals| config.bar.numerals = numerals,
            ),
        ]),
        section(t("Screen border", "Обводка экрана"), border),
    ]
}

type PickCorner = fn(&mut Corners) -> &mut Corner;

const CORNERS: [PickCorner; 4] = [
    |corners| &mut corners.top_left,
    |corners| &mut corners.top_right,
    |corners| &mut corners.bottom_left,
    |corners| &mut corners.bottom_right,
];

fn corner_choices() -> [(Corner, &'static str, &'static str); 7] {
    [
        (Corner::Off, icons::BLOCK, t("Nothing", "Ничего")),
        (Corner::Launcher, icons::SEARCH, t("Search", "Поиск")),
        (Corner::Control, icons::TUNE, t("Controls", "Управление")),
        (Corner::Media, icons::MUSIC_NOTE, t("Player", "Плеер")),
        (Corner::Wallpapers, icons::WALLPAPER, t("Wallpapers", "Обои")),
        (Corner::Notifications, icons::NOTIFICATIONS, t("Notifications", "Уведомления")),
        (Corner::Windows, icons::FILTER_NONE, t("Windows", "Окна")),
    ]
}

/// The screen with a button in each corner, to choose the one that is being set.
fn corners(pen: Pen, chosen: usize) -> Part {
    const CELL: f32 = 48.0;

    let c = pen.c;

    let (width, height) = (260.0, 146.0);

    let mut now = Settings::read().config.corners.clone();

    let buttons: Items = CORNERS.iter().enumerate().map(|(index, pick)| {
        let id = format!("settings corner {index}");

        let action = *pick(&mut now);
        let symbol = corner_choices().into_iter().find(|(known, ..)| *known == action).map_or(icons::ADD, |(_, symbol, _)| symbol);
        let symbol = if action == Corner::Off { icons::ADD } else { symbol };

        let on = index == chosen;

        let part = glide(format!("{id} chosen"), if on { 1.0 } else { 0.0 }, QUICK);

        let rest = if action == Corner::Off { c.surface_container_high } else { c.secondary_container };

        let ink = mix(if action == Corner::Off { c.on_surface_variant } else { c.on_secondary_container }, c.on_primary, part);

        let (right, below) = (index % 2 == 1, index > 1);

        let x = if right { width - CELL } else { 0.0 };
        let y = if below { height - CELL } else { 0.0 };

        // round towards the middle, and square in the corner it stands for
        let (inner, outer) = (squeezed(&id, 24.0, 16.0), 14.0);

        let radius = |is_right: bool, is_below: bool| if is_right != right && is_below != below { inner } else if is_right == right && is_below == below { outer } else { 8.0 };

        let button = Rectangle::new()
            .width(CELL)
            .height(CELL)
            .radius_top_left(radius(false, false))
            .radius_top_right(radius(true, false))
            .radius_bottom_left(radius(false, true))
            .radius_bottom_right(radius(true, true))
            .fill(lit(&id, mix(rest, c.primary, part), ink))
            .align_child(Center, Center)
            .child(icon(symbol, 22.0, ink));

        Box::new(ui::at(x, y, tap(button, &id, move || Shown::write().corner = index))) as Box<dyn Widget>
    }).collect();

    let path = Settings::read().config.wallpaper.path.clone();

    let screen = Rectangle::new().width(width).height(height).radius(14.0).clip();

    let screen = if path.is_empty() {
        screen.fill(c.surface_container_highest)
    } else {
        screen.fill(Image::cover(crate::paths::expand(&path)).thumbnail(520, 292))
    };

    let action = *CORNERS[chosen](&mut now);

    let list = corner_choices().map(|(known, symbol, name)| {
        let id = format!("settings action {known:?}");
        let on = known == action;

        let ink = if on { c.on_secondary_container } else { c.on_surface };

        let row = Rectangle::new()
            .width(pen.width - PAD * 2.0 - width - 20.0)
            .height(36.0)
            .radius(squeezed(&id, 18.0, 10.0))
            .fill(lit(&id, if on { c.secondary_container } else { alpha(c.surface_container_highest, 0.0) }, c.on_surface))
            .padding(Padding { left: 12.0, ..Default::default() })
            .align_child(Start, Center)
            .child(Row::new(children![icon(symbol, 20.0, ink), strong(name, BODY, ink)]).gap(12.0).align(Center));

        Box::new(tap(row, &id, move || Settings::change(|config| *CORNERS[chosen](&mut config.corners) = known))) as Box<dyn Widget>
    });

    let tall = 7.0 * 36.0;

    let screen = screen.child(Stack::new(buttons));

    Part {
        words: String::from(t("Hot corners", "Активные углы")),
        body: pen.cell(tall + 28.0).child(
            Row::new(children![
                Rectangle::new().width(width).height(tall).align_child(Center, Center).child(screen),
                Column::new(Vec::from(list)),
            ])
            .gap(20.0)
            .align(Center),
        ),
    }
}

fn desk(pen: Pen) -> Vec<Section> {
    use crate::config::WidgetKind;

    let settings = Settings::read();
    let config = &settings.config;

    let mut widgets: Vec<Part> = vec![pen.button(
        "settings arrange",
        icons::DASHBOARD_CUSTOMIZE,
        t("Widgets on the desktop", "Виджеты на столе"),
        t("Arrange", "Расставить"),
        Look::Filled,
        || {
            close_window(NAME);
            desktop::set_editing(true);
        },
    )];

    for placement in &config.widgets {
        let kind = placement.kind;

        let symbol = match kind {
            WidgetKind::Clock => icons::SCHEDULE,
            WidgetKind::Media => icons::MUSIC_NOTE,
            WidgetKind::Weather => icons::PARTLY_CLOUDY_DAY,
            WidgetKind::Calendar => icons::CALENDAR_TODAY,
            WidgetKind::Resources => icons::MEMORY,
            WidgetKind::Todo => icons::CHECKLIST,
        };

        widgets.push(pen.switched(&format!("shown {kind:?}"), symbol, desktop::name_of(kind), "", placement.shown, move |_| {
            desktop::toggle_widget(kind);
        }));
    }

    widgets.push(pen.pick(
        "load style",
        icons::DATA_USAGE,
        t("System style", "Вид системы"),
        &[(LoadStyle::Rings, t("Rings", "Кольца")), (LoadStyle::Liquid, t("Liquid", "Жидкость"))],
        config.load_style,
        |config, style| config.load_style = style,
    ));

    vec![section(t("Widgets", "Виджеты"), widgets), section(t("Hot corners", "Активные углы"), vec![corners(pen, Shown::read().corner)])]
}

fn dock(pen: Pen) -> Vec<Section> {
    let dock = Settings::read().config.dock.clone();

    let mut rows = vec![pen.toggle("dock", icons::DOCK_TO_BOTTOM, t("Dock", "Док"), dock.shown, |config, on| config.dock.shown = on)];

    if dock.shown {
        rows.push(pen.toggle("dock hide", icons::VISIBILITY_OFF, t("Hide by itself", "Прятать"), dock.hide, |config, on| {
            config.dock.hide = on;
        }));

        rows.push(pen.toggle("dock launcher", icons::APPS, t("Search button", "Кнопка поиска"), dock.launcher, |config, on| {
            config.dock.launcher = on;
        }));

        rows.push(pen.number(
            "dock size",
            icons::FORMAT_SIZE,
            t("Icon size", "Размер иконок"),
            (dock.size.clamp(24.0, 64.0), 24.0, 64.0),
            t(" px", " пикс."),
            |value| Settings::change(|config| config.dock.size = value.round()),
        ));
    }

    vec![section("", rows)]
}

fn notifications(pen: Pen) -> Vec<Section> {
    let notifications = Settings::read().config.notifications.clone();

    vec![section("", vec![
        pen.toggle("settings quiet", icons::DO_NOT_DISTURB_ON, t("Do not disturb", "Не беспокоить"), notifications.quiet, |config, on| {
            config.notifications.quiet = on;
        }),
        pen.pick(
            "side",
            icons::NOTIFICATIONS_ACTIVE,
            t("Position", "Положение"),
            &[(Side::Left, t("Left", "Слева")), (Side::Center, t("Center", "По центру")), (Side::Right, t("Right", "Справа"))],
            notifications.side,
            |config, side| config.notifications.side = side,
        ),
        pen.pick(
            "seconds",
            icons::TIMER,
            t("Duration", "Длительность"),
            &[(3, t("3 s", "3 с")), (5, t("5 s", "5 с")), (8, t("8 s", "8 с")), (15, t("15 s", "15 с"))],
            notifications.seconds,
            |config, seconds| config.notifications.seconds = seconds,
        ),
    ])]
}

fn capture(pen: Pen) -> Vec<Section> {
    let capture = Settings::read().config.capture.clone();

    vec![section("", vec![
        pen.line(
            icons::PHOTO_LIBRARY,
            t("Pictures", "Снимки"),
            pen.input("settings shots", "~/Pictures/Screenshots", pen.beside(), |folder| {
                Settings::change(|config| config.capture.folder = folder);
            }),
        ),
        pen.line(
            icons::MOVIE,
            t("Recordings", "Записи"),
            pen.input("settings videos", "~/Videos/Recordings", pen.beside(), |folder| {
                Settings::change(|config| config.capture.videos = folder);
            }),
        ),
        pen.toggle("keep", icons::SAVE, t("Save what is copied", "Сохранять скопированное"), capture.keep, |config, on| {
            config.capture.keep = on;
        }),
        pen.toggle("instant", icons::BOLT, t("Copy right after selecting", "Копировать сразу после выделения"), capture.instant, |config, on| {
            config.capture.instant = on;
        }),
    ])]
}

/// The field of a text option of a plugin.
fn option_field(plugin: &str, option: &str) -> &'static str {
    keep(&format!("settings plugin {plugin} {option}"))
}

fn plugged(pen: Pen) -> Vec<Section> {
    let c = pen.c;

    let plugins = Plugins::read();

    let mut sections: Vec<Section> = Vec::new();

    for plugin in &plugins.list {
        let name = plugin.name.clone();

        let on = plugin.state != Running::Off;

        let mut row = pen.switched(&format!("plugin {name}"), "", &plugin.title, "", on, move |on| plugins::switch(&name, on));

        // its own icon instead of the usual one, and what is wrong with it in red
        let broken = on && !plugin.error.is_empty();

        let (fill, ink) = match () {
            () if broken => (c.error_container, c.on_error_container),
            () if on => (c.primary_container, c.on_primary_container),
            () => (c.surface_container_highest, c.on_surface_variant),
        };

        let sign: Box<dyn Widget> = match plugins::picture(&plugin.icon, 18.0, ink) {
            Some(picture) if !broken => picture,
            _ => Box::new(icon(if broken { icons::ERROR } else { icons::EXTENSION }, 18.0, ink)),
        };

        let badge = Rectangle::new().width(32.0).height(32.0).radius(Full).fill(fill).align_child(Center, Center).child(Row::new(vec![sign]));

        let id = format!("plugin {}", plugin.name);
        let known = plugin.name.clone();

        let words = Column::new(if broken {
            children![strong(plugin.title.as_str(), BODY, c.on_surface), text(plugin.error.as_str(), SMALL, c.error).elide()]
        } else {
            children![strong(plugin.title.as_str(), BODY, c.on_surface)]
        })
        .gap(1.0)
        .width(Parent);

        let switch = switch(c, &id, on, move |on| plugins::switch(&known, on));

        row.body = pen.cell(ROW).child(
            Row::new(children![
                badge,
                Rectangle::new()
                    .width(pen.width - PAD * 2.0 - TEXT - 8.0 - 52.0)
                    .height(44.0)
                    .align_child(Start, Center)
                    .child(words),
                switch,
            ])
            .gap(TEXT - 32.0)
            .align(Center),
        );

        let mut rows = vec![row];

        if on {
            rows.extend(plugin.options.iter().map(|option| plugin_option(pen, &plugin.name, option)));
        }

        sections.push(section("", rows));
    }

    let ready: Vec<Part> = plugins::EXAMPLES
        .iter()
        .filter(|(name, ..)| !plugins.list.iter().any(|plugin| plugin.name == *name))
        .map(|(name, symbol, title, _)| {
            pen.button(&format!("plugin add {name}"), symbol, title, t("Add", "Добавить"), Look::Tonal, || plugins::add(name))
        })
        .collect();

    if !ready.is_empty() {
        sections.push(section(t("Ready-made", "Готовые"), ready));
    }

    sections.push(section("", vec![pen.detailed(
        icons::FOLDER_OPEN,
        t("Folder", "Папка"),
        &plugins::folder_text(),
        ui::button(c, "plugins folder", None, t("Open", "Открыть"), Look::Tonal, || {
            let folder = plugins::folder();

            let _ = std::fs::create_dir_all(&folder);

            amane::spawn(&format!("xdg-open {}", quote(&folder.to_string_lossy())));
        }),
    )]));

    sections
}

fn plugin_option(pen: Pen, plugin: &str, option: &plugins::Choice) -> Part {
    let value = plugins::option(plugin, option);

    let (name, id) = (String::from(plugin), option.id.clone());

    let set = move |value: serde_json::Value| plugins::set_option(&name, &id, value);

    let key = keep(&format!("option {plugin} {}", option.id));

    match &option.kind {
        ChoiceKind::Switch => pen.switched(key, "", &option.name, "", value.as_bool().unwrap_or(false), move |on| set(json!(on))),
        ChoiceKind::Number { least, most, step } => {
            let (least, most, step) = (*least, *most, *step);

            let now = value.as_f64().unwrap_or(least).clamp(least, most);

            pen.number(key, "", &option.name, (now as f32, least as f32, most as f32), "", move |value| {
                let value = (least + ((f64::from(value) - least) / step).round() * step).clamp(least, most);

                // whole steps make whole numbers, which Lua tells apart from others
                set(if step.fract() == 0.0 && least.fract() == 0.0 { json!(value as i64) } else { json!(value) });
            })
        }
        ChoiceKind::Text => {
            pen.line("", &option.name, pen.input(option_field(plugin, &option.id), "", pen.beside(), move |text| set(json!(text))))
        }
        ChoiceKind::List(list) => {
            let list: Vec<(&'static str, &str)> = list.iter().map(|(value, label)| (keep(value), label.as_str())).collect();

            let chosen = keep(value.as_str().unwrap_or(""));

            let short: Vec<(&'static str, String)> = list.iter().map(|(value, label)| (*value, String::from(*label))).collect();

            let choices = segmented(pen.c, key, &short, chosen, {
                let set = set.clone();

                move |value| set(json!(value))
            });

            // a long list goes on in lines
            if width_of(&choices) <= pen.width * 0.6 {
                pen.line("", &option.name, choices)
            } else {
                pen.options(key, "", &option.name, &list, chosen, move |value| set(json!(value)))
            }
        }
    }
}

fn general(pen: Pen) -> Vec<Section> {
    use crate::services::weather::{State, Weather};

    let c = pen.c;

    let settings = Settings::read();
    let config = &settings.config;

    let detail = match Weather::read().state {
        State::NotFound => t("Not found", "Не найден"),
        State::Offline => t("No connection", "Нет связи"),
        _ => "",
    };

    vec![
        section(t("Region", "Регион"), vec![
            pen.pick(
                "language",
                icons::TRANSLATE,
                t("Language", "Язык"),
                &[(Language::English, "English"), (Language::Russian, "Русский"), (Language::Auto, t("System", "Системный"))],
                config.language,
                |config, language| config.language = language,
            ),
            pen.toggle("24h", icons::SCHEDULE, t("24-hour clock", "24-часовой формат"), config.clock_24h, |config, on| config.clock_24h = on),
            pen.pick(
                "monday",
                icons::CALENDAR_TODAY,
                t("Week starts on", "Начало недели"),
                &[(true, t("Monday", "Понедельник")), (false, t("Sunday", "Воскресенье"))],
                config.monday_first,
                |config, monday| config.monday_first = monday,
            ),
        ]),
        section(t("Weather", "Погода"), vec![
            pen.detailed(
                icons::LOCATION_ON,
                t("City", "Город"),
                detail,
                pen.input("settings city", t("Berlin", "Москва"), pen.beside(), |city| {
                    Settings::change(|config| config.weather.city = String::from(city.trim()));
                }),
            ),
            pen.pick(
                "units",
                icons::DEVICE_THERMOSTAT,
                t("Units", "Единицы"),
                &[(false, "°C"), (true, "°F")],
                config.weather.fahrenheit,
                |config, fahrenheit| config.weather.fahrenheit = fahrenheit,
            ),
            // the licence of the data asks for it
            pen.fact(icons::PUBLIC, t("Data", "Данные"), "Open-Meteo.com"),
        ]),
        section(t("Online", "Интернет"), vec![
            pen.switched("lyrics", icons::MUSIC_NOTE, t("Lyrics", "Тексты песен"), "lrclib.net", config.lyrics, |on| {
                Settings::change(|config| config.lyrics = on);
            }),
            pen.line(
                icons::TRAVEL_EXPLORE,
                t("Search engine", "Поисковик"),
                pen.input("settings search", "https://duckduckgo.com/?q=", pen.beside(), |address| {
                    if address.starts_with("https://") {
                        Settings::change(|config| config.search_url = address);
                    }
                }),
            ),
        ]),
        section(t("System", "Система"), vec![
            pen.detailed(
                icons::FORMAT_SIZE,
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
            pen.fact(icons::INFO, "amend4", env!("CARGO_PKG_VERSION")),
        ]),
    ]
}
