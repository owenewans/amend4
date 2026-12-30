//! Timers, a stopwatch, the to-do list, a unit converter and QR codes.

use std::time::Duration;

use amane::{
    Canvas, Center, Color, Column, Key, Padding, Parent, Path, Rectangle, Row, Service, Shape, Stack, Start,
    TextInput, Weight, Widget, Window, children, close_window, open_window, shapes, window_size,
};

use crate::i18n::t;
use crate::panels::todo;
use crate::services::windows;
use crate::services::calc::{Kind, UNITS, convert, evaluate, shown_number};
use crate::services::clipboard::Clips;
use crate::services::held::shared;
use crate::services::timers::{Timer, Timers, length_text, parse};
use crate::services::track::time_text;
use crate::theme::{Scheme, Theme, mix};
use crate::ui::motion::{self, QUICK, glide, spring};
use crate::ui::shapes::{Form, Wave, shape, wavy_ring};
use crate::ui::{self, BODY, Ends, Items, SMALL, icon, icons, line_icon, strong, surface, text};

const NAME: &str = "tools";

/// Every page is made for this size, and a window of one size floats on the compositors that tile.
const SIZE: (f32, f32) = (662.0, 366.0);

/// The width of the column with the pages.
const RAIL: f32 = 92.0;

/// The space around the page, and between the things on it.
const EDGE: f32 = 12.0;
const GAP: f32 = ui::APART;
const INSET: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
    Timers,
    Watch,
    Todo,
    Units,
    Code,
}

pub struct Tools {
    page: Page,
    kind: Kind,
    from: usize,
    amount: String,
    code: String,
    wrong_time: bool,
}

shared!(Tools);

impl Service for Tools {
    fn new() -> Self {
        Self {
            page: Page::Timers,
            kind: Kind::Length,
            from: 3,
            amount: String::from("1"),
            code: String::new(),
            wrong_time: false,
        }
    }

    fn listen() {}
}

pub fn open() {
    if windows::raise(NAME, "amend4-tools") {
        return;
    }

    TextInput::set_text("units amount", &Tools::read().amount);

    open_window(NAME, view);
}

pub fn open_at(page: Page) {
    Tools::write().page = page;

    crate::state::Panels::close();

    open();
}

pub fn view() -> Window {
    let c = Theme::colors();
    let page = Tools::read().page;

    let (width, height) = match window_size() {
        (width, height) if width > 1.0 => (width, height),
        _ => SIZE,
    };

    let sheet = (width - RAIL - EDGE, height - EDGE * 2.0);

    // on a very wide window the page stays readable
    let size = ((sheet.0 - INSET * 2.0).min(760.0), sheet.1 - INSET * 2.0);

    let body = match page {
        Page::Timers => timers(&c, size),
        Page::Watch => watch(&c, size),
        Page::Todo => Rectangle::new().width(size.0).height(size.1).child(todo::card(&c, "tools", size)),
        Page::Units => units(&c, size),
        Page::Code => code(&c, size),
    };

    let new = motion::fresh("tools page", &format!("{page:?}"));

    let body = Rectangle::new().width(size.0).height(size.1).opacity(new).translate(0.0, (1.0 - new) * 16.0).child(Row::new(children![body]));

    let sheet = Rectangle::new()
        .width(sheet.0)
        .height(sheet.1)
        .radius(ui::SHEET)
        .fill(c.surface_container)
        .padding(INSET)
        .align_child(Center, Start)
        .child(body);

    Window::new()
        .title(t("Tools", "Инструменты"))
        .size(SIZE.0, SIZE.1)
        .resizable(false)
        .on_key(|key| {
            if key == Key::Escape && !todo::back() {
                close_window(NAME);
            }
        })
        .child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(c.surface)
                .padding(Padding { top: EDGE, right: EDGE, bottom: EDGE, left: 0.0 })
                .child(Row::new(children![rail(&c, page, height - EDGE * 2.0), sheet])),
        )
}

