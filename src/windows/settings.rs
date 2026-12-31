//! Settings. Every change shows and is saved at once.

mod locked;
mod usage;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::LazyLock;

use amane::{
    Center, Color, Column, End, Full, Gradient, Image, Key, Padding, Parent, Rectangle, Row, Service, Stack, Start, TextInput,
    Widget, Window, children, close_window, open_window, window_size,
};
use chrono::{Datelike, NaiveDate};
use serde_json::json;

use crate::config::{
    BarStyle, Behind, ClockFace, ClockLook, Config, Corner, Corners, Edge, FrameColor, Gradients, Language, Join, LauncherLook, LayoutSign, LevelLook, LoadStyle, MemorySettings, Mode,
    Numerals, Pace, Polkit, SCALES, Scene, Settings, Side, Source, Transition, UpdateMode, UpdateSettings, Wall, Wallpaper, Way, WhenFull, keep, scale, set_scale,
};
use crate::fonts::EmojiFont;
use crate::i18n::{day_month, plural, t};
use crate::panels::launcher;
use crate::panels::wallpapers::{seeds, swatches, variant_name};
use crate::plugins::{self, ChoiceKind, Plugins, State as Running};
use crate::services::account::{self, About, Account};
use crate::services::clipboard::Clips;
use crate::services::counting::{self, Counting};
use crate::services::finger::{self, Adding, Finger};
use crate::services::held::shared;
use crate::services::keyring::{self, Keeper, Keyring, State};
use crate::services::latch;
use crate::services::looks::{self, Looks};
use crate::services::memory::{self, Memory};
use crate::services::notify::Note;
use crate::services::openers::{self, Opener, Openers};
use crate::services::polkit::Asking;
use crate::services::sharing::{self, Sharing, Standing};
use crate::services::updates::{self, Step, Updates};
use crate::services::vaults::{self, Trouble, Vault};
use crate::services::wallpapers::random;
use crate::services::windows::{self, Compositor, compositor};
use crate::services::{bitwarden, emoji, niri, quote, scenery, sound, start, thunderbird};
use crate::shell::background::{self, Backdrop};
use crate::shell::{arrange, bar, desktop, doubt, frame, level};
use crate::state::{Panel, Panels, focused_output};
use crate::theme::{SCHEMES, Scheme, Theme, alpha, mix, parse_hex, ready_made};
use crate::ui::motion::{self, QUICK, glide, spring};
use crate::ui::{
    self, BODY, Items, Look, SMALL, digits, icon, icons, line_icon, lit, segmented, squeezed, strong, surface, switch, tap, text,
    width_of,
};

const NAME: &str = "settings";
const NEWS: &str = "settings news";

/// The list of pages, and what is left of it in a narrow window.
const SIDEBAR: f32 = 280.0;
const RAIL: f32 = 76.0;

/// Lines longer than this are hard to follow from the name to the control.
const WIDEST: f32 = 720.0;

const EDGE: f32 = 20.0;

/// The fields for two colours of one's own, and for the picture behind the lock.
const DESK_GRADIENT: &str = "settings gradient";
const LOCK_GRADIENT: &str = "settings lock gradient";
const VAULT_EMAIL: &str = "settings vault email";
const VAULT_SERVER: &str = "settings vault server";
const LOCK_PICTURE: &str = "settings lock picture";

/// The height of a row, and the room at its ends.
const ROW: f32 = 60.0;
const PAD: f32 = 16.0;

/// Where the text of a row starts, after its symbol.
const TEXT: f32 = 24.0 + 16.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    User,
    Wallpaper,
    Colors,
    Apps,
    Interface,
    Bar,
    Dock,
    Launcher,
    Desktop,
    Lock,
    Notifications,
    Capture,
    Plugins,
    Openers,
    Usage,
    General,
}

const PAGES: [(Page, &str, &str, &str); 16] = [
    (Page::User, icons::PERSON, "User", "Пользователь"),
    (Page::Wallpaper, icons::WALLPAPER, "Wallpaper", "Обои"),
    (Page::Colors, icons::PALETTE, "Colors", "Цвета"),
    (Page::Apps, icons::IMAGESEARCH_ROLLER, "App themes", "Темы программ"),
    (Page::Interface, icons::ANIMATION, "Interface", "Интерфейс"),
    (Page::Bar, icons::TOOLBAR, "Bar and border", "Панель и обводка"),
    (Page::Dock, icons::DOCK_TO_BOTTOM, "Dock", "Док"),
    (Page::Launcher, icons::APPS, "Launcher", "Лаунчер"),
    (Page::Desktop, icons::WIDGETS, "Desktop", "Рабочий стол"),
    (Page::Lock, icons::LOCK, "Lock screen", "Экран блокировки"),
    (Page::Notifications, icons::NOTIFICATIONS, "Notifications, volume", "Уведомления, громкость"),
    (Page::Capture, icons::SCREENSHOT_REGION, "Screenshots, sharing", "Снимки, показ экрана"),
    (Page::Plugins, icons::EXTENSION, "Plugins", "Плагины"),
    (Page::Openers, icons::OPEN_IN_NEW, "Default apps", "Чем открывать"),
    (Page::Usage, icons::DATA_USAGE, "Usage", "Использование"),
    (Page::General, icons::TUNE, "General", "Общие"),
];

/// The user, how all of it looks, what is on the screen, what comes up on it, and the rest.
const GROUPS: [usize; 5] = [1, 4, 5, 2, 4];

pub struct Shown {
    page: Page,
    query: String,
    /// The corner of the screen whose action is being chosen.
    corner: usize,
    /// The plugin that is about to be deleted.
    leaving: String,
    /// Why niri could not be told about the wallpaper.
    trouble: String,
    /// The setting whose list of fonts is open.
    fonts: &'static str,
}

shared!(Shown);

thread_local! {
    /// The fields of plugins that hold their value already. A plugin can come while the window is open.
    static FILLED: RefCell<HashSet<&'static str>> = RefCell::default();

    /// The size of everything that is being chosen, until it is let go.
    static SIZE: Cell<Option<f32>> = const { Cell::new(None) };
}

impl Service for Shown {
    fn new() -> Self {
        Self { page: Page::Wallpaper, query: String::new(), corner: 0, leaving: String::new(), trouble: String::new(), fonts: "" }
    }

    fn listen() {}
}

pub fn open() {
    if windows::raise(NAME, "amend4-settings") {
        return;
    }

    keyring::refresh();
    vaults::refresh();
    finger::refresh();

    let settings = Settings::read();
    let config = &settings.config;

    // the ready-made ones have buttons
    let own = |colors: &str| if colors.contains('#') { String::from(colors) } else { String::new() };

    let vault = bitwarden::Account::read();

    let fields = [
        ("settings accent", config.theme.accent.clone()),
        ("settings folder", config.wallpaper.folder.clone()),
        ("settings city", config.weather.city.clone()),
        ("settings search", config.search_url.clone()),
        ("settings hook", config.theme.hook.clone()),
        ("settings shots", config.capture.folder.clone()),
        ("settings videos", config.capture.videos.clone()),
        (DESK_GRADIENT, own(&config.clock.gradient)),
        (LOCK_GRADIENT, own(&config.lock.clock.gradient)),
        (LOCK_PICTURE, config.lock.picture.clone()),
        ("settings find", String::new()),
        ("settings name", Account::read().name.clone()),
        (VAULT_EMAIL, vault.email),
        (VAULT_SERVER, vault.server),
    ];

    drop(settings);

    for (field, value) in fields {
        TextInput::set_text(field, &value);
    }

    FILLED.with_borrow_mut(HashSet::clear);

    Account::forget();
    forget_passwords();

    let mut shown = Shown::write();

    shown.query.clear();
    shown.leaving.clear();
    shown.trouble.clear();

    drop(shown);

    // something may have been installed or written by hand since
    std::thread::spawn(sharing::refresh);
    std::thread::spawn(openers::refresh);
    std::thread::spawn(counting::refresh);

    updates::refresh();

    open_window(NAME, view);
}

pub fn open_at(page: Page) {
    Shown::write().page = page;

    open();
}

