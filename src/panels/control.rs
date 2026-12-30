//! The control center: switches and sliders, with pages for Wi-Fi, Bluetooth and sound.

use amane::{
    Audio, Battery, Bluetooth, Brightness, Center, Column, Parent, Rectangle, Row,
    Service, Start, TextInput, Widget, children,
};

use crate::config::{Mode, Settings};
use crate::i18n::t;
use crate::services::devices::{self, Devices};
use crate::services::held::{held, shared};
use crate::services::network::{Link, Network};
use crate::services::toggles::{self, Toggles};
use crate::services::{brightness, password};
use crate::state::{Panel, Panels, focused_output};
use crate::theme::{Scheme, mix};
use crate::ui::motion::{QUICK, glide, spring};
use crate::ui::{
    self, APART, BODY, Ends, INNER, Items, Look, ROW_GAP, SMALL, TITLE, corner, icon, icons, line_icon, lit, squeezed, strong, text,
};
use crate::windows;

const INSIDE: f32 = 388.0;

const PASSWORD: &str = "wifi password";

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Page {
    #[default]
    Main,
    Wifi,
    Bluetooth,
    Sound,
}

#[derive(Default)]
pub struct Control {
    page: Page,
    /// The network a password is being typed for.
    joining: String,
}

shared!(Control);

