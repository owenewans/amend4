//! Timers, a to-do list, a unit converter and QR codes.

use amane::{
    Canvas, Center, Color, Column, Key, Parent, Path, Rectangle, Row, ScrollArea, Service, Shape, Start, TextInput,
    Weight, Widget, Window, children, close_window, open_window, shapes, window_size,
};

use crate::i18n::t;
use crate::services::calc::{Kind, UNITS, convert, evaluate, shown_number};
use crate::services::timers::{Timers, length_text, parse};
use crate::shell::desktop::todo_list;
use crate::theme::{Scheme, Theme};
use crate::ui::{self, BODY, Items, Look, SMALL, icons, segmented, small_ring, strong, text};

const NAME: &str = "tools";

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Timers,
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
        _ => (640.0, 560.0),
    };

    let (inside, room) = ((width - 48.0).min(720.0), height - 48.0 - 40.0 - 20.0);

    let tabs = segmented(
        &c,
        "tools page",
        &[
            (Page::Timers, String::from(t("Timers", "Таймеры"))),
            (Page::Todo, String::from(t("To-do", "Дела"))),
            (Page::Units, String::from(t("Units", "Единицы"))),
            (Page::Code, String::from(t("QR code", "QR-код"))),
        ],
        page,
        |page| Tools::write().page = page,
    );

    let body = match page {
        Page::Timers => timers(&c, inside, room),
        Page::Todo => {
            Rectangle::new().width(inside).height(room).child(todo_list(&c, "tools", "tools todo", "tools todo input"))
        }
        Page::Units => units(&c, inside, room),
        Page::Code => code(&c, inside, room),
    };

    Window::new()
        .title(t("Tools", "Инструменты"))
        .size(640.0, 560.0)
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
                .padding(24.0)
                .align_child(Center, Start)
                .child(Rectangle::new().width(inside).height(Parent).child(Column::new(children![tabs, body]).gap(20.0))),
        )
}