/// The pages, as icons with their names under them.
fn rail(c: &Scheme, page: Page, height: f32) -> Rectangle {
    const WIDE: f32 = 60.0;
    const TALL: f32 = 34.0;

    let pages = [
        (Page::Timers, icons::HOURGLASS_EMPTY, t("Timers", "Таймеры")),
        (Page::Watch, icons::TIMER, t("Stopwatch", "Секундомер")),
        (Page::Todo, icons::CHECKLIST, t("To-do", "Дела")),
        (Page::Units, icons::STRAIGHTEN, t("Units", "Единицы")),
        (Page::Code, icons::QR_CODE, t("QR code", "QR-код")),
    ];

    let items = pages.into_iter().map(|(at, symbol, name)| {
        let id = format!("tools {at:?}");

        let on = at == page;

        let part = spring(format!("{id} on"), if on { 1.0 } else { 0.0 });
        let light = glide(format!("{id} light"), if on { 1.0 } else { 0.0 }, QUICK);

        let ink = mix(c.on_surface_variant, c.on_secondary_container, light);

        // the pill grows out of the icon
        let pill = Rectangle::new()
            .width((WIDE - 20.0) + 20.0 * part)
            .height(TALL)
            .radius(ui::squeezed(&id, TALL / 2.0, 11.0))
            .fill(ui::lit(&id, crate::theme::alpha(c.secondary_container, light), c.on_surface))
            .align_child(Center, Center)
            .child(icon(symbol, 22.0, ink));

        let label = strong(name, SMALL, if on { c.on_surface } else { c.on_surface_variant });

        let item = Rectangle::new().width(RAIL).height(TALL + 26.0).align_child(Center, Center).child(
            Column::new(children![ui::boxed(WIDE, TALL, pill), label]).gap(3.0).align(Center),
        );

        Box::new(ui::tap(item, &id, move || Tools::write().page = at)) as Box<dyn Widget>
    });

    Rectangle::new().width(RAIL).height(height).align_child(Center, Center).child(Column::new(items.collect()).gap(10.0))
}

/// The usual lengths, each on a shape of its own, a field for any other, and what is running.
fn timers(c: &Scheme, (width, height): (f32, f32)) -> Rectangle {
    const USUAL: [(u64, Form); 6] = [
        (1, Form::Circle),
        (5, Form::Cookie(4)),
        (10, Form::Polygon(5)),
        (15, Form::Cookie(6)),
        (25, Form::Sunny(8)),
        (60, Form::Cookie(12)),
    ];

    let timers = Timers::read();
    let wrong = Tools::read().wrong_time;

    let each = ((width - GAP * 5.0) / 6.0).floor().min(104.0);

    let usual = USUAL.map(|(minutes, form)| {
        let id = format!("tool usual {minutes}");

        let near = motion::hover(&id);

        let number = Column::new(children![
            text(minutes.to_string(), (each * 0.3).round(), c.on_primary_container).weight(Weight::SemiBold),
            text(t("min", "мин"), SMALL, c.on_primary_container),
        ])
        .align(Center);

        let back = shape(form, each, spring(format!("{id} turn"), near * 20.0), mix(c.primary_container, c.primary, near * 0.18));

        let button = Rectangle::new().width(each).height(each).child(Stack::new(children![back, ui::boxed(each, each, number)]));

        Box::new(ui::tap(button, &id, move || Timers::add("", Duration::from_secs(minutes * 60)))) as Box<dyn Widget>
    });

    let input = TextInput::new("timer")
        .placeholder(t("10m tea", "10м чай"))
        .on_change(|_| {
            if Tools::read().wrong_time {
                Tools::write().wrong_time = false;
            }
        })
        .on_submit(|typed| match parse(&typed) {
            Some((time, label)) => {
                Timers::add(&label, time);

                TextInput::set_text("timer", "");
            }
            None => Tools::write().wrong_time = true,
        });

    let field = ui::field(c, Some(icons::ADD), Parent, 48.0, input);

    let field = if wrong { field.border(2.0, c.error) } else { field };

    let top = each + GAP + 48.0 + GAP;

    let columns = ((width + GAP) / (190.0 + GAP)).floor().max(1.0);
    let wide = ((width - GAP * (columns - 1.0)) / columns).floor();

    let mut rows: Items = Vec::new();

    for line in timers.list.chunks(columns as usize) {
        let cards = line.iter().map(|timer| Box::new(timer_card(c, timer, wide)) as Box<dyn Widget>);

        rows.push(Box::new(Row::new(cards.collect()).gap(GAP)));
    }

    let list: Box<dyn Widget> = if rows.is_empty() {
        Box::new(ui::empty(c, icons::HOURGLASS_EMPTY, t("No timers", "Таймеров нет"), ""))
    } else {
        Box::new(ui::scroll::rounded(c, "timers", (width, height - top), ui::corner(), 0.0, Column::new(rows).gap(GAP).width(width)))
    };

    Rectangle::new().width(width).height(height).child(
        Column::new(children![
            Row::new(usual.into_iter().collect()).width(Parent).justify(amane::SpaceBetween),
            field,
            Rectangle::new().width(Parent).height((height - top).max(1.0)).child(Column::new(vec![list]).width(Parent).height(Parent)),
        ])
        .gap(GAP)
        .width(Parent),
    )
}

