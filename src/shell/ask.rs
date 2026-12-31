use std::cell::RefCell;

use amane::{
    Center, Color, Column, Full, Key, Keyboard, Layer, LayerWindow, Monitor, Padding, Parent, Rectangle, Row, Stack, Start, TextInput,
    Zone, children,
};

use super::toasts::is_here;
use crate::i18n::t;
use crate::panels::inset;
use crate::services::account::Account;
use crate::services::polkit::{self, Ask, Asking};
use crate::theme::{Scheme, Theme};
use crate::ui::card::{self, Press, Tone};
use crate::ui::{self, BODY, Ends, Items, Look, at, height_of, icons, motion, strong, surface};

const NAME: &str = "amend4-ask";
const INPUT: &str = "polkit password";

pub(super) const WIDTH: f32 = 440.0;
const SIGN: f32 = 36.0;

thread_local! {
    static TYPED: RefCell<String> = const { RefCell::new(String::new()) };
}

fn set(content: &str) {
    TextInput::set_text(INPUT, content);

    TYPED.set(String::from(content));
}

fn send() {
    let content = TYPED.take();

    set("");

    polkit::answer(content);
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let asking = Asking::read();

    let Some(ask) = asking.ask().filter(|ask| !ask.aside && is_here(monitor)) else {
        if asking.ask().is_none() {
            forget();
        }

        return super::away(NAME, Layer::Overlay);
    };

    if let Some(put) = polkit::put()
        && (!put.gently || TYPED.with_borrow(String::is_empty))
    {
        set(&put.text);
    }

    let c = Theme::colors();

    dialog(&c, monitor, NAME, WIDTH, content(&c, ask), asking.progress(), |key| {
        if key == Key::Escape {
            polkit::cancel();
        }
    })
}

pub(super) fn inside() -> f32 {
    WIDTH - inset() * 2.0
}

pub(super) fn dialog(
    c: &Scheme,
    monitor: &Monitor,
    name: &'static str,
    wide: f32,
    content: Column,
    progress: f32,
    pressed: impl Fn(Key) + 'static,
) -> LayerWindow {
    let (width, height) = (monitor.width as f32, monitor.height as f32);

    let tall = height_of(&content) + inset() * 2.0;

    let card = ui::sheet(c, wide, tall, inset()).child(content);

    let (x, y) = (((width - wide) / 2.0).round(), ((height - tall) / 2.0 + (1.0 - motion::spatial(progress)) * 14.0).round());

    let card = surface::mounted(c, card, surface::Spot { x, y, screen: (width, height) }, ui::SHEET, true).opacity(motion::effects(progress));

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace(name)
        .keyboard(Keyboard::Exclusive)
        .on_key(pressed)
        .child(Stack::new(children![
            Rectangle::new().width(Parent).height(Parent).fill(Color::rgba(0, 0, 0, (140.0 * progress) as u8)).on_click(|_| {}),
            at(x, y, card),
        ]))
}

fn forget() {
    if polkit::put().is_some() {
        set("");
    }
}

fn content(c: &Scheme, ask: &Ask) -> Column {
    let inside = inside();

    let wrong = ask.note.as_ref().is_some_and(|(_, wrong)| *wrong);

    let (symbol, title) =
        if ask.finger { (icons::FINGERPRINT, t("Finger or password", "Палец или пароль")) } else { (icons::LOCK, t("Password needed", "Нужен пароль")) };

    let usual = if ask.finger { t("Touch the reader or type the password", "Приложите палец или введите пароль") } else { t("Type it to go on", "Введите его, чтобы продолжить") };

    let detail = match &ask.note {
        _ if ask.checking => t("Checking", "Проверяю"),
        Some((note, _)) => note.as_str(),
        None => usual,
    };

    let tone = if wrong && !ask.checking { Tone::Error } else { Tone::Accent };

    let rows = vec![card::told(c, inside, sign(c, ask), &ask.message, &ask.what), person(c, ask, inside)];
    let tall = rows.iter().map(|row| height_of(row)).sum::<f32>() + ui::ROW_GAP;

    let buttons = vec![
        Press::new("polkit cancel", t("Cancel", "Отмена"), Look::Plain, polkit::cancel),
        Press::new("polkit allow", t("Allow", "Разрешить"), Look::Filled, send).symbol(icons::CHECK),
    ];

    Column::new(children![
        card::hero(c, tone, symbol, inside, title, &[detail]),
        Rectangle::new().width(inside).height(tall).child(ui::rows(rows)),
        field(c, ask, inside),
        card::presses(c, inside, buttons),
    ])
    .gap(ui::APART)
}