pub fn open_news() {
    if Updates::read().releases.is_empty() {
        updates::check();
    }

    Shown::write().fonts = NEWS;

    open_at(Page::General);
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

    let parts = Column::new(parts).width(inside);

    let parts = Rectangle::new().width(room).height(ui::height_of(&parts)).align_child(Center, Start).child(parts);

    let content = ui::scroll(&c, scroll, (room, height), EDGE, parts);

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
    const BADGE: f32 = 32.0;
    const TALL: f32 = 48.0;

    let inside = side - 24.0;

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
            let round = spring(format!("{id} shape"), if chosen { 1.0 } else { 0.0 });

            let rest = ui::tile_corner(BADGE);

            let badge = if known == Page::User {
                ui::avatar(c, BADGE)
            } else {
                Rectangle::new()
                    .width(BADGE)
                    .height(BADGE)
                    .radius(rest + (BADGE / 2.0 - rest) * round)
                    .fill(mix(c.primary_container, c.primary, part))
                    .align_child(Center, Center)
                    .child(icon(symbol, 18.0, mix(c.on_primary_container, c.on_primary, part)))
            };

            let mut row: Items = vec![Box::new(badge)];

            if !narrow {
                let account = Account::read();
                let name = if known == Page::User { account.shown() } else { t(english, russian) };

                row.push(Box::new(strong(name, BODY, mix(c.on_surface, c.on_secondary_container, part)).elide()));
            }

            let base = mix(surface::inner(c.surface_container), c.secondary_container, part);

            // the page that is open is round on all sides, and so is its icon
            let corner = |end: bool| {
                let rest = if end { ui::corner() } else { ui::INNER };

                squeezed(&id, rest + (TALL / 2.0 - rest) * round, 8.0)
            };

            let (top, bottom) = (corner(place == 0), corner(place + 1 == count));

            let body = ui::Corners(top, top, bottom, bottom)
                .on(ui::fill_width(TALL))
                .fill(lit(&id, base, c.on_surface))
                .padding(Padding { left: if narrow { (inside - BADGE) / 2.0 } else { (TALL - BADGE) / 2.0 }, right: 10.0, ..Default::default() })
                .align_child(Start, Center)
                .child(Row::new(row).gap(12.0).align(Center).width(Parent));

            let row = tap(body, &id, move || {
                TextInput::set_text("settings find", "");

                match known {
                    Page::Capture => drop(std::thread::spawn(sharing::refresh)),
                    Page::Openers => drop(std::thread::spawn(openers::refresh)),
                    Page::General => {
                        std::thread::spawn(counting::refresh);

                        updates::refresh();
                    }
                    _ => {}
                }

                Account::forget();
                forget_passwords();

                let mut shown = Shown::write();

                shown.page = known;
                shown.query.clear();
                shown.leaving.clear();
            });

            Box::new(row) as Box<dyn Widget>
        });

        parts.push(Box::new(Column::new(rows.collect()).gap(ui::ROW_GAP).width(Parent)));
        parts.push(Box::new(ui::space(1.0, ui::APART)));

        index += count;
    }

    const STRIP: f32 = 8.0;

    let parts = Column::new(parts).width(Parent);

    let parts =
        Rectangle::new().width(side).height(ui::height_of(&parts)).padding(Padding { left: 16.0, right: STRIP, ..Default::default() }).child(parts);

    ui::scroll(c, "settings pages", (side, height), STRIP, parts)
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
        Page::User => user(pen),
        Page::Wallpaper => wallpaper(pen),
        Page::Colors => colors(pen),
        Page::Apps => apps(pen),
        Page::Interface => interface(pen),
        Page::Bar => bar(pen),
        Page::Dock => dock(pen),
        Page::Launcher => launching(pen),
        Page::Desktop => desk(pen),
        Page::Lock => locked::page(pen),
        Page::Notifications => notifications(pen),
        Page::Capture => capture(pen),
        Page::Plugins => plugged(pen),
        Page::Openers => opening(pen),
        Page::Usage => usage::page(pen),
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
        self.beside_sign(line_icon(symbol, 24.0, self.c.on_surface_variant), name, detail, width)
    }

    fn beside_sign(self, sign: impl Widget + 'static, name: &str, detail: &str, width: f32) -> Rectangle {
        Rectangle::new().width(width).height(44.0).align_child(Start, Center).child(
            Row::new(children![
                Rectangle::new().width(24.0).height(24.0).align_child(Center, Center).child(sign),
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
            // something taller than a row has as much space around it as there is beside it
            let height = if tall > ROW - 8.0 { tall + PAD * 2.0 } else { ROW };

            self.cell(height).child(Row::new(children![self.words(symbol, name, detail, inside - wide), control]).align(Center))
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

    fn program(self, id: &str, app: &str, name: &str, detail: &str, on: bool, change: impl Fn(bool) + Clone + 'static) -> Part {
        let row = format!("row {id}");
        let inside = self.width - PAD * 2.0;

        let toggle = change.clone();
        let control = switch(self.c, id, on, change);

        let words = self.beside_sign(ui::app(self.c, app, 28.0), name, detail, inside - width_of(&control));

        let body = self.cell(ROW).child(Row::new(children![words, control]).align(Center)).fill(lit(&row, surface::inner(self.c.surface_container), self.c.on_surface));

        Part { words: format!("{name} {detail}"), body: tap(body, &row, move || toggle(!on)) }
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

        let track = ui::Track {
            height: 16.0,
            front: self.c.primary,
            back: self.c.surface_container_highest,
            symbol: None,
            wave: None,
            wheel: false,
        };

        let slider = ui::slider_with(id, (value - least) / (most - least), long, track, move |part| change(least + part * (most - least)));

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
            Settings::slide(move |config| change(config, value.round() as u8));
        })
    }

    /// A length on the screen.
    fn length(self, id: &'static str, symbol: &str, name: &str, range: (f32, f32, f32), change: Edit<f32>) -> Part {
        self.number(id, symbol, name, range, t(" px", " пикс."), move |value| Settings::slide(move |config| change(config, value.round())))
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

    let each = ((pen.width - PAD * 2.0 - ui::ROW_GAP) / 2.0).floor();

    let buttons = [(Mode::Light, icons::LIGHT_MODE, t("Light", "Светлая")), (Mode::Dark, icons::DARK_MODE, t("Dark", "Тёмная"))].map(
        |(known, symbol, name)| {
            let id = format!("settings mode {known:?}");

            let part = glide(format!("{id} chosen"), if known == mode { 1.0 } else { 0.0 }, QUICK);

            let ink = mix(c.on_surface_variant, c.on_primary, part);

            let button = Rectangle::new()
                .width(each)
                .height(TALL)
                .fill(lit(&id, mix(c.surface_container_highest, c.primary, part), ink))
                .align_child(Center, Center)
                .child(Row::new(children![icon(symbol, 26.0, ink), strong(name, BODY, ink)]).gap(12.0).align(Center));

            let ends = (known == Mode::Light, known == Mode::Dark);
            let button = ui::chosen_round(&id, button, ends, known == mode, TALL);

            Box::new(tap(button, &id, move || Settings::change(|config| config.theme.mode = known))) as Box<dyn Widget>
        },
    );

    Part {
        words: String::from(t("Theme dark light", "Тема тёмная светлая")),
        body: pen.cell(TALL + PAD * 2.0).child(Row::new(Vec::from(buttons)).gap(ui::ROW_GAP)),
    }
}

/// How large everything is. What is moved would grow and shrink under the pointer, so it only does
/// once the handle is let go.
fn size(pen: Pen) -> Part {
    const NUMBER: f32 = 58.0;
    const BUTTON: f32 = 36.0;
    const STEP: f32 = 0.05;

    let c = pen.c;

    // more would hardly leave room for the settings
    let (least, most) = (SCALES.0, 2.0);

    let now = scale();
    let shown = SIZE.get().unwrap_or(now);

    let step = |id: &str, symbol: &str, by: f32| {
        ui::icon_button(c, id, symbol, BUTTON, Look::Tonal, move || {
            // to the next whole step, wherever it was
            let steps = scale() / STEP;
            let next = if by > 0.0 { (steps + 0.01).floor() + 1.0 } else { (steps - 0.01).ceil() - 1.0 };

            set_scale((next * STEP).clamp(least, most));
        })
    };

    let long = ((pen.width - PAD * 2.0) * 0.4).clamp(120.0, 260.0);

    let track = ui::Track {
        height: 16.0,
        front: c.primary,
        back: c.surface_container_highest,
        symbol: None,
        wave: None,
        wheel: false,
    };

    let slider = ui::slider_with("scale", (shown - least) / (most - least), long, track, move |part| {
        SIZE.set(Some(((least + part * (most - least)) / STEP).round() * STEP));
    })
    .on_release(|| {
        if let Some(scale) = SIZE.take() {
            motion::let_go();

            set_scale(scale);
        }
    });

    let number = Rectangle::new().width(NUMBER).height(20.0).align_child(End, Center).child(strong(
        format!("{:.0}%", shown * 100.0),
        BODY,
        c.on_surface_variant,
    ));

    let control = Rectangle::new().width(BUTTON * 2.0 + long + NUMBER + 20.0).height(40.0).align_child(Start, Center).child(
        Row::new(children![
            step("scale less", icons::REMOVE, -STEP),
            ui::space(10.0, 1.0),
            slider,
            ui::space(10.0, 1.0),
            step("scale more", icons::ADD, STEP),
            number
        ])
        .align(Center),
    );

    let part = pen.line(icons::FORMAT_SIZE, t("Interface", "Интерфейс"), control);

    Part { words: String::from(t("Interface size scale zoom", "Размер интерфейса масштаб")), ..part }
}

fn wallpaper(pen: Pen) -> Vec<Section> {
    let c = pen.c;

    let settings = Settings::read();
    let wallpaper = &settings.config.wallpaper;

    let scenes = drawn(
        pen,
        t("Scene", "Сцена"),
        4,
        &[
            (Scene::Picture, t("Picture", "Картинка")),
            (Scene::Waves, t("Waves", "Волны")),
            (Scene::Shapes, t("Shapes", "Фигуры")),
            (Scene::Contours, t("Contours", "Рельеф")),
        ],
        wallpaper.scene,
        |scene, width| scene_drawing(c, scene, &wallpaper.path, width),
        |scene| Settings::change(|config| config.wallpaper.scene = scene),
    );

    let mut moving = vec![
        pen.toggle("wallpaper play", icons::PLAY_ARROW, t("Moving scenes and videos", "Движение сцен и видео"), wallpaper.play, |config, on| {
            config.wallpaper.play = on;
        }),
        pen.toggle("endless", icons::SWAP_HORIZ, t("Scrolls with workspaces", "Листаются со столами"), wallpaper.endless, |config, on| {
            config.wallpaper.endless = on;
        }),
    ];

    if wallpaper.endless {
        moving.push(pen.percent("endless step", icons::WIDTH, t("Step", "Шаг"), wallpaper.step.clamp(5, 100), 5, |config, step| {
            config.wallpaper.step = step;
        }));

        moving.push(pen.pick(
            "endless way",
            icons::SWAP_VERT,
            t("Direction", "Направление"),
            &[(Way::Auto, t("Auto", "Сама")), (Way::Across, t("Across", "Вбок")), (Way::Down, t("Down", "Вниз"))],
            wallpaper.way,
            |config, way| config.wallpaper.way = way,
        ));
    }

    let mut sections = vec![
        section("", vec![
            picture(pen, &wallpaper.path),
            scenes,
            pen.toggle("draw", icons::WALLPAPER, t("Drawn by amend4", "Рисует amend4"), wallpaper.draw, |config, on| {
                config.wallpaper.draw = on;
            }),
        ]),
        section(t("Pictures", "Картинки"), vec![
            pen.line(
                icons::FOLDER,
                t("Folder", "Папка"),
                pen.input("settings folder", "~/Pictures", pen.beside(), |folder| Settings::change(|config| config.wallpaper.folder = folder)),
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
        ]),
        section(t("Movement", "Движение"), moving),
    ];

    if compositor() == Compositor::Niri {
        sections.push(section(t("niri overview", "Обзор niri"), overview(pen, wallpaper)));
    }

    sections
}

fn colors(pen: Pen) -> Vec<Section> {
    let c = pen.c;

    let settings = Settings::read();
    let config = &settings.config;
    let theme = &config.theme;

    let mut palette = Vec::new();

    if let Some(seeds) = seeds("settings") {
        let wide = width_of(&seeds);

        palette.push(pen.line(
            icons::COLORIZE,
            t("From the wallpaper", "Из обоев"),
            Rectangle::new().width(wide).height(40.0).child(seeds),
        ));
    }

    let inside = pen.width - PAD * 2.0;

    palette.push(Part {
        words: String::from(t("Palette", "Палитра")),
        body: pen.cell(44.0 + 40.0 + 24.0).child(
            Column::new(children![
                pen.words(icons::FORMAT_PAINT, t("Palette", "Палитра"), if theme.scheme.is_empty() { variant_name(theme.variant) } else { "" }, inside),
                Rectangle::new()
                    .width(inside)
                    .height(40.0)
                    .padding(Padding { left: TEXT, ..Default::default() })
                    .child(swatches(c, "settings", inside - TEXT)),
            ])
            .gap(4.0),
        ),
    });

    palette.push(pen.line(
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

    palette.push(pen.chips(icons::STYLE, t("Ready-made", "Готовые"), chips));

    vec![
        section("", vec![modes(pen, theme.mode)]),
        section(t("Palette", "Палитра"), palette),
    ]
}

fn secret(pen: Pen, look: &looks::Look) -> Part {
    let ask = doubt::ask(look);

    pen.program(&format!("look {}", look.id), &look.icon, &look.name, look.about.text(), false, move |_| ask())
}

fn programs(pen: Pen, own: Vec<Part>, on: bool, without: &[String], opened: &[String]) -> Vec<Part> {
    let looks = Looks::read();

    let is_secret = |look: &looks::Look| look.hidden && !opened.contains(&look.id);
    let asks_first = |look: &looks::Look| look.asks_first() && !opened.contains(&look.id);
    let list = || looks.list.iter().filter(|look| look.id != looks::GTK && !is_secret(look));

    let count = format!("{} {}", t("Programs found:", "Найдено программ:"), list().count());

    let mut parts = own;

    parts.push(pen.switched("programs", icons::STYLE, t("Color other programs too", "Красить и другие программы"), &count, on, looks::switch_all));

    for look in list().filter(|_| on) {
        if asks_first(look) {
            parts.push(secret(pen, look));

            continue;
        }

        let trouble = looks.broken.iter().find(|(id, _)| *id == look.id).map(|(_, trouble)| trouble.as_str());

        let detail = match trouble {
            Some(trouble) => trouble,
            None if looks.waiting.contains(&look.id) => t("Changes when this program is closed", "Поменяется, когда программа закроется"),
            None => look.about.text(),
        };

        let id = look.id.clone();

        parts.push(pen.program(&format!("look {id}"), &look.icon, &look.name, detail, !without.contains(&id), move |on| looks::switch(&id, on)));
    }

    if !Shown::read().query.is_empty() {
        parts.extend(looks.list.iter().filter(|look| on && is_secret(look)).map(|look| secret(pen, look)));
    }

    for (id, trouble) in looks.broken.iter().filter(|(id, _)| on && !looks.list.iter().any(|look| look.id == *id)) {
        parts.push(pen.detailed(icons::ERROR, id, trouble, Rectangle::new().width(1.0).height(1.0)));
    }

    parts
}

fn apps(pen: Pen) -> Vec<Section> {
    let settings = Settings::read();
    let config = &settings.config;
    let theme = &config.theme;

    let looks = Looks::read();

    let gtk = looks.broken.iter().find(|(id, _)| id == looks::GTK).map_or(t("LibreOffice, network connections and others", "LibreOffice, сетевые подключения и другие"), |(_, trouble)| trouble);

    let own = vec![
        pen.program("prism", "prismlauncher", "Prism Launcher", t("Choose Amend4 in its settings", "Выберите Amend4 в его настройках"), theme.prism, |on| {
            Settings::change(|config| config.theme.prism = on);
        }),
        pen.program("thunderbird", "thunderbird", "Thunderbird", t("New colors after its restart", "Новые цвета после его перезапуска"), theme.thunderbird, |on| {
            Settings::change(|config| {
                config.theme.thunderbird = on;

                thunderbird::switch(on, config.theme.mode);
            });
        }),
    ];

    vec![
        section(t("All apps", "Все программы"), vec![
            pen.toggle("tint icons", icons::APPS, t("Tint app icons", "Перекрашивать иконки программ"), config.tint_icons, |config, on| {
                config.tint_icons = on;
            }),
            pen.toggle("theme icons", icons::PALETTE, t("Material icons in programs", "Иконки Material в программах"), theme.icons, |config, on| {
                config.theme.icons = on;
            }),
            pen.toggle("sync apps", icons::CONTRAST, t("Follow light and dark", "Следуют за темой"), theme.sync_apps, |config, on| {
                config.theme.sync_apps = on;
            }),
        ]),
        section(t("Themes", "Темы"), vec![
            pen.program("dolphin", "kde", t("KDE apps in these colors", "Программы KDE в этих цветах"), t("Dolphin, Gwenview and Haruna", "Dolphin, Gwenview и Haruna"), theme.dolphin, |on| {
                Settings::change(|config| config.theme.dolphin = on);
            }),
            pen.program("qt", "qt", t("Qt 6 apps in these colors", "Программы на Qt 6 в этих цветах"), t("KeePassXC, Throne and others", "KeePassXC, Throne и другие"), theme.qt, |on| {
                Settings::change(|config| config.theme.qt = on);
            }),
            pen.program("gtk", "gtk", t("GTK apps in these colors", "Программы на GTK в этих цветах"), gtk, theme.gtk, |on| {
                Settings::change(|config| config.theme.gtk = on);
            }),
        ]),
        section(t("More programs", "Другие программы"), programs(pen, own, theme.programs, &theme.without, &theme.opened)),
        section(t("Your own", "Своё"), vec![pen.line(
            icons::TERMINAL,
            t("Theme hook", "Команда при смене"),
            pen.input("settings hook", "pkill -USR1 kitty", pen.beside(), |hook| Settings::change(|config| config.theme.hook = hook)),
        )]),
    ]
}

fn filling(pen: Pen, chosen: &MemorySettings) -> Vec<Part> {
    let memory = Memory::read();

    let last = memory.report.as_ref().map_or_else(|| String::from(t("None yet", "Ещё не было")), |report| memory::day(report.at));

    let open = ui::button(pen.c, "memory report", None, t("Open", "Открыть"), Look::Tonal, super::memory::open);

    vec![
        pen.pick(
            "memory full",
            icons::MEMORY_ALT,
            t("When the memory is full", "Когда память закончилась"),
            &[
                (WhenFull::Tell, t("Only tell", "Сообщить")),
                (WhenFull::Largest, t("Close the largest", "Закрыть самую большую")),
                (WhenFull::Everything, t("Close all", "Закрыть всё")),
            ],
            chosen.full,
            |config, full| config.memory.full = full,
        ),
        pen.detailed(icons::DESCRIPTION, t("Last report", "Последний отчёт"), &last, open),
    ]
}

fn counted(pen: Pen) -> Vec<Part> {
    let counting = Counting::read();

    let agreed = counting.answer.agreed == Some(true);

    let branch = updates::own_branch();

    let is_counted = counting.answer.is_counted(branch);

    let detail = match counting.total {
        _ if !agreed => String::new(),
        Some(total) if is_counted => {
            format!("{} {branch}: {}, {} {}", t("Branch", "Ветка"), total.branch, t("all of them:", "все вместе:"), total.all)
        }
        _ if is_counted => String::from(t("Counted", "Посчитан")),
        _ => String::from(t("Not counted yet", "Ещё не посчитан")),
    };

    vec![pen.switched("count me", icons::GROUP, t("Count this computer", "Считать этот компьютер"), &detail, agreed, counting::answer)]
}

/// What the wallpaper does in the overview, and what niri has to know about that.
fn overview(pen: Pen, wallpaper: &Wallpaper) -> Vec<Part> {
    let kinds = [
        (Some(Behind::Still), t("Still", "Стоят")),
        (Some(Behind::Zooms), t("Zooms", "Отдаляются")),
        (Some(Behind::Blurred), t("Blurred", "Размыты")),
        (None, t("Off", "Нет")),
    ];

    let chosen = wallpaper.backdrop.then_some(wallpaper.behind);

    let mut rows = vec![pen.pick("behind", icons::WALLPAPER, t("Wallpaper behind the workspaces", "Обои за столами"), &kinds, chosen, |config, behind| {
        config.wallpaper.backdrop = behind.is_some();
        config.wallpaper.behind = behind.unwrap_or(config.wallpaper.behind);
    })];

    if chosen == Some(Behind::Blurred) {
        rows.push(pen.percent("backdrop blur", icons::BLUR_ON, t("Blur", "Размытие"), wallpaper.blur.min(100), 0, |config, blur| {
            config.wallpaper.blur = blur;
        }));

        rows.push(pen.percent("backdrop dim", icons::BRIGHTNESS_6, t("Darker by", "Темнее на"), wallpaper.dim.min(90), 0, |config, dim| {
            config.wallpaper.dim = dim.min(90);
        }));
    }

    if chosen.is_none() && !wallpaper.endless {
        return rows;
    }

    let trouble = Shown::read().trouble.clone();

    let (detail, control) = if Backdrop::read().rules().suit(wallpaper) {
        (String::from("amend4.kdl"), ui::boxed(40.0, 40.0, icon(icons::CHECK_CIRCLE, 24.0, pen.c.primary)))
    } else if trouble.is_empty() {
        (String::from("amend4.kdl"), ui::button(pen.c, "niri set up", Some(icons::CONSTRUCTION), t("Set up", "Настроить"), Look::Tonal, tell_niri))
    } else {
        // then somebody has to do it by hand
        let lines = niri::lines(wallpaper);

        (trouble, ui::button(pen.c, "niri copy", Some(icons::CONTENT_COPY), t("Copy", "Копировать"), Look::Tonal, move || Clips::copy_text(&lines)))
    };

    rows.push(pen.detailed(icons::TERMINAL, t("niri config", "Конфиг niri"), &detail, control));

    rows
}

/// niri is asked whether it takes our lines, which can take a moment.
fn tell_niri() {
    std::thread::spawn(|| {
        let trouble = Backdrop::set_up().err().unwrap_or_default();

        Shown::write().trouble = trouble;
    });
}

/// A scheme with its three colours in front of its name.
fn scheme_chip(c: &Scheme, name: &str, dots: [Color; 3], chosen: bool, act: impl Fn() + 'static) -> Rectangle {
    const DOT: f32 = 14.0;

    let id = format!("scheme {name}");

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
        .fill(lit(&id, fill, ink))
        .align_child(Center, Center)
        .child(Row::new(children![coins, label]).gap(10.0).align(Center));

    tap(ui::chosen_round(&id, chip, (true, true), chosen, 36.0), &id, act)
}

fn interface(pen: Pen) -> Vec<Section> {
    let settings = Settings::read();
    let config = &settings.config;
    let (made_of, panels) = (&config.surface, &config.panels);

    vec![
        section(t("Size", "Размер"), vec![size(pen)]),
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
        section(t("Panels", "Панели"), vec![
            pen.length("panel distance", icons::OPEN_IN_FULL, t("Distance", "Отступ снаружи"), (panels.distance.clamp(0.0, 60.0), 0.0, 60.0), |config, room| {
                config.panels.distance = room;
            }),
            pen.length("panel padding", icons::PADDING, t("Padding", "Отступ внутри"), (panels.padding.clamp(4.0, 32.0), 4.0, 32.0), |config, room| {
                config.panels.padding = room;
            }),
        ]),
    ]
}

/// The height of a small drawing to choose by.
const DRAWING: f32 = 64.0;

/// A small drawing with its name under it.
fn framed(c: &Scheme, id: &str, name: &str, chosen: bool, width: f32, mut drawing: Items, act: impl Fn() + 'static) -> Column {
    let on = glide(format!("{id} chosen"), if chosen { 1.0 } else { 0.0 }, QUICK);

    // over the drawing, which may be a picture
    drawing.push(Box::new(Rectangle::new().width(width).height(DRAWING).radius(14.0).border(2.5 * on, c.primary)));

    let screen = Rectangle::new()
        .width(width)
        .height(DRAWING)
        .radius(14.0)
        .clip()
        .fill(lit(id, c.surface_container_highest, c.on_surface))
        .child(Stack::new(drawing));

    Column::new(children![
        tap(screen, id, act),
        ui::boxed(width, 24.0, text(name, SMALL, if chosen { c.on_surface } else { c.on_surface_variant })),
    ])
    .gap(4.0)
}

/// Choices that are drawn instead of only named, as many to a line as there is room for.
fn drawn<T: Copy + PartialEq + std::fmt::Debug + 'static>(
    pen: Pen,
    title: &str,
    most: usize,
    list: &[(T, &str)],
    chosen: T,
    draw: impl Fn(T, f32) -> Items,
    choose: fn(T),
) -> Part {
    const APART: f32 = 10.0;

    // three have room for their names in a narrow window as well, and one of them would be left alone
    let across = if pen.width >= 620.0 || (most == 3 && pen.width >= 480.0) { most } else { most.div_ceil(2) };
    let width = ((pen.width - PAD * 2.0 - (across - 1) as f32 * APART) / across as f32).floor();

    let lines: Items = list
        .chunks(across)
        .map(|line| {
            let line = line.iter().map(|(value, name)| {
                let value = *value;

                let id = format!("settings {title} {value:?}");

                Box::new(framed(pen.c, &id, name, value == chosen, width, draw(value, width), move || choose(value))) as Box<dyn Widget>
            });

            Box::new(Row::new(line.collect()).gap(APART)) as Box<dyn Widget>
        })
        .collect();

    let count = lines.len() as f32;

    let names: Vec<&str> = list.iter().map(|(_, name)| *name).collect();

    Part {
        words: format!("{title} {}", names.join(" ")),
        body: pen.cell(count * (DRAWING + 28.0) + (count - 1.0) * APART + 28.0).child(Column::new(lines).gap(APART)),
    }
}

fn launching(pen: Pen) -> Vec<Section> {
    let settings = Settings::read();
    let config = &settings.config;

    let mut looks = vec![drawn(
        pen,
        t("Look", "Вид"),
        5,
        &[
            (LauncherLook::Card, t("Card", "Карточка")),
            (LauncherLook::Line, t("Line", "Строка")),
            (LauncherLook::Sheet, t("Sheet", "Снизу")),
            (LauncherLook::Merged, t("Merged", "Из края")),
            (LauncherLook::Drawer, t("Drawer", "Сбоку")),
        ],
        config.launcher,
        |look, width| launcher_drawing(pen.c, look, width),
        |look| Settings::change(|config| config.launcher = look),
    )];

    if config.launcher != LauncherLook::Drawer {
        let small = small_screen(pen.c, 208.0);

        looks.push(pen.line(icons::PICTURE_IN_PICTURE_CENTER, t("Position", "Положение"), placed(pen.c, small)));
    }

    let mut search = vec![pen.line(
        icons::TRAVEL_EXPLORE,
        t("Search engine", "Поисковик"),
        pen.input("settings search", "https://duckduckgo.com/?q=", pen.beside(), |address| {
            if address.starts_with("https://") {
                Settings::change(|config| config.search_url = address);
            }
        }),
    )];

    if compositor() == Compositor::Niri {
        search.push(pen.toggle(
            "overview typing",
            icons::KEYBOARD,
            t("Type in the overview to search", "Поиск по набору в обзоре"),
            config.overview_typing,
            |config, on| config.overview_typing = on,
        ));
    }

    let mut kept = vec![
        pen.toggle("clipboard remember", icons::SAVE, t("Keep after a restart", "Хранить после перезапуска"), config.clipboard.remember, |config, on| {
            config.clipboard.remember = on;
        }),
        pen.pick(
            "clipboard most",
            icons::CONTENT_PASTE,
            t("Entries", "Записей"),
            &[(50, "50"), (100, "100"), (200, "200"), (500, "500"), (0, t("Unlimited", "Без предела"))],
            config.clipboard.most,
            |config, most| config.clipboard.most = most,
        ),
    ];

    kept.extend(emoji_font(pen));

    vec![
        section("", looks),
        section(t("Search", "Поиск"), search),
        section(t("Clipboard and emoji", "Буфер обмена и эмодзи"), kept),
    ]
}

/// How round the corners of a small screen are.
const SCREEN: f32 = 18.0;

/// The screen with its wallpaper, this wide.
fn small_screen(c: &Scheme, width: f32) -> Rectangle {
    let path = Settings::read().config.wallpaper.path.clone();

    let screen = Rectangle::new().width(width).height((width * 9.0 / 16.0).round()).radius(SCREEN).clip();

    if path.is_empty() {
        screen.fill(c.surface_container_highest)
    } else {
        screen.fill(Image::cover(scenery::still(&crate::paths::expand(&path))).thumbnail(520, 292))
    }
}

/// The launcher on a small screen, to be pulled to where it should come up.
fn placed(c: &Scheme, screen: Rectangle) -> Rectangle {
    let (width, height) = (width_of(&screen), ui::height_of(&screen));

    let settings = Settings::read();

    let look = settings.config.launcher;
    let place = settings.config.launcher_place;

    let part = width / 1920.0;
    let (wide, tall) = launcher::usual();
    let (wide, tall) = ((wide * part).round(), (tall * part).round());

    let upright = matches!(look, LauncherLook::Card | LauncherLook::Line);

    // the room it can be moved in, and a little space to the sides
    let away = if look == LauncherLook::Merged { 0.0 } else { 4.0 };
    let room = (width - wide - 8.0, height - tall - 8.0);

    let x = 4.0 + room.0 * f32::from(place.across.min(100)) / 100.0;
    let y = if upright { 4.0 + room.1 * f32::from(place.down.min(100)) / 100.0 } else { height - tall - away };

    let field = Rectangle::new().width(wide - 6.0).height(6.0).radius(3.0).fill(c.primary);

    let small = Rectangle::new().width(wide).height(tall).radius_top_left(5.0).radius_top_right(5.0);

    let small = if away > 0.0 { small.radius_bottom_left(5.0).radius_bottom_right(5.0) } else { small };

    let small = small.fill(c.surface).child(Stack::new(children![ui::at(3.0, if upright { 3.0 } else { tall - 9.0 }, field)]));

    // near the middle it stays in the middle
    let share = |at: f32, half: f32, room: f32| {
        let share = ((at - half - 4.0) / room * 100.0).clamp(0.0, 100.0);

        if (share - 50.0).abs() < 4.0 { 50 } else { share.round() as u8 }
    };

    screen
        .cursor(amane::Grab)
        .on_drag(move |point| {
            let (across, down) = (share(point.x, wide / 2.0, room.0), share(point.y, tall / 2.0, room.1));

            Settings::slide(move |config| {
                config.launcher_place.across = across;

                if upright {
                    config.launcher_place.down = down;
                }
            });
        })
        .child(Stack::new(children![ui::at(x.round(), y.round(), small)]))
}

fn bar_drawing(c: &Scheme, style: BarStyle, width: f32) -> Items {

    let piece = |x: f32, y: f32, w: f32, radius: f32| {
        Rectangle::new().width(w).height(14.0).radius(radius).fill(c.primary).translate(x, y)
    };

    let full = width - 8.0;

    match style {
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
    }
}

fn launcher_drawing(c: &Scheme, look: LauncherLook, width: f32) -> Items {
    let piece = |x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color| {
        Box::new(Rectangle::new().width(w).height(h).radius(radius).fill(color).translate(x, y)) as Box<dyn Widget>
    };

    let (ground, field, ink) = (c.primary_container, c.primary, c.on_primary_container);

    match look {
        LauncherLook::Card => {
            let (w, x) = (62.0, (width - 62.0) / 2.0);

            let mut pieces = vec![piece(x, 14.0, w, 34.0, 8.0, ground), piece(x + 5.0, 19.0, w - 10.0, 9.0, 4.5, field)];

            pieces.extend((0..5).map(|index| piece(x + 6.0 + index as f32 * 10.5, 34.0, 8.0, 8.0, 3.0, ink)));

            pieces
        }
        LauncherLook::Line => {
            let w = (width * 0.7).min(110.0);
            let x = (width - w) / 2.0;

            vec![piece(x, 22.0, w, 18.0, 9.0, ground), piece(x + 4.0, 26.0, w - 8.0, 10.0, 5.0, field)]
        }
        LauncherLook::Sheet => {
            let (w, x) = (74.0, (width - 74.0) / 2.0);

            let mut pieces = vec![piece(x, 12.0, w, 60.0, 9.0, ground)];

            pieces.extend((0..3).map(|index| piece(x + 7.0, 18.0 + index as f32 * 8.0, 30.0 + 9.0 * (index % 2) as f32, 4.0, 2.0, ink)));

            pieces.push(piece(x + 5.0, 46.0, w - 10.0, 10.0, 5.0, field));

            pieces
        }
        LauncherLook::Merged => {
            let (w, x) = (74.0, (width - 74.0) / 2.0);

            let corner = |x: f32, side| {
                Box::new(ui::at(x, 48.0, ui::boxed(10.0, 10.0, ui::shapes::inner_corner(10.0, side, ground)))) as Box<dyn Widget>
            };

            let mut pieces = vec![
                Box::new(Rectangle::new().width(w).height(46.0).radius_top_left(9.0).radius_top_right(9.0).fill(ground).translate(x, 12.0)) as Box<dyn Widget>,
                piece(0.0, 58.0, width, 6.0, 0.0, ground),
                corner(x - 10.0, ui::shapes::Side::BottomRight),
                corner(x + w, ui::shapes::Side::BottomLeft),
            ];

            pieces.extend((0..3).map(|index| piece(x + 7.0, 18.0 + index as f32 * 8.0, 30.0 + 9.0 * (index % 2) as f32, 4.0, 2.0, ink)));

            pieces.push(piece(x + 5.0, 44.0, w - 10.0, 10.0, 5.0, field));

            pieces
        }
        LauncherLook::Drawer => {
            let w = (width * 0.42).min(56.0);

            let mut pieces = vec![piece(5.0, 5.0, w, 54.0, 8.0, ground), piece(9.0, 9.0, w - 8.0, 9.0, 4.5, field)];

            pieces.extend((0..4).map(|index| {
                piece(11.0, 24.0 + index as f32 * 8.0, (w - 24.0) * (1.0 - 0.25 * (index % 2) as f32), 4.0, 2.0, ink)
            }));

            pieces
        }
    }
}

fn clock_drawing(c: &Scheme, look: ClockLook, weight: u8, width: f32) -> Items {
    let id = format!("settings clock {look:?}");

    let place = |drawing: Rectangle| vec![Box::new(ui::boxed(width, DRAWING, drawing)) as Box<dyn Widget>];

    let wide = (width - 28.0).min(96.0);

    match look {
        ClockLook::Font => {
            let sign = text("10:08", 27.0, c.primary).font("Amend4 Clock");

            place(Rectangle::new().width(width_of(&sign) + 1.0).height(ui::height_of(&sign)).child(sign))
        }
        ClockLook::Stretch => place(digits::row(&id, "10:08", (wide, 44.0), weight, c.primary)),
        ClockLook::Stacked => {
            let row = |name: &str, signs: &str, color: Color| digits::row(&format!("{id} {name}"), signs, (42.0, 22.0), weight, color);

            let rows = Column::new(children![row("hours", "10", c.primary), row("minutes", "08", c.on_surface_variant)]).gap(4.0);

            place(Rectangle::new().width(42.0).height(48.0).child(rows))
        }
        ClockLook::Hands => place(desktop::face(c, (10.0, 8.0), 52.0)),
    }
}

fn scene_drawing(c: &Scheme, scene: Scene, path: &str, width: f32) -> Items {
    let whole = Rectangle::new().width(width).height(DRAWING);

    let sample = match scene {
        Scene::Picture if path.is_empty() => whole.fill(c.surface_container_high),
        Scene::Picture => whole.fill(Image::cover(scenery::still(&crate::paths::expand(path))).thumbnail(300, 130)),
        scene => background::sample(c, scene, (width, DRAWING), 0.0),
    };

    vec![Box::new(sample.radius(14.0))]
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

        let button = ui::joined(button, (name == "less", name == "more"), squeezed(&id, ui::corner(), 10.0), squeezed(&id, ui::INNER, 4.0));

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
        .radius(ui::INNER)
        .fill(c.surface_container_highest)
        .align_child(Center, Center)
        .child(strong(value.to_string(), BODY, c.on_surface));

    Rectangle::new().width(44.0 * 3.0 + ui::ROW_GAP * 2.0).height(36.0).child(Row::new(children![less, number, more]).gap(ui::ROW_GAP))
}

fn bar(pen: Pen) -> Vec<Section> {
    let c = pen.c;

    let settings = Settings::read();
    let config = &settings.config;
    let look = &config.bar;

    let styles = drawn(pen, t("Style", "Стиль"), 6, &[
        (BarStyle::Hug, t("Hug", "Обнимает")),
        (BarStyle::Panel, t("Panel", "Полоса")),
        (BarStyle::Float, t("Float", "Парит")),
        (BarStyle::Islands, t("Islands", "Острова")),
        (BarStyle::Notch, t("Notch", "Вырез")),
        (BarStyle::SplitHug, t("Corners", "Углы")),
    ], look.style, |style, width| bar_drawing(c, style, width), |style| Settings::change(|config| config.bar.style = style));

    let thick = frame::thickness(config);

    let mut border = vec![pen.toggle("frame", icons::BORDER_OUTER, t("Border", "Обводка"), thick > 0.0, |config, on| {
        config.frame.width = if on { frame::USUAL } else { 0.0 };
    })];

    // the rest says nothing while there is no border
    if thick > 0.0 {
        border.push(pen.length(
            "frame width",
            icons::LINE_WEIGHT,
            t("Thickness", "Толщина"),
            (thick, 1.0, frame::THICKEST),
            |config, width| config.frame.width = width,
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

    border.push(pen.length(
        "frame radius",
        icons::ROUNDED_CORNER,
        t("Corners", "Углы"),
        (frame::radius(config), 0.0, frame::ROUNDEST),
        |config, radius| config.frame.radius = radius,
    ));

    let room = |value: f32| (value.clamp(0.0, bar::WIDEST), 0.0, bar::WIDEST);

    // a bar at the side has nothing above it
    let (above, below) = if look.edge.upright() {
        (t("To the edge", "До края"), t("To the windows", "До окон"))
    } else {
        (t("Above", "Сверху"), t("Below", "Снизу"))
    };

    let mut spacing = vec![
        pen.length("bar above", icons::VERTICAL_ALIGN_TOP, above, room(look.above), |config, room| config.bar.above = room),
        pen.length("bar below", icons::VERTICAL_ALIGN_BOTTOM, below, room(look.below), |config, room| config.bar.below = room),
        pen.length("bar sides", icons::WIDTH, t("At the ends", "По краям"), room(look.sides), |config, room| config.bar.sides = room),
    ];

    // what is one piece has no groups
    if look.join != Join::All {
        spacing.push(pen.length("bar apart", icons::PADDING, t("Between groups", "Между группами"), room(look.apart), |config, room| {
            config.bar.apart = room;
        }));
    }

    vec![
        section(t("Style", "Стиль"), vec![
            styles,
            pen.pick(
                "edge",
                icons::VERTICAL_ALIGN_TOP,
                t("Position", "Положение"),
                &[
                    (Edge::Top, t("Top", "Сверху")),
                    (Edge::Bottom, t("Bottom", "Снизу")),
                    (Edge::Left, t("Left", "Слева")),
                    (Edge::Right, t("Right", "Справа")),
                ],
                look.edge,
                |config, edge| config.bar.edge = edge,
            ),
            pen.percent("bar opacity", icons::OPACITY, t("Opacity", "Непрозрачность"), look.opacity, 0, |config, value| {
                config.bar.opacity = value;
            }),
        ]),
        section(t("Buttons", "Кнопки"), vec![
            pen.button(
                "settings bar arrange",
                icons::DASHBOARD_CUSTOMIZE,
                t("Buttons on the bar", "Кнопки на панели"),
                t("Arrange", "Расставить"),
                Look::Filled,
                || arrange::set(true),
            ),
            pen.pick(
                "bar join",
                icons::LINK,
                t("Joined", "Слитные"),
                &[(Join::All, t("All", "Все")), (Join::Kinds, t("By kind", "По смыслу")), (Join::Never, t("None", "Нет"))],
                look.join,
                |config, join| config.bar.join = join,
            ),
            pen.length(
                "bar size",
                icons::HEIGHT,
                t("Size", "Размер"),
                (look.size.clamp(bar::SMALLEST, bar::LARGEST), bar::SMALLEST, bar::LARGEST),
                |config, size| config.bar.size = size,
            ),
            pen.toggle("labels", icons::LABEL, t("Tooltips", "Подсказки"), look.labels, |config, on| config.bar.labels = on),
            pen.toggle("date", icons::CALENDAR_TODAY, t("Date", "Дата"), look.date, |config, on| config.bar.date = on),
            pen.pick(
                "layout sign",
                icons::LANGUAGE,
                t("Keyboard layout", "Раскладка"),
                &[(LayoutSign::Letters, t("Letters", "Буквы")), (LayoutSign::Flag, t("Flag", "Флаг"))],
                look.layout,
                |config, sign| config.bar.layout = sign,
            ),
            pen.toggle("fold tray", icons::EXPAND_MORE, t("Collapse the tray", "Сворачивать трей"), look.fold_tray, |config, on| {
                config.bar.fold_tray = on;
            }),
        ]),
        section(t("Workspaces", "Столы"), vec![
            pen.line(
                icons::GRID_VIEW,
                t("Always shown", "Видно всегда"),
                stepper(c, "workspaces", look.workspaces, (0, 10), |config, count| config.bar.workspaces = count),
            ),
            pen.pick(
                "numerals",
                icons::FORMAT_SIZE,
                t("Marks", "Знаки"),
                &[(Numerals::Arabic, "1 2 3"), (Numerals::Dots, "•••"), (Numerals::Kanji, "一二三")],
                look.numerals,
                |config, numerals| config.bar.numerals = numerals,
            ),
        ]),
        section(t("Spacing", "Отступы"), spacing),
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
    const CELL: f32 = 46.0;

    /// Around the buttons, which keep away from the edge of the picture: two round edges on top of
    /// each other leave a light line.
    const AWAY: f32 = 5.0;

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

        let x = if right { width - CELL - AWAY } else { AWAY };
        let y = if below { height - CELL - AWAY } else { AWAY };

        // round towards the middle, and along the edge of the picture in the corner it stands for
        let (inner, outer) = (squeezed(&id, 23.0, 15.0), SCREEN - AWAY);

        let radius = |is_right: bool, is_below: bool| if is_right != right && is_below != below { inner } else if is_right == right && is_below == below { outer } else { 9.0 };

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

    let screen = small_screen(c, width);

    let action = *CORNERS[chosen](&mut now);

    let list = corner_choices().map(|(known, symbol, name)| {
        let id = format!("settings action {known:?}");
        let on = known == action;

        let ink = if on { c.on_secondary_container } else { c.on_surface };

        let row = Rectangle::new()
            .width(pen.width - PAD * 2.0 - width - 20.0)
            .height(36.0)
            .radius(squeezed(&id, ui::corner(), 10.0))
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

/// Light, dark, or whatever everything else is.
fn mode_choice(c: &Scheme, id: &str, chosen: Option<Option<Mode>>, choose: impl Fn(Option<Mode>) + Clone + 'static) -> Rectangle {
    const WIDE: f32 = 40.0;
    const TALL: f32 = 36.0;

    let list = [(None, icons::CONTRAST), (Some(Mode::Light), icons::LIGHT_MODE), (Some(Mode::Dark), icons::DARK_MODE)];

    let cells = list.into_iter().enumerate().map(|(index, (mode, symbol))| {
        let id = format!("{id} {mode:?}");

        let on = chosen == Some(mode);

        let part = glide(format!("{id} chosen"), if on { 1.0 } else { 0.0 }, QUICK);
        let ink = mix(c.on_surface_variant, c.on_primary, part);

        let cell = Rectangle::new()
            .width(WIDE)
            .height(TALL)
            .fill(lit(&id, mix(c.surface_container_highest, c.primary, part), ink))
            .align_child(Center, Center)
            .child(icon(symbol, 20.0, ink));

        let choose = choose.clone();

        Box::new(tap(ui::chosen_round(&id, cell, (index == 0, index == 2), on, TALL), &id, move || choose(mode))) as Box<dyn Widget>
    });

    Rectangle::new().width(WIDE * 3.0 + ui::ROW_GAP * 2.0).height(TALL).child(Row::new(cells.collect()).gap(ui::ROW_GAP))
}

/// Which widgets there are, and which of them are light or dark on their own.
fn widgets(pen: Pen, config: &Config) -> Vec<Part> {
    use crate::config::WidgetKind;

    let c = pen.c;

    let there = || config.widgets.iter().filter(|placement| desktop::exists(placement.kind));

    let mut shown = there().filter(|placement| placement.shown).map(|placement| placement.mode);

    // what they have in common, if they do
    let same = shown.next().filter(|first| shown.all(|mode| mode == *first));

    let mut parts = vec![pen.line(
        icons::CONTRAST,
        t("All widgets", "Все виджеты"),
        mode_choice(c, "mode of all", same, |mode| desktop::set_mode(None, mode)),
    )];

    for placement in there() {
        let kind = placement.kind;

        let symbol = match kind {
            WidgetKind::Clock => icons::SCHEDULE,
            WidgetKind::Media => icons::MUSIC_NOTE,
            WidgetKind::Weather => icons::PARTLY_CLOUDY_DAY,
            WidgetKind::Calendar => icons::CALENDAR_TODAY,
            WidgetKind::Resources => icons::MEMORY,
            WidgetKind::Todo => icons::CHECKLIST,
            WidgetKind::Plugin(name) => keep(&plugins::item_symbol(name)),
        };

        let id = format!("shown {kind:?}");

        let flip = switch(c, &id, placement.shown, move |_| desktop::toggle_widget(kind));

        // one that is not there has no colour to choose
        let control = if placement.shown {
            let modes = mode_choice(c, &format!("mode of {kind:?}"), Some(placement.mode), move |mode| desktop::set_mode(Some(kind), mode));

            let wide = width_of(&modes) + 14.0 + width_of(&flip);

            Rectangle::new().width(wide).height(36.0).child(Row::new(children![modes, flip]).gap(14.0).align(Center))
        } else {
            flip
        };

        let row = format!("row {id}");

        let Part { words, body } = pen.line(symbol, desktop::name_of(kind), control);

        let body = body.fill(lit(&row, surface::inner(c.surface_container), c.on_surface));

        parts.push(Part { words, body: tap(body, &row, move || desktop::toggle_widget(kind)) });
    }

    parts
}

/// What the load widget looks like, drawn with made-up numbers.
fn load_drawing(c: &Scheme, style: LoadStyle, width: f32) -> Items {
    let wide = (width - 28.0).min(116.0);

    let place = |drawing: Rectangle| vec![Box::new(ui::boxed(width, DRAWING, drawing)) as Box<dyn Widget>];

    const EACH: f32 = 38.0;

    let three = |each: &dyn Fn(f32, Color) -> Box<dyn Widget>| {
        let drawn = [(0.62, c.primary), (0.8, c.secondary), (0.4, c.tertiary)].map(|(part, color)| each(part, color));

        place(Rectangle::new().width(3.0 * EACH + 2.0 * 8.0).height(EACH).child(Row::new(Vec::from(drawn)).gap(8.0)))
    };

    match style {
        LoadStyle::Card => {
            const LOAD: [f32; 12] = [0.2, 0.3, 0.24, 0.5, 0.42, 0.66, 0.5, 0.58, 0.36, 0.7, 0.62, 0.78];

            place(Rectangle::new().width(wide).height(EACH).radius(8.0).clip().child(ui::shapes::graph(&LOAD, wide, EACH, c.primary, alpha(c.primary, 0.25))))
        }
        LoadStyle::Rings => {
            let wave = || ui::shapes::Wave { stroke: 4.0, swing: 1.4, length: 13.0, phase: 0.0 };

            three(&|part, color| Box::new(ui::boxed(EACH, EACH, ui::shapes::wavy_ring(EACH, part, wave(), color, ui::track(c, color)))))
        }
        LoadStyle::Liquid => three(&|part, color| {
            let glass = Rectangle::new().width(EACH).height(EACH).radius(ui::tile_corner(EACH)).clip().fill(ui::track(c, color));

            Box::new(glass.child(ui::shapes::liquid(EACH, EACH, part, part * 9.0, color, alpha(color, 0.45))))
        }),
    }
}

fn desk(pen: Pen) -> Vec<Section> {
    let c = pen.c;

    let settings = Settings::read();
    let config = &settings.config;

    let mut places: Vec<Part> = vec![pen.button(
        "settings arrange",
        icons::DASHBOARD_CUSTOMIZE,
        t("Widgets on the desktop", "Виджеты на столе"),
        t("Arrange", "Расставить"),
        Look::Filled,
        || {
            // it would lie on what is being moved, and comes back afterwards
            close_window(NAME);
            desktop::set_editing(true);
            desktop::when_done(|| open_at(Page::Desktop));
        },
    )];

    places.push(pen.toggle("widget grid", icons::GRID_ON, t("Grid", "Сетка"), config.widget_grid.on, |config, on| config.widget_grid.on = on));

    if config.widget_grid.on {
        places.push(pen.number(
            "settings grid step",
            icons::STRAIGHTEN,
            t("Grid step", "Шаг сетки"),
            (config.widget_grid.step, 16.0, 128.0),
            t(" px", " пикс."),
            |step| Settings::slide(move |config| config.widget_grid.step = (step / 8.0).round() * 8.0),
        ));
    }

    let load = drawn(
        pen,
        t("System", "Система"),
        3,
        &[
            (LoadStyle::Card, t("Card", "Карточка")),
            (LoadStyle::Rings, t("Rings", "Кольца")),
            (LoadStyle::Liquid, t("Liquid", "Жидкость")),
        ],
        config.load_style,
        |style, width| load_drawing(c, style, width),
        |style| Settings::change(|config| config.load_style = style),
    );

    let music = vec![
        pen.toggle("cover colors", icons::PALETTE, t("Colors of the cover", "Цвета обложки"), config.cover_colors, |config, on| {
            config.cover_colors = on;
        }),
        pen.toggle("cover back", icons::LANDSCAPE, t("Cover behind it", "Обложка фоном"), config.cover_back, |config, on| {
            config.cover_back = on;
        }),
        pen.switched("lyrics", icons::SUBJECT, t("Lyrics", "Тексты песен"), "lrclib.net", config.lyrics, |on| {
            Settings::change(|config| config.lyrics = on);
        }),
    ];

    vec![
        section("", places),
        section(t("Widgets", "Виджеты"), widgets(pen, config)),
        section(t("Clock", "Часы"), dials::<DeskDial>(pen, &config.clock)),
        section(t("System", "Система"), vec![load]),
        section(t("Player", "Плеер"), music),
        section(t("Hot corners", "Активные углы"), vec![corners(pen, Shown::read().corner)]),
    ]
}

/// A clock with settings of its own.
trait Dial: 'static {
    const ID: &'static str;
    /// The field its own two colours are typed into.
    const FIELD: &'static str;

    fn face(config: &mut Config) -> &mut ClockFace;

    fn look(look: ClockLook);
}

/// The clock on the desktop.
struct DeskDial;

impl Dial for DeskDial {
    const ID: &'static str = "clock";
    const FIELD: &'static str = DESK_GRADIENT;

    fn face(config: &mut Config) -> &mut ClockFace {
        &mut config.clock
    }

    fn look(look: ClockLook) {
        desktop::set_clock(look);
    }
}

/// How a clock looks.
fn dials<D: Dial>(pen: Pen, face: &ClockFace) -> Vec<Part> {
    let mut rows = vec![drawn(
        pen,
        t("Clock", "Часы"),
        4,
        &[
            (ClockLook::Font, t("Font", "Шрифт")),
            (ClockLook::Stretch, t("Stretch", "Растяжимые")),
            (ClockLook::Stacked, t("Stacked", "Столбиком")),
            (ClockLook::Hands, t("Hands", "Стрелки")),
        ],
        face.look,
        |look, width| clock_drawing(pen.c, look, face.weight, width),
        D::look,
    )];

    // the font and the hands bring their own
    if matches!(face.look, ClockLook::Stretch | ClockLook::Stacked) {
        rows.push(pen.line(
            icons::LINE_WEIGHT,
            t("Weight", "Толщина"),
            stepper(pen.c, &format!("{} weight", D::ID), u32::from(face.weight), (1, 9), |config, weight| D::face(config).weight = weight as u8),
        ));
    }

    rows.push(gradients::<D>(pen, &face.gradient));

    if !face.gradient.is_empty() {
        rows.push(pen.line(
            icons::EDIT,
            t("Own colors", "Свои цвета"),
            pen.input(D::FIELD, "#ffd166 #ef476f", 190.0, |colors| {
                if desktop::two_colors(&colors, (Color::BLACK, Color::BLACK)).is_some() {
                    Settings::change(|config| D::face(config).gradient = String::from(colors.trim()));
                }
            }),
        ));

        rows.push(pen.pick(
            &format!("{} gradient way", D::ID),
            icons::SWAP_VERT,
            t("Direction", "Направление"),
            &[(false, t("Down", "Вниз")), (true, t("Across", "Вбок"))],
            face.across,
            |config, across| D::face(config).across = across,
        ));
    }

    rows.push(pen.toggle(&format!("{} date", D::ID), icons::EVENT, t("Date", "Дата"), face.date, |config, on| D::face(config).date = on));

    rows
}

/// Pairs of colours for the clock, the first of which is one alone.
fn gradients<D: Dial>(pen: Pen, chosen: &str) -> Part {
    const READY: [&str; 7] = ["", "theme", "#ffd166 #ef476f", "#ff9a76 #8f5bd6", "#9be7ff #3f6ae0", "#c6f68d #17a398", "#ffffff #8a94a6"];
    const DOT: f32 = 34.0;

    let c = pen.c;

    let dots = READY.iter().map(|ready| {
        let id = format!("{} gradient {ready}", D::ID);
        let on = *ready == chosen;

        let part = glide(format!("{id} on"), if on { 1.0 } else { 0.0 }, QUICK);

        let dot = Rectangle::new().width(DOT - 8.0 * part).height(DOT - 8.0 * part).radius(squeezed(&id, DOT / 2.0, 10.0));

        let dot = match desktop::two_colors(ready, (c.primary, c.tertiary)) {
            Some((first, second)) => dot.fill(Gradient::linear(180.0, [(0.0, first), (1.0, second)])),
            None => dot.fill(c.primary),
        };

        let ring = Rectangle::new().width(DOT).height(DOT).radius(Full).border(2.0, alpha(c.primary, part)).align_child(Center, Center).child(dot);

        Box::new(tap(ring, &id, move || Settings::change(|config| D::face(config).gradient = String::from(*ready)))) as Box<dyn Widget>
    });

    let row = Row::new(dots.collect()).gap(6.0);

    let wide = READY.len() as f32 * (DOT + 6.0) - 6.0;

    pen.line(icons::GRADIENT, t("Gradient", "Градиент"), Rectangle::new().width(wide).height(DOT).child(row))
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

        rows.push(pen.length(
            "dock size",
            icons::FORMAT_SIZE,
            t("Icon size", "Размер иконок"),
            (dock.size.clamp(24.0, 64.0), 24.0, 64.0),
            |config, size| config.dock.size = size,
        ));

        rows.push(pen.length(
            "dock distance",
            icons::VERTICAL_ALIGN_BOTTOM,
            t("Distance", "Отступ снаружи"),
            (dock.distance.clamp(0.0, 48.0), 0.0, 48.0),
            |config, room| config.dock.distance = room,
        ));
    }

    vec![section("", rows)]
}

fn notifications(pen: Pen) -> Vec<Section> {
    let config = Settings::read().config.clone();

    let (notifications, level) = (&config.notifications, &config.level);

    vec![
        section(t("Notifications", "Уведомления"), vec![
            pen.toggle("settings quiet", icons::DO_NOT_DISTURB_ON, t("Do not disturb", "Не беспокоить"), notifications.quiet, |config, on| {
                config.notifications.quiet = on;
            }),
            pen.options("sound", icons::MUSIC_NOTE, t("Sound", "Звук"), &sound::names(), notifications.sound, |chosen| {
                Settings::change(|config| config.notifications.sound = chosen);

                // to hear what it is
                sound::play(chosen);
            }),
            pen.toggle("settings drives", icons::USB, t("USB sticks and drives", "Флешки и USB-диски"), notifications.drives, |config, on| {
                config.notifications.drives = on;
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
            pen.button("settings notify", icons::NOTIFICATIONS, t("Test notification", "Проверка"), t("Send", "Отправить"), Look::Tonal, || {
                Note::new(t("Test notification", "Пробное уведомление"), t("It comes up here", "Оно появляется здесь"))
                    .aloud()
                    .action("settings", t("Settings", "Настройки"), || open_at(Page::Notifications))
                    .send();
            }),
        ]),
        section(t("Volume and brightness", "Громкость и яркость"), vec![
            pen.pick(
                "level look",
                icons::VOLUME_UP,
                t("Look", "Вид"),
                &[(LevelLook::Slider, t("Slider", "Ползунок")), (LevelLook::Wave, t("Wave", "Волна"))],
                level.look,
                |config, look| {
                    config.level.look = look;

                    level::show();
                },
            ),
            pen.pick(
                "level wall",
                icons::WEB_ASSET,
                t("Position", "Положение"),
                &[
                    (Wall::Left, t("Left", "Слева")),
                    (Wall::Right, t("Right", "Справа")),
                    (Wall::Top, t("Top", "Сверху")),
                    (Wall::Bottom, t("Bottom", "Снизу")),
                ],
                level.wall,
                |config, wall| {
                    config.level.wall = wall;

                    level::show();
                },
            ),
            pen.toggle("level number", icons::PIN, t("Number", "Число"), level.number, |config, on| {
                config.level.number = on;

                level::show();
            }),
        ]),
    ]
}

fn capture(pen: Pen) -> Vec<Section> {
    let capture = Settings::read().config.capture.clone();

    let sharing = sharing_rows(pen);

    let mut sections = vec![
        section(t("Screenshots", "Снимки"), vec![
            pen.line(
                icons::PHOTO_LIBRARY,
                t("Folder", "Папка"),
                pen.input("settings shots", "~/Pictures/Screenshots", pen.beside(), |folder| {
                    Settings::change(|config| config.capture.folder = folder);
                }),
            ),
            pen.toggle("instant", icons::BOLT, t("Copy right after selecting", "Копировать сразу после выделения"), capture.instant, |config, on| {
                config.capture.instant = on;
            }),
            pen.toggle("keep", icons::SAVE, t("Save what is copied", "Сохранять скопированное"), capture.keep, |config, on| {
                config.capture.keep = on;
            }),
            pen.length("capture radius", icons::ROUNDED_CORNER, t("Corners", "Углы"), (capture.radius.clamp(0.0, 48.0), 0.0, 48.0), |config, radius| {
                config.capture.radius = radius;
            }),
            pen.toggle("capture round", icons::IMAGE, t("Round corners in the picture", "Скруглять и сам снимок"), capture.round, |config, on| {
                config.capture.round = on;
            }),
        ]),
        section(t("Recordings", "Записи"), vec![pen.line(
            icons::MOVIE,
            t("Folder", "Папка"),
            pen.input("settings videos", "~/Videos/Recordings", pen.beside(), |folder| {
                Settings::change(|config| config.capture.videos = folder);
            }),
        )]),
    ];

    if !sharing.is_empty() {
        sections.push(section(t("Screen sharing", "Показ экрана"), sharing));
    }

    sections
}

/// Whether programs that want to show the screen ask with our window.
fn sharing_rows(pen: Pen) -> Vec<Part> {
    let sharing = Sharing::read();

    let control = match &sharing.standing {
        Standing::Elsewhere => return Vec::new(),
        Standing::Done => ui::boxed(40.0, 40.0, icon(icons::CHECK_CIRCLE, 24.0, pen.c.primary)),
        Standing::Missing(_) => ui::boxed(40.0, 40.0, icon(icons::ERROR, 24.0, pen.c.error)),
        Standing::Ready(_) => {
            ui::button(pen.c, "sharing set up", Some(icons::CONSTRUCTION), t("Set up", "Настроить"), Look::Tonal, || {
                std::thread::spawn(sharing::set_up);
            })
        }
    };

    let detail = if sharing.trouble.is_empty() { sharing::detail(&sharing.standing) } else { sharing.trouble.clone() };

    vec![pen.detailed(icons::SCREEN_SHARE, t("Choose in amend4", "Выбор в amend4"), &detail, control)]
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

        let badge = Rectangle::new().width(32.0).height(32.0).radius(ui::tile_corner(32.0)).fill(fill).align_child(Center, Center).child(Row::new(vec![sign]));

        let id = format!("plugin {}", plugin.name);
        let known = plugin.name.clone();

        let words = Column::new(if broken {
            children![strong(plugin.title.as_str(), BODY, c.on_surface), text(plugin.error.as_str(), SMALL, c.error).elide()]
        } else {
            children![strong(plugin.title.as_str(), BODY, c.on_surface)]
        })
        .gap(1.0)
        .width(Parent);

        let (asked, gone) = (plugin.name.clone(), plugin.name.clone());

        // a click on the bin only asks, and the answer stands in its place
        let (controls, wide): (Items, f32) = if Shown::read().leaving == plugin.name {
            let keep = ui::button(c, &format!("{id} keep"), None, t("Cancel", "Отмена"), Look::Tonal, || Shown::write().leaving.clear());

            let name = format!("{id} delete");

            let label = strong(t("Delete", "Удалить"), BODY, c.on_error);

            let delete = Rectangle::new()
                .width(width_of(&label) + 40.0)
                .height(ui::BUTTON)
                .radius(squeezed(&name, ui::corner(), 10.0))
                .fill(lit(&name, c.error, c.on_error))
                .align_child(Center, Center)
                .child(label);

            let delete = tap(delete, &name, move || {
                Shown::write().leaving.clear();

                plugins::remove(&gone);
            });

            let wide = width_of(&keep) + 8.0 + width_of(&delete);

            (children![keep, delete], wide)
        } else {
            let bin = ui::icon_button(c, &format!("{id} bin"), icons::DELETE, 36.0, Look::Plain, move || {
                Shown::write().leaving.clone_from(&asked);
            });

            let switch = switch(c, &id, on, move |on| plugins::switch(&known, on));

            let wide = width_of(&bin) + 8.0 + width_of(&switch);

            (children![bin, switch], wide)
        };

        row.body = pen.cell(ROW).child(
            Row::new(children![
                badge,
                Rectangle::new()
                    .width(pen.width - PAD * 2.0 - TEXT - 8.0 - wide)
                    .height(44.0)
                    .align_child(Start, Center)
                    .child(words),
                Rectangle::new().width(wide).height(ui::BUTTON).align_child(Start, Center).child(Row::new(controls).gap(8.0).align(Center)),
            ])
            .gap(TEXT - 32.0)
            .align(Center),
        );

        let mut rows = vec![row];

        if on {
            rows.extend(plugin.options.iter().flat_map(|option| plugin_option(pen, &plugin.name, option)));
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

            start(&format!("xdg-open {}", quote(&folder.to_string_lossy())));
        }),
    )]));

    sections
}

/// What is chosen with what opens the list of the others, and that list: whether each line is the
/// chosen one, what it shows in which colour, and what choosing it does.
fn unfolding(
    pen: Pen,
    key: &'static str,
    (symbol, name): (&str, &str),
    chosen: impl Widget + 'static,
    lines: impl FnOnce() -> Vec<(bool, Box<dyn Fn(Color) -> Row>, Box<dyn Fn()>)>,
) -> Vec<Part> {
    const LINE: f32 = 44.0;
    const LINES: f32 = 6.0;

    let c = pen.c;

    let open = Shown::read().fonts == key;

    let turn = spring(format!("{key} turn"), if open { 180.0 } else { 0.0 });

    let mark = Rectangle::new().width(24.0).height(24.0).rotate(turn).child(icon(icons::EXPAND_MORE, 24.0, c.on_surface_variant));

    let button = Rectangle::new()
        .width(width_of(&chosen) + 24.0 + 8.0 + 28.0)
        .height(40.0)
        .radius(squeezed(key, ui::corner(), 10.0))
        .fill(lit(key, c.surface_container_highest, c.on_surface))
        .align_child(Center, Center)
        .child(Row::new(children![chosen, mark]).gap(8.0).align(Center));

    let button = tap(button, key, move || Shown::write().fonts = if open { "" } else { key });

    let mut parts = vec![pen.line(symbol, name, button)];

    if open {
        let rows = lines().into_iter().enumerate().map(|(index, (is, line, choose))| {
            let ink = if is { c.on_secondary_container } else { c.on_surface };

            let mut row: Items = vec![Box::new(ui::fill_width(24.0).align_child(Start, Center).child(line(ink)))];

            if is {
                row.push(Box::new(icon(icons::CHECK, 20.0, ink)));
            }

            let row = Row::new(row).align(Center).width(Parent);

            Box::new(ui::list_row(c, &format!("{key} {index}"), is, LINE, row, move |_| choose())) as Box<dyn Widget>
        });

        let inside = pen.width - PAD * 2.0;

        let rows = Column::new(rows.collect()).width(inside);

        let tall = ui::height_of(&rows).min(LINE * LINES);

        let body = pen.cell(tall + 16.0).child(ui::scroll(c, keep(&format!("{key} list")), (inside + PAD, tall), PAD, rows));

        parts.push(Part { words: String::from(name), body });
    }

    parts
}

/// A font to write with, for the options of plugins.
fn font(pen: Pen, key: &'static str, name: &str, chosen: &str, set: impl Fn(serde_json::Value) + Clone + 'static) -> Vec<Part> {
    let title = |font: &str| String::from(if font.is_empty() { t("Drawn", "Рисованный") } else { font });

    // the name is written in the font itself
    let label = strong(title(chosen), BODY, pen.c.on_surface);
    let label = if chosen.is_empty() { label } else { label.font(chosen) };

    unfolding(pen, key, ("", name), label, || {
        std::iter::once("")
            .chain(crate::fonts::families().iter().map(String::as_str))
            .map(|font| {
                let set = set.clone();

                let line = move |ink| Row::new(children![strong(title(font), BODY, ink)]);

                (font == chosen, Box::new(line) as Box<dyn Fn(Color) -> Row>, Box::new(move || set(json!(font))) as Box<dyn Fn()>)
            })
            .collect()
    })
}

/// The font emoji are drawn with, shown by a few of them.
fn emoji_font(pen: Pen) -> Vec<Part> {
    let title = (icons::MOOD, t("Emoji", "Эмодзи"));

    let line = |font: &'static EmojiFont, ink: Color| {
        let mut row: Items = ["😀", "🐱", "🍕"]
            .into_iter()
            .filter_map(|emoji| ui::emoji_in(Some(font), emojis::get(emoji)?, 22.0))
            .map(|picture| Box::new(picture) as Box<dyn Widget>)
            .collect();

        row.push(Box::new(ui::space(4.0, 22.0)));
        row.push(Box::new(strong(font.name.as_str(), BODY, ink)));

        Row::new(row).gap(4.0).align(Center)
    };

    let Some(chosen) = emoji::font(&Settings::read().config.emoji_font) else {
        return vec![pen.fact(title.0, title.1, t("No color font", "Нет цветного шрифта"))];
    };

    let fonts = crate::fonts::emoji();

    let label = line(chosen, pen.c.on_surface);

    if fonts.len() < 2 {
        let label = Rectangle::new().width(width_of(&label)).height(40.0).align_child(End, Center).child(label);

        return vec![pen.line(title.0, title.1, label)];
    }

    unfolding(pen, "settings emoji", title, label, || {
        fonts
            .iter()
            .map(|font| {
                let choose = || Settings::change(|config| config.emoji_font.clone_from(&font.name));

                (font == chosen, Box::new(move |ink| line(font, ink)) as Box<dyn Fn(Color) -> Row>, Box::new(choose) as Box<dyn Fn()>)
            })
            .collect()
    })
}

fn plugin_option(pen: Pen, plugin: &str, option: &plugins::Choice) -> Vec<Part> {
    let value = plugins::option(plugin, option);

    let (name, id) = (String::from(plugin), option.id.clone());

    let set = move |value: serde_json::Value| plugins::set_option(&name, &id, value);

    let key = keep(&format!("option {plugin} {}", option.id));

    vec![match &option.kind {
        ChoiceKind::Font => return font(pen, key, &option.name, value.as_str().unwrap_or(""), set),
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
            let field = option_field(plugin, &option.id);

            if FILLED.with_borrow_mut(|filled| filled.insert(field)) {
                TextInput::set_text(field, value.as_str().unwrap_or(""));
            }

            pen.line("", &option.name, pen.input(field, "", pen.beside(), move |text| set(json!(text))))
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
    }]
}

fn releases(pen: Pen, updates: &Updates) -> Part {
    const TALL: f32 = 300.0;

    let c = pen.c;

    let inside = pen.width - PAD * 2.0;

    let mut rows: Items = Vec::new();

    for (index, release) in updates.releases.iter().enumerate() {
        if index > 0 {
            rows.push(Box::new(ui::space(1.0, 12.0)));
        }

        let day = NaiveDate::parse_from_str(&release.day, "%Y-%m-%d")
            .map_or_else(|_| release.day.clone(), |day| format!("{} {}", day_month(day.day(), day.month()), day.year()));

        rows.push(Box::new(
            Row::new(children![strong(release.version.as_str(), BODY, c.primary), text(day, SMALL, c.on_surface_variant)]).gap(10.0).align(Center),
        ));

        for change in &release.changes {
            let mut letters = change.chars();

            let change: String = letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect();

            let line = text(change, BODY, c.on_surface).wrap();

            let wide = inside - 18.0;
            let tall = line.height_in(wide).ceil();

            let dot = Rectangle::new().width(6.0).height(6.0).radius(Full).fill(c.primary);

            rows.push(Box::new(
                Row::new(children![
                    Rectangle::new().width(18.0).height(tall.min(22.0)).align_child(Start, Center).child(dot),
                    Rectangle::new().width(wide).height(tall).child(line),
                ])
                .align(Start),
            ));
        }
    }

    if rows.is_empty() {
        let says = match &updates.step {
            Step::Unknown | Step::Checking => t("Looking for releases", "Ищу релизы"),
            Step::Failed(error) => error.as_str(),
            _ => t("This branch has no releases yet", "В этой ветке ещё нет релизов"),
        };

        rows.push(Box::new(text(says, BODY, c.on_surface_variant).elide()));
    }

    let rows = Column::new(rows).gap(4.0).width(inside);

    let tall = ui::height_of(&rows).min(TALL);

    let body = pen.cell(tall + 24.0).child(ui::scroll(c, "settings releases list", (inside + PAD, tall), PAD, rows));

    Part { words: String::from(t("What's new", "Что нового")), body }
}

fn updating(pen: Pen, chosen: &UpdateSettings) -> Vec<Part> {
    if updates::packaged() {
        return vec![pen.fact(icons::UPDATE, t("Updates", "Обновления"), t("By the package manager", "Через менеджер пакетов"))];
    }

    let updates = Updates::read();

    let check = (t("Check", "Проверить"), updates::check as fn());
    let update = (t("Update", "Обновить"), updates::update as fn());

    let (state, act) = match &updates.step {
        Step::Unknown => (String::new(), Some(check)),
        Step::Checking => (String::from(t("Checking", "Проверяю")), None),
        Step::Latest => (String::from(t("Up to date", "Установлена последняя")), Some(check)),
        Step::Newer(count) => {
            let changes = t(if *count == 1 { "change" } else { "changes" }, plural(u64::from(*count), "изменение", "изменения", "изменений"));

            (format!("{count} {changes}"), Some(update))
        }
        Step::Switch => (format!("{} {}", t("Switches to", "Переход на"), updates::branch()), Some(update)),
        Step::Apart => (String::from(t("Replaces your own build", "Заменит вашу сборку")), Some(update)),
        Step::Loading => (String::from(t("Downloading", "Скачиваю")), None),
        Step::Building => (String::from(t("Building, takes minutes", "Собираю, это минуты")), None),
        Step::NeedsRoot => (String::from(t("Built", "Собрано")), Some((t("Install", "Установить"), updates::install_as_root as fn()))),
        Step::Installed => (String::from(t("Installed", "Установлено")), Some((t("Restart", "Перезапустить"), crate::restart::again as fn()))),
        Step::Failed(error) => (error.clone(), Some(check)),
    };

    let control = match act {
        Some((label, act)) => ui::button(pen.c, "settings update", None, label, Look::Tonal, act),
        None => ui::boxed(40.0, 40.0, icon(icons::HOURGLASS_EMPTY, 24.0, pen.c.on_surface_variant)),
    };

    let open = Shown::read().fonts == NEWS;

    let asks = updates.releases.is_empty() && matches!(updates.step, Step::Unknown | Step::Failed(_));

    let news = ui::button(pen.c, NEWS, None, t("What's new", "Что нового"), if open { Look::Filled } else { Look::Tonal }, move || {
        Shown::write().fonts = if open { "" } else { NEWS };

        if asks && !open {
            updates::check();
        }
    });

    let control = Rectangle::new()
        .width(width_of(&news) + 8.0 + width_of(&control))
        .height(ui::height_of(&news).max(ui::height_of(&control)))
        .child(Row::new(children![news, control]).gap(8.0).align(Center));

    let mut parts = vec![pen.detailed(icons::UPDATE, t("Version", "Версия"), &state, control)];

    if open {
        parts.push(releases(pen, &updates));
    }

    parts.push(
        pen.pick(
            "update mode",
            icons::NOTIFICATIONS,
            t("When there is a newer one", "Когда есть новая"),
            &[
                (UpdateMode::Off, t("Do not check", "Не проверять")),
                (UpdateMode::Tell, t("Tell", "Сообщать")),
                (UpdateMode::Install, t("Install", "Ставить")),
            ],
            chosen.mode,
            |config, mode| config.updates.mode = mode,
        ),
    );

    let current = updates::branch();

    let label = |name: &str, ink: Color| Row::new(children![strong(name, BODY, ink)]);

    parts.extend(unfolding(pen, "settings branch", (icons::SHUFFLE, t("Branch", "Ветка")), label(&current, pen.c.on_surface), || {
        let missing = std::iter::once(&current).filter(|current| !updates.branches.contains(current));

        missing
            .chain(&updates.branches)
            .map(|name| {
                let (shown, name) = (name.clone(), name.clone());

                let is = shown == current;

                let line = move |ink| Row::new(children![strong(shown.as_str(), BODY, ink)]);

                let choose = move || {
                    Settings::change(|config| config.updates.branch.clone_from(&name));

                    updates::check();
                };

                (is, Box::new(line) as Box<dyn Fn(Color) -> Row>, Box::new(choose) as Box<dyn Fn()>)
            })
            .collect()
    }));

    parts
}

fn opening(pen: Pen) -> Vec<Section> {
    let openers = Openers::read();

    fn line(c: &Scheme, opener: Option<&Opener>, ink: Color) -> Row {
        let name = strong(opener.map_or(t("Not chosen", "Не выбрано"), |opener| opener.name.as_str()), BODY, ink);

        match opener {
            Some(opener) => Row::new(children![ui::app(c, opener.id.trim_end_matches(".desktop"), 24.0), name]),
            None => Row::new(children![name]),
        }
        .gap(10.0)
        .align(Center)
    }

    let kinds = openers::KINDS.iter().zip(&openers.choices).flat_map(|(kind, choice)| {
        let title = (kind.symbol, t(kind.english, kind.russian));

        if choice.able.is_empty() && choice.chosen.is_none() {
            return vec![pen.fact(title.0, title.1, t("No programs", "Нет программ"))];
        }

        let ink = if choice.chosen.is_some() { pen.c.on_surface } else { pen.c.on_surface_variant };

        unfolding(pen, kind.key, title, line(pen.c, choice.chosen.as_ref(), ink), || {
            let other = choice.chosen.iter().filter(|chosen| !choice.able.contains(chosen));

            std::iter::once(None)
                .chain(other.chain(&choice.able).map(Some))
                .map(|opener| {
                    let is = opener == choice.chosen.as_ref();
                    let opener = opener.cloned();
                    let id = opener.as_ref().map(|opener| opener.id.clone());

                    let scheme = *pen.c;

                    let shown = move |ink| line(&scheme, opener.as_ref(), ink);

                    (is, Box::new(shown) as Box<dyn Fn(Color) -> Row>, Box::new(move || openers::choose(kind, id.clone())) as Box<dyn Fn()>)
                })
                .collect()
        })
    });

    let mut rows: Vec<Part> = kinds.collect();

    if !openers.trouble.is_empty() {
        rows.push(pen.detailed(icons::ERROR, t("Could not be saved", "Не удалось сохранить"), &openers.trouble, ui::boxed(0.0, 0.0, ui::space(0.0, 0.0))));
    }

    let files = pen.switched(
        "file window",
        icons::FOLDER_OPEN,
        t("Choose files in amend4", "Выбирать файлы в окне amend4"),
        t("For programs that ask the system, and Qt 6 ones opened from here", "Для программ, которые спрашивают систему, и для Qt 6, открытых отсюда"),
        Settings::read().config.file_window,
        |on| Settings::change(|config| config.file_window = on),
    );

    vec![section("", rows), section(t("Window for files", "Окно выбора файлов"), vec![files])]
}

const PASSWORDS: [&str; 3] = ["settings old password", "settings new password", "settings same password"];

const MASTER: &str = "settings master password";

thread_local! {
    static TYPED: RefCell<[String; 3]> = RefCell::default();
    static MASTERED: RefCell<String> = RefCell::default();
}

fn forget_passwords() {
    TYPED.take();

    for field in PASSWORDS {
        TextInput::set_text(field, "");
    }
}

fn forget_master() {
    MASTERED.take();

    TextInput::set_text(MASTER, "");
}

fn send_passwords() {
    let [old, new, again] = TYPED.take();

    forget_passwords();

    account::change_password(old, new, &again);
}

fn password_field(pen: Pen, index: usize, symbol: &str, name: &str) -> Part {
    let input = TextInput::new(PASSWORDS[index])
        .password()
        .on_change(move |text| TYPED.with_borrow_mut(|typed| typed[index] = text))
        .on_submit(|_| send_passwords());

    pen.line(symbol, name, ui::field(pen.c, None, pen.beside(), 40.0, input))
}

fn told(account: &Account, about: About, usual: &str) -> String {
    account.told(about).map_or_else(|| String::from(usual), |told| told.text.clone())
}

fn person(pen: Pen, account: &Account) -> Part {
    const FACE: f32 = 96.0;
    const GAP: f32 = 20.0;

    let c = pen.c;

    let mut buttons: Items = Vec::new();

    if account.able && account.picture.is_some() {
        buttons.push(Box::new(ui::button(c, "account remove", None, t("Remove", "Убрать"), Look::Plain, account::remove_picture)));
    }

    if account.able {
        let label = t("Change picture", "Сменить аватарку");

        buttons.push(Box::new(ui::button(c, "account picture", Some(icons::IMAGE), label, Look::Tonal, account::choose_picture)));
    }

    let buttons = Row::new(buttons).gap(8.0);

    let missing = t("The package accountsservice is needed for changes", "Для изменений нужен пакет accountsservice");
    let detail = told(account, About::Picture, if account.able { &account.login } else { missing });

    let ink = if account.told(About::Picture).is_some_and(|told| told.wrong) { c.error } else { c.on_surface_variant };

    let inside = pen.width - PAD * 2.0;
    let room = inside - FACE - GAP;
    let wide = width_of(&buttons);
    let beside = room - wide > 180.0;

    let words = |width: f32| {
        Rectangle::new().width(width).height(56.0).align_child(Start, Center).child(
            Column::new(children![strong(account.shown(), 22.0, c.on_surface).elide(), text(detail.as_str(), BODY, ink).elide()]).gap(2.0).width(Parent),
        )
    };

    let row = if beside {
        Row::new(children![ui::avatar(c, FACE), ui::space(GAP, 1.0), words(room - wide), buttons])
    } else {
        Row::new(children![ui::avatar(c, FACE), ui::space(GAP, 1.0), Column::new(children![words(room), buttons]).gap(4.0)])
    };

    Part {
        words: format!("{} {} {}", t("Picture avatar", "Аватарка фото"), account.shown(), account.login),
        body: pen.cell(FACE + PAD * 2.0).child(row.align(Center)),
    }
}

fn user(pen: Pen) -> Vec<Section> {
    let account = Account::read();

    let mut about = vec![person(pen, &account)];

    if account.able {
        about.push(pen.detailed(
            icons::LABEL,
            t("Name", "Имя"),
            &told(&account, About::Name, t("Enter saves it", "Enter, чтобы сохранить")),
            pen.input("settings name", &account.login, pen.beside(), |name| account::rename(&name)),
        ));
    }

    about.push(pen.fact(icons::TERMINAL, t("Login", "Логин"), &account.login));

    let usual = if Settings::read().config.polkit.fill {
        t("The entry in KeePassXC stays as it is", "Запись в KeePassXC сама не изменится")
    } else {
        ""
    };

    let change: Rectangle = if account.changing {
        ui::boxed(40.0, 40.0, Rectangle::new().width(24.0).height(24.0).child(ui::loader(24.0, pen.c.primary)))
    } else {
        ui::button(pen.c, "account password", None, t("Change", "Сменить"), Look::Filled, send_passwords)
    };

    let symbol = if account.told(About::Password).is_some_and(|told| told.wrong) { icons::ERROR } else { icons::LOCK };

    let password = vec![
        password_field(pen, 0, icons::LOCK, t("Current password", "Текущий пароль")),
        password_field(pen, 1, icons::KEY, t("New password", "Новый пароль")),
        password_field(pen, 2, icons::KEY, t("New password again", "Новый пароль ещё раз")),
        pen.detailed(symbol, t("Change the password", "Сменить пароль"), &told(&account, About::Password, usual), change),
    ];

    vec![section("", about), section(t("Password", "Пароль"), password), section(t("Fingerprint", "Отпечаток пальца"), fingers(pen))]
}

fn fingers(pen: Pen) -> Vec<Part> {
    let finger = Finger::read();
    let c = pen.c;

    if finger.state != finger::State::Ready {
        let detail = match finger.state {
            _ if !finger.told.is_empty() => finger.told.as_str(),
            finger::State::Missing => t("It takes a reader and the package fprintd", "Нужны считыватель и пакет fprintd"),
            _ => t("Plug one in, laptops often have it built in", "Подключите его, в ноутбуках он часто встроен"),
        };

        let look = ui::button(c, "finger look", None, t("Look again", "Искать снова"), Look::Tonal, finger::refresh);

        return vec![pen.detailed(icons::FINGERPRINT, t("No reader was found", "Считыватель не найден"), detail, look)];
    }

    let count = finger.fingers.len();

    let detail = match finger.adding {
        Some(Adding { done, of }) => {
            let ask = if finger.swipe { t("Swipe the finger", "Проведите пальцем") } else { t("Touch the reader", "Приложите палец") };
            let steps = if of > 0 { format!("{ask}, {} {} {of}", (done + 1).min(of), t("of", "из")) } else { String::from(ask) };

            if finger.told.is_empty() { steps } else { format!("{steps}. {}", finger.told) }
        }
        None if !finger.told.is_empty() => finger.told.clone(),
        None if count == 0 => String::from(t("No finger was added yet", "Пальцев пока нет")),
        None => format!("{}: {count}", t("Fingers", "Пальцев")),
    };

    let action = match finger.adding {
        Some(_) => ui::button(c, "finger stop", None, t("Cancel", "Отмена"), Look::Tonal, finger::stop),
        None if finger.busy => ui::boxed(40.0, 40.0, Rectangle::new().width(24.0).height(24.0).child(ui::loader(24.0, c.primary))),
        None => ui::button(c, "finger add", None, t("Add a finger", "Добавить палец"), Look::Filled, finger::add),
    };

    let name = if finger.reader.is_empty() { t("Reader", "Считыватель") } else { &finger.reader };
    let symbol = if finger.wrong { icons::ERROR } else { icons::FINGERPRINT };

    let mut parts = vec![pen.detailed(symbol, name, &detail, action)];

    if count > 0 {
        parts.push(pen.toggle("finger lock", icons::LOCK, t("Opens the lock screen", "Открывает экран блокировки"), Settings::read().config.lock.finger, |config, on| {
            config.lock.finger = on;
        }));
    }

    if finger.confirms || (count > 0 && finger::can_confirm()) {
        parts.push(pen.switched(
            "finger confirm",
            icons::KEY,
            t("Confirms instead of the root password", "Подтверждает вместо пароля администратора"),
            t("The password is asked after 10 seconds or three tries", "Пароль спросят через 10 секунд или после трёх попыток"),
            finger.confirms,
            finger::confirm,
        ));
    }

    if count > 0 && !finger.busy {
        parts.push(pen.button("finger forget", icons::DELETE, t("Remove all fingers", "Удалить все отпечатки"), t("Remove", "Удалить"), Look::Tonal, finger::forget));
    }

    parts
}

fn bitwarden_account(pen: Pen, vault: &Vault) -> Vec<Part> {
    let account = &vault.account;

    let mut parts = vec![
        pen.line(
            icons::PERSON,
            t("E-mail of the account", "Почта аккаунта"),
            pen.input(VAULT_EMAIL, "anna@example.org", pen.beside(), |email| vaults::act(move || bitwarden::set_email(&email))),
        ),
        pen.detailed(
            icons::PUBLIC,
            t("Server", "Сервер"),
            t("Empty for bitwarden.com", "Пусто для bitwarden.com"),
            pen.input(VAULT_SERVER, "https://vault.bitwarden.com", pen.beside(), |server| vaults::act(move || bitwarden::set_server(&server))),
        ),
    ];

    if account.email.is_empty() || vault.is_open() {
        return parts;
    }

    let button = |label, act: fn() -> Result<(), Trouble>| ui::button(pen.c, "vault open", None, label, Look::Filled, move || vaults::act(act));

    parts.push(if vault.is_known || !account.needs_a_key() {
        let label = if vault.is_known { t("Unlock", "Открыть") } else { t("Sign in", "Войти") };

        pen.detailed(icons::KEY, t("Master password", "Мастер-пароль"), t("rbw asks for it in a window of its own", "Его спросит rbw в своём окне"), button(label, bitwarden::unlock))
    } else {
        let place = t("On the site: Settings, Security, Keys, API key", "На сайте: Настройки, Безопасность, Ключи, Ключ API");

        pen.detailed(icons::KEY, t("The first login takes an API key", "Для первого входа нужен ключ API"), place, button(t("Enter", "Ввести"), bitwarden::register))
    });

    parts
}

fn passwords(pen: Pen, polkit: &Polkit) -> Vec<Part> {
    let about = if polkit.keepass {
        t("Programs start it when they look for a saved login", "Программы запускают его, когда ищут сохранённый вход")
    } else {
        t("Nobody starts it but you", "Никто, кроме вас, его не запускает")
    };

    let mut parts = vec![
        pen.switched("keepass", icons::KEY, "KeePassXC", about, polkit.keepass, keyring::use_keepass),
        pen.switched(
            "polkit agent",
            icons::LOCK,
            t("Ask for the root password", "Спрашивать пароль администратора"),
            Asking::read().trouble,
            polkit.agent,
            |on| Settings::change(|config| config.polkit.agent = on),
        ),
    ];

    let keyring = Keyring::read();

    if polkit.agent {
        parts.push(pen.switched("polkit fill", icons::KEY, t("Fill it in from the password manager", "Подставлять его из менеджера паролей"), "", polkit.fill, |on| {
            Settings::change(|config| config.polkit.fill = on);
        }));

        parts.push(pen.detailed(
            icons::LABEL,
            t("Title of the entry", "Название записи"),
            &polkit.entry,
            pen.input("settings polkit entry", "amend4", pen.beside(), |entry| {
                if !entry.trim().is_empty() {
                    Settings::change(|config| config.polkit.entry = String::from(entry.trim()));
                }
            }),
        ));
    }

    let vault = Vault::read();

    let about = match polkit.source {
        Source::Keepass if !polkit.keepass => String::from(t("Not chosen", "Не выбран")),
        Source::Keepass if keyring.keeper == Keeper::Login => String::from(t("Does not work together with gnome-keyring", "Не работает вместе с gnome-keyring")),
        Source::Keepass if keyring.keeper == Keeper::Keepass && vault.shows_nothing() => {
            String::from(t("Choose a group in your database of KeePassXC first", "Сначала выберите группу в своей базе KeePassXC"))
        }
        source => vault.about(source),
    };

    let mut sources = [Source::Keepass, Source::Bitwarden, Source::Pass].map(|source| (source, String::from(source.name()))).to_vec();

    if !polkit.keepass {
        sources.retain(|(source, _)| *source != Source::Keepass);
    }

    parts.push(pen.detailed(
        icons::PASSWORD,
        t("Password manager", "Менеджер паролей"),
        &about,
        segmented(pen.c, "passwords source", &sources, polkit.source, vaults::choose_source),
    ));

    if polkit.source == Source::Bitwarden && !vault.is_absent() {
        parts.extend(bitwarden_account(pen, &vault));
    }

    let mut keepers = vec![
        (Keeper::Login, String::from("gnome-keyring")),
        (Keeper::Keepass, String::from("KeePassXC")),
        (Keeper::Nobody, String::from(t("Nowhere", "Нигде"))),
    ];

    if !polkit.keepass {
        keepers.retain(|(keeper, _)| *keeper != Keeper::Keepass);
    }

    parts.push(pen.detailed(
        icons::VPN_KEY,
        t("Where programs keep the login", "Где программы хранят вход"),
        keyring.about(),
        segmented(pen.c, "keyring", &keepers, keyring.keeper, keyring::set),
    ));

    if keyring.keeper == Keeper::Keepass {
        let about = match &keyring.base {
            Some(base) if base.is_file() => base.to_string_lossy().into_owned(),
            Some(base) => format!("{}: {}", t("Not there, is the disk connected?", "Не найдена, подключён ли диск?"), base.display()),
            None => String::from(t("Not chosen", "Не выбрана")),
        };

        parts.push(pen.detailed(
            icons::FOLDER_OPEN,
            t("Database of KeePassXC", "База KeePassXC"),
            &about,
            ui::button(pen.c, "keyring base", None, t("Choose", "Выбрать"), Look::Tonal, keyring::choose_base),
        ));

        let latch = keyring.latch;

        if keyring.base.is_some() {
            let name = t("Open it without the master password", "Открывать без мастер-пароля");

            parts.push(pen.switched("keyring latch", icons::LOCK_OPEN_RIGHT, name, latch.about(), latch.is_on(), |on| {
                forget_master();
                latch::set(on);
            }));
        }

        if latch.asks() {
            let input = TextInput::new(MASTER).password().on_change(|text| MASTERED.set(text)).on_submit(|_| {
                let password = MASTERED.take();

                forget_master();
                latch::keep(password);
            });

            parts.push(pen.line(icons::KEY, t("Master password", "Мастер-пароль"), ui::field(pen.c, None, pen.beside(), 40.0, input)));
        }
    }

    if keyring.keeper == Keeper::Keepass && matches!(keyring.state, State::Open | State::Locked) {
        let about = if keyring.is_open_to_all {
            t("KeePassXC gives any program of yours the logins of others too", "KeePassXC отдаст любой вашей программе и входы других")
        } else {
            t("KeePassXC asks once after every start of a program", "KeePassXC спросит один раз после каждого запуска программы")
        };

        parts.push(pen.switched("keyring asks", icons::SHIELD, t("Ask before a program reads a login", "Спрашивать, когда программа читает вход"), about, !keyring.is_open_to_all, keyring::ask_first));
    }

    if keyring.state == State::Hidden {
        let steps = if keyring.latch.is_on() {
            t(
                "Database, Database settings, Secret Service Integration, choose a group there",
                "База данных, Параметры базы данных, Интеграция Secret Service, там выбрать группу",
            )
        } else {
            t(
                "Turn on the opening without the master password, then the shell makes a database for programs. Or choose a group in KeePassXC",
                "Включите открытие без мастер-пароля, тогда shell сам заведёт базу для программ. Или выберите группу в KeePassXC",
            )
        };

        parts.push(pen.detailed(icons::KEY, t("One step is left", "Остался один шаг"), steps, ui::button(pen.c, "keyring show", None, t("Open", "Открыть"), Look::Tonal, keyring::show)));
    }

    parts
}

fn general(pen: Pen) -> Vec<Section> {
    use crate::services::weather::{State, Weather};

    let settings = Settings::read();
    let config = &settings.config;

    let detail = match Weather::read().state {
        State::NotFound => t("Not found", "Не найден"),
        State::Offline => t("No connection", "Нет связи"),
        _ => "",
    };

    // which one it came to
    let here = match (&Weather::read().forecast, detail) {
        (Some(forecast), "") if config.weather.by_address => forecast.place.clone(),
        _ if config.weather.by_address => String::from(detail),
        _ => String::new(),
    };

    let mut weather = vec![pen.switched("city here", icons::MY_LOCATION, t("City by IP address", "Город по IP"), &here, config.weather.by_address, |on| {
        Settings::change(|config| config.weather.by_address = on);
    })];

    if !config.weather.by_address {
        weather.push(pen.detailed(
            icons::LOCATION_ON,
            t("City", "Город"),
            detail,
            pen.input("settings city", t("Berlin", "Москва"), pen.beside(), |city| {
                Settings::change(|config| config.weather.city = String::from(city.trim()));
            }),
        ));
    }

    weather.extend([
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
    ]);

    vec![
        section(t("Updates", "Обновления"), updating(pen, &config.updates)),
        section(t("Statistics", "Статистика"), counted(pen)),
        section(t("Memory", "Память"), filling(pen, &config.memory)),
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
        section(t("Weather", "Погода"), weather),
        section(t("Passwords", "Пароли"), passwords(pen, &config.polkit)),
        section("", vec![
            pen.fact(icons::INFO, "amend4", &updates::version()),
        ]),
    ]
}