fn timers(c: &Scheme, width: f32, height: f32) -> Rectangle {
    let timers = Timers::read();
    let wrong = Tools::read().wrong_time;

    let mut rows: Items = vec![
        Box::new(ui::field(
            c,
            Some(icons::TIMER),
            Parent,
            52.0,
            TextInput::new("timer")
                .placeholder(t("10m tea, 1h30m, 12:30", "10м чай, 1ч30м, 12:30"))
                .on_change(|_| {
                    if Tools::read().wrong_time {
                        Tools::write().wrong_time = false;
                    }
                })
                .on_submit(|text| match parse(&text) {
                    Some((time, label)) => {
                        Timers::add(&label, time);

                        TextInput::set_text("timer", "");
                    }
                    None => Tools::write().wrong_time = true,
                }),
        )),
    ];

    if wrong {
        rows.push(Box::new(text(
            t("Not a time", "Это не время"),
            SMALL,
            c.error,
        )));
    }

    // the usual ones are a click away
    const USUAL: [u64; 6] = [1, 5, 10, 15, 25, 60];

    let each = ((width - 6.0 * (USUAL.len() - 1) as f32) / USUAL.len() as f32).floor();

    let usual = USUAL.map(|minutes| {
        let id = format!("tool usual {minutes}");

        let chip = Rectangle::new()
            .width(each)
            .height(44.0)
            .radius(ui::squeezed(&id, 22.0, 12.0))
            .fill(ui::lit(&id, c.surface_container_high, c.on_surface))
            .align_child(Center, Center)
            .child(strong(format!("{minutes} {}", t("min", "мин")), BODY, c.on_surface));

        Box::new(ui::tap(chip, &id, move || Timers::add("", std::time::Duration::from_secs(minutes * 60)))) as Box<dyn Widget>
    });

    rows.push(Box::new(Row::new(usual.into_iter().collect()).gap(6.0)));

    let mut cards: Vec<Rectangle> = Vec::new();

    for timer in &timers.list {
        let id = timer.id;

        let part = timer.left().as_secs_f32() / timer.total.as_secs_f32().max(1.0);

        let symbol = if timer.running() { icons::PAUSE } else { icons::PLAY_ARROW };

        let whole = length_text(timer.total);

        let name = if timer.label.is_empty() { whole } else { format!("{}, {whole}", timer.label) };

        let row = Row::new(children![
            small_ring(part, 52.0, 6.0, c.primary, c.surface_container_highest),
            Column::new(children![
                text(length_text(timer.left()), 28.0, c.on_surface).weight(Weight::SemiBold),
                text(name, SMALL, c.on_surface_variant).elide(),
            ])
            .width(Parent),
            ui::icon_button(c, &format!("tool pause {id}"), symbol, 44.0, Look::Tonal, move || Timers::toggle(id)),
            ui::icon_button(c, &format!("tool remove {id}"), icons::DELETE, 44.0, Look::Plain, move || Timers::remove(id)),
        ])
        .gap(12.0)
        .align(Center)
        .width(Parent);

        cards.push(ui::fill_width(84.0).fill(ui::surface::inner(c.surface_container)).padding(16.0).child(row));
    }

    if !cards.is_empty() {
        rows.push(Box::new(ui::rows(cards)));
    }

    let time = timers.stopwatch();

    let watch = format!("{}.{}", crate::services::track::time_text(time), time.subsec_millis() / 100);

    let mut buttons: Items = vec![Box::new(ui::button(
        c,
        "watch toggle",
        None,
        if timers.watch_running() { t("Stop", "Стоп") } else { t("Start", "Старт") },
        Look::Filled,
        Timers::toggle_watch,
    ))];

    if timers.watch_running() {
        buttons.push(Box::new(ui::button(c, "watch lap", None, t("Lap", "Круг"), Look::Tonal, Timers::lap)));
    } else if !time.is_zero() {
        buttons.push(Box::new(ui::button(c, "watch reset", None, t("Reset", "Сброс"), Look::Plain, Timers::reset_watch)));
    }

    let heading = strong(t("Stopwatch", "Секундомер"), BODY, c.on_surface_variant);

    let mut cards = vec![
        ui::fill_width(124.0).fill(ui::surface::inner(c.surface_container)).padding(20.0).child(
            Column::new(children![
                heading,
                ui::spread(text(watch, 48.0, c.on_surface).weight(Weight::SemiBold), Row::new(buttons).gap(6.0)),
            ])
            .gap(4.0)
            .width(Parent),
        ),
    ];

    let mut before = std::time::Duration::ZERO;
    let mut laps: Vec<Rectangle> = Vec::new();

    for (index, lap) in timers.laps.iter().enumerate() {
        let length = *lap - before;

        before = *lap;

        let line = ui::spread(
            text(format!("{} {}", t("Lap", "Круг"), index + 1), BODY, c.on_surface_variant),
            strong(
                format!("{}.{}", crate::services::track::time_text(length), length.subsec_millis() / 100),
                BODY,
                c.on_surface,
            ),
        );

        laps.push(
            ui::fill_width(44.0)
                .fill(ui::surface::inner(c.surface_container))
                .padding(amane::Padding { top: 0.0, right: 20.0, bottom: 0.0, left: 20.0 })
                .align_child(Start, Center)
                .child(line),
        );
    }

    // the last lap is the one being looked at
    cards.extend(laps.into_iter().rev());

    rows.push(Box::new(ui::rows(cards)));

    Rectangle::new()
        .width(width)
        .height(height)
        .child(ScrollArea::new("timers", Column::new(rows).gap(12.0).width(Parent)))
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

/// Every unit of a kind at once: type a number, pick what it is in, read the rest.
fn units(c: &Scheme, width: f32, height: f32) -> Rectangle {
    let tools = Tools::read();

    let kinds = [
        Kind::Length,
        Kind::Mass,
        Kind::Temperature,
        Kind::Volume,
        Kind::Speed,
        Kind::Area,
        Kind::Data,
        Kind::Time,
    ];

    let mut names: Items = Vec::new();

    for kind in kinds {
        names.push(Box::new(ui::list_row(
            c,
            &format!("kind {kind:?}"),
            kind == tools.kind,
            44.0,
            strong(kind_name(kind), BODY, if kind == tools.kind { c.on_secondary_container } else { c.on_surface }),
            move |_| {
                let mut tools = Tools::write();

                tools.kind = kind;
                tools.from = UNITS.iter().position(|unit| unit.kind == kind).unwrap_or(0);
            },
        )));
    }

    let amount = evaluate(&tools.amount);

    let from = &UNITS[tools.from];

    let field = ui::field(
        c,
        None,
        Parent,
        52.0,
        TextInput::new("units amount")
            .placeholder("1")
            .on_change(|amount| Tools::write().amount = amount),
    );

    let mut rows: Vec<Rectangle> = Vec::new();

    for (index, unit) in UNITS.iter().enumerate().filter(|(_, unit)| unit.kind == tools.kind) {
        let chosen = index == tools.from;

        let value = amount.map_or_else(|| String::from("–"), |amount| shown_number(convert(amount, from, unit)));

        let ink = if chosen { c.on_secondary_container } else { c.on_surface };

        rows.push(ui::card_row(
            c,
            &format!("unit {index}"),
            chosen,
            48.0,
            ui::spread(
                strong(value, BODY, ink),
                text(unit.name(), BODY, if chosen { ink } else { c.on_surface_variant }),
            ),
            move |_| Tools::write().from = index,
        ).fill(ui::lit(&format!("unit {index}"), if chosen { c.secondary_container } else { ui::surface::inner(c.surface_container) }, c.on_surface)));
    }

    Rectangle::new().width(width).height(height).child(
        Row::new(children![
            Rectangle::new().width(170.0).height(height).child(Column::new(names).width(Parent)),
            Rectangle::new()
                .width(width - 170.0 - 24.0)
                .height(height)
                .child(Column::new(children![field, ScrollArea::new("units", ui::rows(rows))]).gap(12.0).width(Parent).height(Parent)),
        ])
        .gap(24.0),
    )
}

fn code(c: &Scheme, width: f32, height: f32) -> Rectangle {
    let tools = Tools::read();

    let size = (height - 52.0 - 24.0).min(width).min(380.0);

    let picture: Box<dyn Widget> = if tools.code.is_empty() {
        // an empty sheet of the same size, so nothing jumps with the first letter
        let sheet = Rectangle::new()
            .width(size)
            .height(size)
            .radius(24.0)
            .fill(ui::surface::inner(c.surface_container))
            .align_child(Center, Center)
            .child(ui::icon(icons::QR_CODE, 72.0, c.outline_variant));

        Box::new(ui::boxed(width, size, sheet))
    } else {
        match qrcode::QrCode::new(tools.code.as_bytes()) {
            Ok(code) => Box::new(ui::boxed(width, size, draw_code(&code, size))),
            Err(_) => Box::new(ui::boxed(width, size, text(t("Too long", "Слишком длинно"), BODY, c.error))),
        }
    };

    Rectangle::new().width(width).height(height).child(
        Column::new(vec![
            Box::new(ui::field(
                c,
                Some(icons::EDIT),
                Parent,
                52.0,
                TextInput::new("qr code")
                    .placeholder(t("Text or a link", "Текст или ссылка"))
                    .on_change(|text| Tools::write().code = text),
            )),
            picture,
        ])
        .gap(24.0)
        .width(Parent),
    )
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
        .radius(16.0)
        .fill(Color::WHITE)
        .child(Canvas::new().width(side).height(side).shapes(shapes![path.fill(Color::BLACK)]))
}