impl Service for Control {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub fn reset() {
    go(Page::Main);
}

pub fn go(page: Page) {
    match page {
        Page::Wifi => Network::scan(),
        Page::Bluetooth if held::<Bluetooth>().powered() => Bluetooth::start_scan(),
        _ => {}
    }

    if page != Page::Bluetooth && Control::read().page == Page::Bluetooth {
        Bluetooth::stop_scan();
    }

    let mut control = Control::write();

    control.page = page;
    control.joining.clear();
}

/// Whether somebody looks at a page right now.
pub fn shows(page: Page) -> bool {
    Panels::read().is_open(Panel::Control) && Control::read().page == page
}

/// Leaves a page for the main one. False when it was open already.
pub fn back() -> bool {
    if Control::read().page == Page::Main {
        return false;
    }

    go(Page::Main);

    true
}

pub fn view(c: &Scheme, room: f32) -> Rectangle {
    let page = Control::read().page;

    let (body, height): (Column, f32) = match page {
        Page::Main => main_page(c),
        Page::Wifi => wifi_page(c, room),
        Page::Bluetooth => bluetooth_page(c, room),
        Page::Sound => sound_page(c, room),
    };

    let height = height.min(room);

    ui::sheet(c, INSIDE + super::inset() * 2.0, height, super::inset()).clip().child(body)
}

struct Tile {
    id: &'static str,
    symbol: &'static str,
    title: &'static str,
    detail: String,
    on: bool,
    /// Has a page behind it, opened with the arrow or a right click.
    page: Option<Page>,
}

const TILE: f32 = 68.0;

/// A switch in the form of a card, one piece of a block. The shape around the icon turns it on and off;
/// the rest does the same, or opens the page behind it when there is one.
fn tile(c: &Scheme, ends: Ends, tile: Tile, act: fn()) -> Rectangle {
    const MARK: f32 = 44.0;

    let width = if ends.left && ends.right { INSIDE } else { (INSIDE - ROW_GAP) / 2.0 };

    let id = format!("tile {}", tile.id);

    let amount = glide(id.as_str(), if tile.on { 1.0 } else { 0.0 }, QUICK);
    let round = spring(format!("{id} shape"), if tile.on { 1.0 } else { 0.0 });

    let fill = mix(ui::surface::inner(c.surface_container_high), c.secondary_container, amount);
    let ink = mix(c.on_surface, c.on_secondary_container, amount);
    let muted = mix(c.on_surface_variant, c.on_secondary_container, amount);

    let words = Column::new(children![
        strong(tile.title, BODY, ink).elide(),
        text(tile.detail.as_str(), SMALL, muted).elide(),
    ])
    .gap(1.0)
    .width(Parent);

    let mark_ink = mix(c.on_surface_variant, c.on_primary, amount);

    let symbol = if tile.on { icon(tile.symbol, 24.0, mark_ink) } else { line_icon(tile.symbol, 24.0, mark_ink) };

    let mark_id = format!("{id} mark");

    let mark = Rectangle::new()
        .width(MARK)
        .height(MARK)
        // round is on, so the state does not hang on colour alone
        .radius(squeezed(&mark_id, ui::tile_corner(MARK) + (MARK / 2.0 - ui::tile_corner(MARK)) * round, 9.0))
        .fill(lit(&mark_id, mix(c.surface_container_highest, c.primary, amount), mark_ink))
        .align_child(Center, Center)
        .child(symbol);

    let mut row: Items = vec![Box::new(ui::tap(mark, &mark_id, act)), Box::new(words)];

    if tile.page.is_some() {
        row.push(Box::new(icon(icons::CHEVRON_RIGHT, 20.0, muted)));
    }

    let page = tile.page;

    // one that is on rounds up, and stands out of the block
    let inner = squeezed(&id, INNER + (corner() - INNER) * round, 4.0);

    let body = ends
        .corners(squeezed(&id, corner(), 10.0), inner)
        .on(Rectangle::new().width(width).height(TILE))
        .fill(lit(&id, fill, ink))
        .padding(amane::Padding { top: 0.0, right: 12.0, bottom: 0.0, left: 12.0 })
        .align_child(Start, Center)
        .child(Row::new(row).gap(12.0).align(Center).width(Parent));

    ui::tap(body, &id, move || match page {
        Some(page) => go(page),
        None => act(),
    })
}

/// What a tile without anything better to say tells about itself.
fn on_off(on: bool) -> String {
    String::from(if on { t("On", "Включено") } else { t("Off", "Выключено") })
}

fn main_page(c: &Scheme) -> (Column, f32) {
    let settings = Settings::read();
    let toggles = Toggles::read();
    let audio = held::<Audio>();
    let light = held::<Brightness>();

    let mut tiles: Vec<(Tile, fn())> = vec![network_tile(), bluetooth_tile()];

    tiles.push((
        Tile {
            id: "quiet",
            symbol: icons::DO_NOT_DISTURB_ON,
            title: t("Do not disturb", "Не беспокоить"),
            detail: on_off(settings.config.notifications.quiet),
            on: settings.config.notifications.quiet,
            page: None,
        },
        || Settings::change(|config| config.notifications.quiet = !config.notifications.quiet),
    ));

    tiles.push((
        Tile {
            id: "dark",
            symbol: icons::DARK_MODE,
            title: t("Dark theme", "Тёмная тема"),
            detail: on_off(settings.config.theme.mode == Mode::Dark),
            on: settings.config.theme.mode == Mode::Dark,
            page: None,
        },
        crate::commands::toggle_mode,
    ));

    tiles.push((
        Tile {
            id: "awake",
            symbol: icons::COFFEE,
            title: t("Keep awake", "Не засыпать"),
            detail: on_off(toggles.awake()),
            on: toggles.awake(),
            page: None,
        },
        toggles::toggle_awake,
    ));

    if !toggles.profile.is_empty() {
        let (symbol, detail) = match toggles.profile.as_str() {
            "performance" => (icons::SPEED, t("Performance", "Производительность")),
            "power-saver" => (icons::ECO, t("Power saver", "Экономия")),
            _ => (icons::BALANCE, t("Balanced", "Баланс")),
        };

        tiles.push((
            Tile {
                id: "profile",
                symbol,
                title: t("Power mode", "Режим питания"),
                detail: String::from(detail),
                on: toggles.profile != "balanced",
                page: None,
            },
            toggles::next_profile,
        ));
    }

    tiles.push((
        Tile {
            id: "microphone",
            symbol: if audio.microphone_muted() { icons::MIC_OFF } else { icons::MIC },
            title: t("Microphone", "Микрофон"),
            detail: on_off(!audio.microphone_muted()),
            on: !audio.microphone_muted(),
            page: None,
        },
        Audio::toggle_microphone_mute,
    ));

    let rows = tiles.len().div_ceil(2);

    let mut grid: Items = Vec::new();
    let mut tiles = tiles.into_iter();

    // the last one takes the whole line when there is nothing beside it
    for index in 0..rows {
        let pair: Vec<_> = tiles.by_ref().take(2).collect();

        let ends = Ends::ALL.below(index, rows);
        let count = pair.len();

        let row = pair.into_iter().enumerate().map(|(side, (what, act))| Box::new(tile(c, ends.beside(side, count), what, act)) as Box<dyn Widget>);

        grid.push(Box::new(Row::new(row.collect()).gap(ROW_GAP)));
    }

    let mut sliders: Items = vec![Box::new(level(
        c,
        "volume",
        ui::volume_icon(audio.volume(), audio.muted()),
        f32::from(audio.volume()) / 100.0,
        Some(Page::Sound),
        |value| Audio::set_volume((value * 100.0).round() as u8),
    ))];

    sliders.push(Box::new(microphone(c, Some(Page::Sound))));

    if light.present() {
        sliders.push(Box::new(level(
            c,
            "brightness",
            icons::BRIGHTNESS_6,
            f32::from(light.percent()) / 100.0,
            None,
            |value| brightness::set((value * 100.0).round() as u8),
        )));
    }

    let count = sliders.len() as f32;

    let levels = count * LEVEL + (count - 1.0) * 8.0;

    let height = super::inset() * 2.0 + HEADER + rows as f32 * (TILE + ROW_GAP) - ROW_GAP + levels + APART * 2.0;

    let body = Column::new(children![
        header(c),
        Column::new(grid).gap(ROW_GAP),
        Column::new(sliders).gap(8.0).width(Parent),
    ])
    .gap(APART)
    .width(Parent);

    (body, height)
}

fn header(c: &Scheme) -> Row {
    let battery = held::<Battery>();

    let actions: [(&str, &str, fn()); 3] = [
        ("control lock", icons::LOCK, || {
            Panels::close();
            password::lock();
        }),
        ("control settings", icons::SETTINGS, || {
            Panels::close();
            windows::settings::open();
        }),
        ("control power", icons::POWER_SETTINGS_NEW, || Panels::show(Panel::Power, &focused_output())),
    ];

    let paper = ui::surface::inner(c.surface_container_high);

    let mut row: Items = Vec::new();

    // without a battery to tell about, the buttons have the whole line
    let (count, width) = if battery.present() { (4, 72.0) } else { (3, (INSIDE - ROW_GAP * 2.0) / 3.0) };

    if battery.present() {
        let charge = Row::new(children![
            icon(ui::battery_icon(battery.percent(), battery.charging()), 22.0, c.on_surface),
            strong(format!("{}%", battery.percent()), BODY, c.on_surface),
        ])
        .gap(8.0)
        .align(Center);

        let plate = Rectangle::new().width(INSIDE - (width + ROW_GAP) * 3.0).height(HEADER).fill(paper);

        row.push(Box::new(Ends::ALL.beside(0, count).on(plate).align_child(Center, Center).child(charge)));
    }

    for (id, symbol, action) in actions {
        let ends = Ends::ALL.beside(row.len(), count);

        row.push(Box::new(ui::piece(id, (width, HEADER), ends, (paper, c.on_surface), icon(symbol, 22.0, c.on_surface), action)));
    }

    Row::new(row).gap(ROW_GAP)
}

const HEADER: f32 = 44.0;

const LEVEL: f32 = 52.0;

fn microphone(c: &Scheme, page: Option<Page>) -> Rectangle {
    let audio = held::<Audio>();

    let volume = f32::from(audio.microphone_volume()) / 100.0;

    level(c, "microphone", ui::microphone_icon(audio.microphone_muted()), volume, page, |value| {
        Audio::set_microphone_volume((value * 100.0).round() as u8);
    })
}

/// A thick slider that carries its own icon, with what else there is to it on the right.
fn level(
    c: &Scheme,
    id: &'static str,
    symbol: &str,
    value: f32,
    page: Option<Page>,
    change: fn(f32),
) -> Rectangle {
    let shown = ui::motion::dragged(id).unwrap_or(value);

    let track = ui::Track {
        height: LEVEL - 12.0,
        front: c.primary,
        back: c.surface_container_highest,
        symbol: Some((symbol, c.on_primary, c.on_surface_variant)),
        wave: None,
        wheel: true,
    };

    let tail = if page.is_some() { 40.0 + 8.0 } else { 0.0 };

    let number = Rectangle::new()
        .width(48.0)
        .height(LEVEL)
        .align_child(amane::End, Center)
        .child(strong(format!("{:.0}%", shown * 100.0), BODY, c.on_surface));

    let mut row: Items =
        vec![Box::new(ui::slider_with(id, value, INSIDE - 48.0 - 8.0 - tail, track, change)), Box::new(number)];

    if let Some(page) = page {
        row.push(Box::new(ui::icon_button(c, &format!("{id} page"), icons::TUNE, 40.0, Look::Tonal, move || go(page))));
    }

    ui::fill_width(LEVEL).align_child(Start, Center).child(Row::new(row).gap(8.0).align(Center))
}

fn network_tile() -> (Tile, fn()) {
    let network = Network::now();

    let (symbol, detail) = match network.link {
        Link::Offline if network.connecting => (icons::WIFI, t("Connecting", "Подключаюсь")),
        _ => network.looks(),
    };

    let title = if network.link == Link::Wifi || network.managed && !network.connected() { "Wi-Fi" } else { t("Network", "Сеть") };

    let tile = Tile {
        id: "network",
        symbol,
        title,
        detail: String::from(detail),
        on: network.connected(),
        page: network.managed.then_some(Page::Wifi),
    };

    (tile, || Network::set_wifi(!Network::now().wifi_enabled))
}

fn bluetooth_tile() -> (Tile, fn()) {
    let bluetooth = held::<Bluetooth>();

    let connected = bluetooth.devices().iter().find(|device| device.connected());

    let detail = match connected {
        Some(device) => device.name(),
        None if !bluetooth.available() => t("No adapter", "Нет адаптера"),
        None if bluetooth.powered() => t("On", "Включён"),
        None => t("Off", "Выключен"),
    };

    let symbol = if connected.is_some() { icons::BLUETOOTH_CONNECTED } else { icons::BLUETOOTH };

    let tile = Tile {
        id: "bluetooth",
        symbol,
        title: "Bluetooth",
        detail: String::from(detail),
        on: bluetooth.powered(),
        page: bluetooth.available().then_some(Page::Bluetooth),
    };

    (tile, || {
        let powered = held::<Bluetooth>().powered();

        Bluetooth::set_powered(!powered);
    })
}

fn page_header(c: &Scheme, title: &str, control: Option<Rectangle>) -> Row {
    let mut row: Items = vec![
        Box::new(ui::icon_button(c, "control back", icons::ARROW_BACK, 40.0, Look::Plain, || {
            back();
        })),
        Box::new(ui::fill_width(40.0).align_child(Start, Center).child(strong(title, TITLE, c.on_surface))),
    ];

    row.extend(control.map(|control| Box::new(control) as Box<dyn Widget>));

    Row::new(row).gap(6.0).align(Center).width(Parent)
}

/// What a page has above what is on it, and around that.
fn around() -> f32 {
    super::inset() * 2.0 + 40.0 + 12.0
}

/// A page as tall as its list. When the screen has less room than that, it scrolls.
fn listed(c: &Scheme, title: &str, control: Rectangle, id: &'static str, list: Column, room: f32) -> (Column, f32) {
    let height = ui::height_of(&list);

    page(c, title, Some(control), ui::scroll::rounded(c, id, (INSIDE, height.min(room - around())), corner(), 0.0, list), height)
}

fn page(c: &Scheme, title: &str, control: Option<Rectangle>, body: impl Widget + 'static, height: f32) -> (Column, f32) {
    let column = Column::new(children![
        page_header(c, title, control),
        Rectangle::new().width(Parent).height(Parent).child(body),
    ])
    .gap(12.0)
    .width(Parent)
    .height(Parent);

    (column, around() + height)
}

/// The height of a page that only has a mark and a line of text on it.
const NOTE: f32 = 148.0;

fn wifi_page(c: &Scheme, room: f32) -> (Column, f32) {
    let network = Network::now();
    let joining = Control::read().joining.clone();

    if !network.managed {
        let title = t("NetworkManager or iwd has to run for this", "Для этого должен работать NetworkManager или iwd");

        return page(c, "Wi-Fi", None, ui::empty(c, icons::WIFI_OFF, title, ""), NOTE);
    }

    let switch = ui::switch(c, "wifi", network.wifi_enabled, Network::set_wifi);

    if !network.wifi_enabled {
        return page(c, "Wi-Fi", Some(switch), ui::empty(c, icons::WIFI_OFF, t("Wi-Fi is off", "Wi-Fi выключен"), ""), NOTE);
    }

    if network.points.is_empty() {
        return page(c, "Wi-Fi", Some(switch), ui::waiting(c, t("Looking for networks", "Ищу сети")), NOTE);
    }

    let mut rows: Vec<Rectangle> = Vec::new();

    for point in network.points {
        let ssid = point.ssid;

        let detail = match () {
            () if point.active => t("Connected", "Подключено"),
            () if point.saved => t("Saved", "Сохранена"),
            () if !point.secured => t("Open", "Открытая"),
            () => "",
        };

        let mut row: Items = vec![
            Box::new(icon(ui::wifi_icon(point.strength), 22.0, if point.active { c.primary } else { c.on_surface_variant })),
            Box::new(ui::two_lines(c, &ssid, detail)),
        ];

        if point.secured {
            row.push(Box::new(icon(icons::LOCK, 18.0, c.on_surface_variant)));
        }

        let (active, ready, name) = (point.active, point.saved || !point.secured, ssid.clone());

        rows.push(ui::card_row(
            c,
            &format!("wifi {ssid}"),
            false,
            60.0,
            Row::new(row).gap(12.0).align(Center).width(Parent),
            move |_| {
                if active {
                    Network::disconnect();
                } else if ready {
                    Network::connect(&name, None);
                } else {
                    TextInput::set_text(PASSWORD, "");

                    Control::write().joining.clone_from(&name);
                }
            },
        ));

        if joining == ssid {
            rows.push(
                ui::fill_width(64.0).fill(ui::surface::inner(c.surface_container_high)).padding(10.0).child(ui::field(
                    c,
                    Some(icons::KEY),
                    Parent,
                    44.0,
                    super::typed_into(TextInput::new(PASSWORD))
                        .placeholder(t("Password", "Пароль"))
                        .password()
                        .on_submit(move |password| {
                            Network::connect(&ssid, Some(password.as_str()));

                            TextInput::set_text(PASSWORD, "");

                            Control::write().joining.clear();
                        }),
                )),
            );
        }
    }

    listed(c, "Wi-Fi", switch, "wifi list", ui::rows(rows), room)
}

fn bluetooth_page(c: &Scheme, room: f32) -> (Column, f32) {
    let bluetooth = held::<Bluetooth>();

    let switch = ui::switch(c, "bluetooth", bluetooth.powered(), |on| {
        Bluetooth::set_powered(on);

        if on {
            Bluetooth::start_scan();
        }
    });

    if !bluetooth.powered() {
        let title = t("Bluetooth is off", "Bluetooth выключен");

        return page(c, "Bluetooth", Some(switch), ui::empty(c, icons::BLUETOOTH_DISABLED, title, ""), NOTE);
    }

    if bluetooth.devices().is_empty() {
        let title = t("Looking for devices", "Ищу устройства");

        return page(c, "Bluetooth", Some(switch), ui::waiting(c, title), NOTE);
    }

    let mut rows: Vec<Rectangle> = Vec::new();

    for device in bluetooth.devices() {
        let detail = match (device.connected(), device.battery()) {
            (true, Some(percent)) => format!("{}, {percent}%", t("Connected", "Подключено")),
            (true, None) => String::from(t("Connected", "Подключено")),
            _ if device.paired() => String::from(t("Paired", "Сопряжено")),
            _ => String::new(),
        };

        let symbol = match device.icon() {
            name if name.contains("head") => icons::HEADPHONES,
            name if name.contains("audio") => icons::SPEAKER,
            name if name.contains("keyboard") => icons::KEYBOARD,
            name if name.contains("mouse") => icons::MOUSE,
            name if name.contains("phone") => icons::SMARTPHONE,
            _ => icons::BLUETOOTH,
        };

        let mut row: Items = vec![
            Box::new(icon(symbol, 22.0, if device.connected() { c.primary } else { c.on_surface_variant })),
            Box::new(ui::two_lines(c, device.name(), &detail)),
        ];

        let path = String::from(device.path());

        if device.paired() {
            let path = path.clone();

            row.push(Box::new(ui::icon_button(c, &format!("forget {path}"), icons::DELETE, 34.0, Look::Plain, move || {
                Bluetooth::forget(&path);
            })));
        }

        let (connected, paired) = (device.connected(), device.paired());

        rows.push(ui::card_row(
            c,
            &format!("device {path}"),
            false,
            60.0,
            Row::new(row).gap(12.0).align(Center).width(Parent),
            move |_| match (connected, paired) {
                (true, _) => Bluetooth::disconnect(&path),
                (false, true) => Bluetooth::connect(&path),
                (false, false) => Bluetooth::pair(&path),
            },
        ));
    }

    listed(c, "Bluetooth", switch, "bluetooth list", ui::rows(rows), room)
}

/// The slider of each program needs a name that lives as long as the shell.
const STREAMS: [&str; 8] =
    ["stream 0", "stream 1", "stream 2", "stream 3", "stream 4", "stream 5", "stream 6", "stream 7"];

fn sound_page(c: &Scheme, room: f32) -> (Column, f32) {
    let devices = Devices::read();

    let audio = held::<Audio>();

    let volume = level(
        c,
        "volume",
        ui::volume_icon(audio.volume(), audio.muted()),
        f32::from(audio.volume()) / 100.0,
        None,
        |value| Audio::set_volume((value * 100.0).round() as u8),
    );

    let muted = audio.muted();

    drop(audio);

    let mut blocks: Items = Vec::new();

    let heading = |label: &str| {
        ui::fill_width(28.0)
            .padding(amane::Padding { left: 6.0, ..Default::default() })
            .align_child(Start, Center)
            .child(strong(label, SMALL, c.on_surface_variant))
    };

    let groups: [(&str, &Vec<devices::Device>, fn(&str), bool); 2] = [
        (t("Output", "Вывод"), &devices.outputs, devices::use_output, false),
        (t("Input", "Ввод"), &devices.inputs, devices::use_input, true),
    ];

    for (label, list, choose, inputs) in groups {
        if list.is_empty() {
            continue;
        }

        let mut rows: Vec<Rectangle> = Vec::new();

        for device in list {
            let symbol = if device.current { icons::CHECK_CIRCLE } else { icons::RADIO_BUTTON_UNCHECKED };

            let row = Row::new(children![
                if device.current { icon(symbol, 22.0, c.primary) } else { line_icon(symbol, 22.0, c.outline) },
                strong(device.label.as_str(), BODY, c.on_surface).elide(),
            ])
            .gap(12.0)
            .align(Center)
            .width(Parent);

            let name = device.name.clone();

            rows.push(ui::card_row(c, &format!("sound {name}"), device.current, 52.0, row, move |_| choose(&name)));
        }

        let mut block: Items = vec![Box::new(heading(label)), Box::new(ui::rows(rows))];

        if inputs {
            block.insert(1, Box::new(microphone(c, None)));
        }

        blocks.push(Box::new(Column::new(block).gap(4.0).width(Parent)));
    }

    let mut rows: Vec<Rectangle> = Vec::new();

    for (stream, id) in devices.streams.iter().zip(STREAMS) {
        let index = stream.id;

        rows.push(
            ui::fill_width(56.0).fill(ui::surface::inner(c.surface_container_high)).align_child(Center, Center).child(
                Row::new(children![
                    Rectangle::new()
                        .width(140.0)
                        .height(24.0)
                        .align_child(Start, Center)
                        .child(text(stream.label.as_str(), BODY, c.on_surface).elide()),
                    ui::slider(c, id, stream.volume, INSIDE - 140.0 - 12.0 - 32.0, 16.0, move |value| {
                        devices::set_stream(index, value);
                    }),
                ])
                .gap(12.0)
                .align(Center),
            ),
        );
    }

    if !rows.is_empty() {
        let label = heading(t("Apps", "Программы"));

        blocks.push(Box::new(Column::new(children![label, ui::rows(rows)]).gap(4.0).width(Parent)));
    }

    let mute = ui::icon_toggle(c, "sound mute", icons::VOLUME_OFF, 40.0, muted, Audio::toggle_mute);

    if !blocks.is_empty() {
        blocks.insert(0, Box::new(volume));
    }

    if blocks.is_empty() {
        return page(c, t("Sound", "Звук"), None, ui::empty(c, icons::SPEAKER, t("No sound devices", "Нет звуковых устройств"), ""), NOTE);
    }

    listed(c, t("Sound", "Звук"), mute, "sound list", Column::new(blocks).gap(8.0).width(Parent), room)
}