/// A running timer: the time that is left in a ring that ripples for as long as it counts.
fn timer_card(c: &Scheme, timer: &Timer, width: f32) -> Rectangle {
    const RING: f32 = 104.0;
    const TALL: f32 = 40.0;
    const PAD: f32 = 12.0;

    let id = timer.id;

    let part = timer.left().as_secs_f32() / timer.total.as_secs_f32().max(1.0);

    let running = timer.running();

    let front = if running { c.primary } else { c.outline };

    let phase = (motion::seconds(running) * 0.4).fract();

    let ring = wavy_ring(
        RING,
        glide(format!("timer {id} part"), part, 900),
        Wave { stroke: 6.0, swing: spring(format!("timer {id} swing"), if running { 2.2 } else { 0.0 }).max(0.0), length: 22.0, phase },
        front,
        c.surface_container_highest,
    );

    let left = length_text(timer.left());

    let size = if left.len() > 5 { 18.0 } else { 26.0 };

    let ring = Stack::new(children![ring, ui::boxed(RING, RING, text(left, size, c.on_surface).weight(Weight::SemiBold))])
        .width(RING)
        .height(RING);

    let name = if timer.label.is_empty() { length_text(timer.total) } else { timer.label.clone() };

    let beside = width - PAD * 3.0 - RING;

    let name = Rectangle::new().width(beside).height(20.0).align_child(Center, Center).child(strong(name, BODY, c.on_surface).elide());

    let half = ((beside - ui::ROW_GAP) / 2.0).floor();

    let button = |name: &str, symbol: &str, colors: (Color, Color), place: usize, action: Box<dyn Fn()>| {
        let id = format!("tool {name} {id}");

        ui::piece(&id, (half, TALL), Ends::ALL.beside(place, 2), colors, icon(symbol, 22.0, colors.1), action)
    };

    let colors = if running { (c.primary, c.on_primary) } else { (c.secondary_container, c.on_secondary_container) };

    let buttons = Row::new(children![
        button("pause", if running { icons::PAUSE } else { icons::PLAY_ARROW }, colors, 0, Box::new(move || Timers::toggle(id))),
        button("remove", icons::CLOSE, (c.surface_container_highest, c.on_surface), 1, Box::new(move || Timers::remove(id))),
    ])
    .gap(ui::ROW_GAP);

    ui::group(c, width, PAD * 2.0 + RING, PAD)
        .align_child(Start, Center)
        .child(Row::new(children![ring, Column::new(children![name, buttons]).gap(12.0)]).gap(PAD).align(Center))
}

fn tenths(time: Duration) -> String {
    format!("{}.{}", time_text(time), time.subsec_millis() / 100)
}