fn sign(c: &Scheme, ask: &Ask) -> Rectangle {
    if !ask.icon.is_empty() && ui::has_icon(ask.icon) {
        return ui::app(c, ask.icon, SIGN);
    }

    let program = ask.what.split_whitespace().next().filter(|path| path.starts_with('/')).and_then(|path| path.rsplit('/').next());

    match program {
        Some(name) if ui::has_icon(name) => ui::app(c, name, SIGN),
        Some(_) => card::plain_sign(c, icons::TERMINAL, SIGN),
        None => card::plain_sign(c, icons::SHIELD, SIGN),
    }
}

fn person(c: &Scheme, ask: &Ask, width: f32) -> Rectangle {
    const TALL: f32 = 56.0;

    let picture = if Account::read().login == ask.user { ui::avatar(c, SIGN) } else { card::plain_sign(c, icons::PERSON, SIGN) };

    let room = width - 32.0 - SIGN - 14.0 - 28.0;

    let name = Rectangle::new().width(room).height(TALL).align_child(Start, Center).child(strong(ask.user.as_str(), BODY, c.on_surface).elide());

    let mut line: Items = vec![Box::new(picture), Box::new(name)];

    if ask.others {
        line.push(Box::new(ui::icon(icons::SWAP_VERT, 22.0, c.on_surface_variant)));
    }

    let fill = surface::inner(c.surface_container_high);

    let row = Rectangle::new().width(width).height(TALL).padding(Padding { left: 16.0, ..Default::default() }).align_child(Start, Center);

    if ask.others {
        ui::tap(row.fill(ui::lit("polkit user", fill, c.on_surface)).child(Row::new(line).gap(14.0).align(Center)), "polkit user", polkit::next_user)
    } else {
        row.fill(fill).child(Row::new(line).gap(14.0).align(Center))
    }
}

fn field(c: &Scheme, ask: &Ask, width: f32) -> Rectangle {
    const TALL: f32 = 52.0;
    const SIDE: f32 = 60.0;

    let hint = if ask.question.is_empty() { t("Password", "Пароль") } else { ask.question.as_str() };

    let input = TextInput::new(INPUT)
        .placeholder(hint)
        .focused()
        .on_change(|content| TYPED.set(content))
        .on_submit(|_| send());

    let input = if ask.plain { input } else { input.password() };

    if !ask.fills {
        return ui::field(c, Some(icons::KEY), width, TALL, input);
    }

    let ends = |index: usize| Ends::ALL.beside(index, 2);

    let field = ends(0).on(ui::field(c, Some(icons::KEY), width - SIDE - ui::ROW_GAP, TALL, input));

    let colors = Look::Tonal.colors(c);

    let face = if ask.filling { ui::boxed(24.0, 24.0, ui::loader(24.0, colors.1)) } else { ui::boxed(24.0, 24.0, ui::icon(icons::PASSWORD, 24.0, colors.1)) };

    let fill = ui::piece("polkit fill", (SIDE, TALL), ends(1), colors, face, polkit::fill);

    ui::boxed(width, TALL, Row::new(children![field, fill]).gap(ui::ROW_GAP))
}