fn watch(c: &Scheme, (width, height): (f32, f32)) -> Rectangle {
    const LAP: f32 = 44.0;
    const BUTTON: f32 = 52.0;
    const APART: f32 = 16.0;

    let face_size = (height - BUTTON - APART).clamp(140.0, 280.0).floor();

    let timers = Timers::read();

    let time = timers.stopwatch();
    let running = timers.watch_running();

    // once around a minute
    let part = (time.as_secs_f32() / 60.0).fract();

    let ring = wavy_ring(
        face_size,
        part,
        Wave {
            stroke: 9.0,
            swing: spring("watch swing", if running { 4.0 } else { 0.0 }).max(0.0),
            length: 40.0,
            phase: (motion::seconds(running) * 0.4).fract(),
        },
        c.primary,
        c.surface_container_highest,
    );

    let shown = tenths(time);

    let number = text(shown.as_str(), face_size * if shown.len() > 6 { 0.16 } else { 0.22 }, c.on_surface).weight(Weight::SemiBold);

    let face = Stack::new(children![ring, ui::boxed(face_size, face_size, number)]).width(face_size).height(face_size);

    let started = !time.is_zero();

    // one bar under the face, which has a second button as soon as there is something to end or to note
    let more = spring("watch more", if running || started { 1.0 } else { 0.0 }).max(0.0);

    let count = if more > 0.05 { 2 } else { 1 };

    let button = |id: &'static str, name: &str, wide: f32, place: usize, colors: (Color, Color), action: fn()| {
        Box::new(ui::piece(id, (wide, BUTTON), Ends::ALL.beside(place, count), colors, icon(name, 28.0, colors.1), action)) as Box<dyn Widget>
    };

    let toggle = button(
        "watch toggle",
        if running { icons::PAUSE } else { icons::PLAY_ARROW },
        128.0,
        0,
        (c.primary, c.on_primary),
        Timers::toggle_watch,
    );

    let mut buttons: Items = vec![toggle];

    if count == 2 {
        let quiet = (surface::inner(c.surface_container_highest), c.on_surface);
        let wide = (72.0 * more).max(1.0);

        buttons.push(if running {
            button("watch lap", icons::FLAG, wide, 1, quiet, Timers::lap)
        } else {
            button("watch reset", icons::RESTART_ALT, wide, 1, quiet, Timers::reset_watch)
        });
    }

    let mut laps: Vec<Rectangle> = Vec::new();
    let mut before = Duration::ZERO;

    for (index, lap) in timers.laps.iter().enumerate() {
        let length = *lap - before;

        before = *lap;

        let number = strong(format!("{}", index + 1), BODY, c.on_surface_variant);

        let line = Row::new(children![
            Rectangle::new().width(40.0).height(22.0).align_child(Start, Center).child(number),
            strong(tenths(length), BODY, c.on_surface),
            Rectangle::new().width(Parent).height(1.0),
            text(tenths(*lap), BODY, c.on_surface_variant),
        ])
        .align(Center)
        .width(Parent);

        laps.push(
            ui::fill_width(LAP)
                .fill(surface::inner(c.surface_container_high))
                .padding(Padding { left: 14.0, right: 14.0, ..Default::default() })
                .align_child(Start, Center)
                .child(line),
        );
    }

    // the last lap is the one being looked at
    laps.reverse();

    let main = Column::new(children![face, Row::new(buttons).gap(ui::ROW_GAP)]).gap(APART).align(Center);

    let shown = glide("watch laps", if laps.is_empty() { 0.0 } else { 1.0 }, motion::STEADY);

    // the laps come in from the side and push the face over
    let list = 250.0_f32.min(width * 0.45);
    let left = width - (list + GAP * 2.0) * shown;

    let mut parts: Items = vec![Box::new(Rectangle::new().width(left).height(height).align_child(Center, Center).child(main))];

    if !laps.is_empty() {
        let laps = Rectangle::new().width(list).height(height).opacity(shown).child(ui::scroll::rounded(c, "laps", (list, height), ui::corner(), 0.0, ui::rows(laps)));

        parts.push(Box::new(laps.translate(left + GAP * 2.0, 0.0)));
    }

    Rectangle::new().width(width).height(height).clip().child(Stack::new(parts))
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Length => t("Length", "Длина"),
        Kind::Mass => t("Mass", "Масса"),
        Kind::Temperature => t("Temperature", "Температура"),
        Kind::Volume => t("Volume", "Объём"),
        Kind::Speed => t("Speed", "Скорость"),
        Kind::Area => t("Area", "Площадь"),
        Kind::Data => t("Data", "Данные"),
        Kind::Time => t("Time", "Время"),
    }
}

fn kind_symbol(kind: Kind) -> &'static str {
    match kind {
        Kind::Length => icons::STRAIGHTEN,
        Kind::Mass => icons::SCALE,
        Kind::Temperature => icons::THERMOSTAT,
        Kind::Volume => icons::WATER_DROP,
        Kind::Speed => icons::SPEED,
        Kind::Area => icons::CROP_SQUARE,
        Kind::Data => icons::HARD_DRIVE,
        Kind::Time => icons::SCHEDULE,
    }
}

/// Every unit of a kind at once: type a number, pick what it is in, read the rest.
fn units(c: &Scheme, (width, height): (f32, f32)) -> Rectangle {
    const KINDS: [Kind; 8] = [
        Kind::Length,
        Kind::Mass,
        Kind::Temperature,
        Kind::Volume,
        Kind::Speed,
        Kind::Area,
        Kind::Data,
        Kind::Time,
    ];

    const TILE: f32 = 48.0;
    const HERO: f32 = 76.0;

    let tools = Tools::read();

    let each = ((width - ui::ROW_GAP * 7.0) / 8.0).floor();

    let kinds = KINDS.into_iter().enumerate().map(|(index, kind)| {
        let id = format!("kind {kind:?}");
        let on = kind == tools.kind;

        let (fill, ink) = if on { (c.primary, c.on_primary) } else { (surface::inner(c.surface_container_highest), c.on_surface_variant) };

        let fill = motion::color(&id, fill);

        // what is left over after whole pixels goes to the last one
        let wide = if index == 7 { width - (each + ui::ROW_GAP) * 7.0 } else { each };

        let tile = Rectangle::new()
            .width(wide)
            .height(TILE)
            .fill(ui::lit(&id, fill, c.on_surface))
            .align_child(Center, Center)
            .child(icon(kind_symbol(kind), 24.0, ink));

        let tile = ui::chosen_round(&id, tile, (index == 0, index == 7), on, TILE);

        Box::new(ui::tap(tile, &id, move || {
            let mut tools = Tools::write();

            tools.kind = kind;
            tools.from = UNITS.iter().position(|unit| unit.kind == kind).unwrap_or(0);
        })) as Box<dyn Widget>
    });

    let kinds = Row::new(kinds.collect()).gap(ui::ROW_GAP);

    let amount = evaluate(&tools.amount);

    let from = &UNITS[tools.from];

    // the number that is converted stands in the largest letters
    let input = TextInput::new("units amount")
        .placeholder("1")
        .size(36.0)
        .color(c.on_primary_container)
        .on_change(|amount| Tools::write().amount = amount);

    let hero = ui::fill_width(HERO)
        .radius(ui::corner())
        .fill(c.primary_container)
        .padding(Padding { left: 18.0, right: 18.0, ..Default::default() })
        .align_child(Start, Center)
        .child(
            Row::new(children![
                Rectangle::new().width(Parent).height(48.0).align_child(Start, Center).child(input),
                Column::new(children![
                    strong(from.name(), ui::TITLE, c.on_primary_container),
                    text(kind_name(tools.kind), SMALL, c.on_primary_container),
                ])
                .align(amane::End),
            ])
            .gap(16.0)
            .align(Center)
            .width(Parent),
        );

    let mut rows: Vec<Rectangle> = Vec::new();

    for (index, unit) in UNITS.iter().enumerate().filter(|(index, unit)| unit.kind == tools.kind && *index != tools.from) {
        let value = amount.map_or_else(|| String::from("–"), |amount| shown_number(convert(amount, from, unit)));

        let id = format!("unit {index}");

        let line = ui::spread(strong(value, 17.0, c.on_surface), text(unit.name(), BODY, c.on_surface_variant));

        rows.push(ui::card_row(c, &id, false, 48.0, line, move |_| Tools::write().from = index));
    }

    let room = height - TILE - HERO - GAP * 2.0;

    Rectangle::new().width(width).height(height).child(
        Column::new(children![
            kinds,
            hero,
            ui::scroll::rounded(c, "units", (width, room.max(1.0)), ui::corner(), 0.0, ui::rows(rows).width(width)),
        ])
        .gap(GAP)
        .width(Parent),
    )
}

fn code(c: &Scheme, (width, height): (f32, f32)) -> Rectangle {
    const FIELD: f32 = 48.0;
    const COPY: f32 = 64.0;

    let tools = Tools::read();

    let size = (height - FIELD - GAP).min(width).min(420.0);

    let code = (!tools.code.is_empty()).then(|| qrcode::QrCode::new(tools.code.as_bytes()));

    let mut ready = false;

    let picture: Box<dyn Widget> = match code {
        // an empty sheet of the same size, so nothing jumps with the first letter
        None => Box::new(
            Rectangle::new()
                .width(size)
                .height(size)
                .radius(ui::corner())
                .fill(surface::inner(c.surface_container_high))
                .align_child(Center, Center)
                .child(line_icon(icons::QR_CODE, 88.0, c.outline_variant)),
        ),
        Some(Ok(code)) => {
            ready = true;

            Box::new(draw_code(&code, size))
        }
        Some(Err(_)) => Box::new(text(t("Too long", "Слишком длинно"), BODY, c.error)),
    };

    let input = TextInput::new("qr code").placeholder(t("Text or a link", "Текст или ссылка")).on_change(|text| Tools::write().code = text);

    // joined to the field, and there is nothing to copy before something is typed
    let ends = |place: usize| Ends::ALL.beside(place, 2);

    let on = glide("qr ready", if ready { 1.0 } else { 0.0 }, QUICK);

    let colors = (mix(c.surface_container_highest, c.primary, on), mix(c.outline, c.on_primary, on));

    let copy = ui::piece("qr copy", (COPY, FIELD), ends(1), colors, icon(icons::CONTENT_COPY, 22.0, colors.1), copy_code);

    let field = ends(0).on(ui::field(c, Some(icons::EDIT), width - COPY - ui::ROW_GAP, FIELD, input));

    Rectangle::new().width(width).height(height).child(
        Column::new(children![
            Row::new(children![field, copy]).gap(ui::ROW_GAP),
            Rectangle::new().width(Parent).height((height - FIELD - GAP).max(1.0)).align_child(Center, Center).child(Row::new(vec![picture])),
        ])
        .gap(GAP)
        .width(Parent),
    )
}

/// Copies the code as a picture, for a message or a page.
fn copy_code() {
    /// The pixels of one square, and the empty ones around that the standard asks for.
    const SCALE: usize = 12;
    const QUIET: usize = 4;

    let Ok(code) = qrcode::QrCode::new(Tools::read().code.as_bytes()) else {
        return;
    };

    let (modules, colors) = (code.width(), code.to_colors());

    let side = (modules + QUIET * 2) * SCALE;

    let mut pixels = vec![255; side * side * 3];

    for y in 0..modules * SCALE {
        for x in 0..modules * SCALE {
            if colors[y / SCALE * modules + x / SCALE] == qrcode::Color::Dark {
                let at = ((y + QUIET * SCALE) * side + x + QUIET * SCALE) * 3;

                pixels[at..at + 3].fill(0);
            }
        }
    }

    let picture = crate::services::frames::Frame { width: side, height: side, pixels };

    std::thread::spawn(move || {
        let path = crate::paths::runtime("code.png");

        match picture.save(&path, true) {
            Ok(()) => Clips::copy_picture(&path),
            Err(error) => eprintln!("amend4: could not make the code: {error}"),
        }

        let _ = std::fs::remove_file(path);
    });
}

/// Always dark on white, since many cameras do not read the other way round.
fn draw_code(code: &qrcode::QrCode, size: f32) -> Rectangle {
    let modules = code.width();

    // whole pixels keep the squares sharp; the standard asks for four empty ones around
    let module = (size / (modules + 8) as f32).floor().max(1.0);
    let side = module * (modules + 8) as f32;

    let mut path = Path::new();

    for (index, color) in code.to_colors().into_iter().enumerate() {
        if color == qrcode::Color::Light {
            continue;
        }

        let (x, y) = (((index % modules) + 4) as f32 * module, ((index / modules) + 4) as f32 * module);

        path = path.move_to(x, y).line_to(x + module, y).line_to(x + module, y + module).line_to(x, y + module).close();
    }

    Rectangle::new()
        .width(side)
        .height(side)
        .radius(ui::corner())
        .fill(Color::WHITE)
        .child(Canvas::new().width(side).height(side).shapes(shapes![path.fill(Color::BLACK)]))
}
