use std::cell::RefCell;

use amane::{
    Center, Color, Column, End, Full, Key, Keyboard, Layer, LayerWindow, Monitor, Parent, Rectangle, Row, Stack, TextInput, Widget, Zone,
    children,
};

use super::toasts::is_here;
use crate::i18n::t;
use crate::services::polkit::{self, Ask, Asking};
use crate::theme::{Scheme, Theme};
use crate::ui::shapes::Form;
use crate::ui::{self, BODY, Items, Look, SMALL, TITLE, at, height_of, icons, motion, strong, surface, text};

const NAME: &str = "amend4-ask";
const INPUT: &str = "polkit password";

const WIDTH: f32 = 420.0;
const PADDING: f32 = 24.0;
pub(super) const INSIDE: f32 = WIDTH - PADDING * 2.0;
const RADIUS: f32 = 28.0;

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

    let Some(ask) = asking.ask.as_ref().filter(|ask| !ask.aside && is_here(monitor)) else {
        if asking.ask.is_none() {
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

    dialog(&c, monitor, NAME, content(&c, ask), asking.progress(), |key| {
        if key == Key::Escape {
            polkit::cancel();
        }
    })
}

pub(super) fn dialog(
    c: &Scheme,
    monitor: &Monitor,
    name: &'static str,
    content: Column,
    progress: f32,
    pressed: impl Fn(Key) + 'static,
) -> LayerWindow {
    let (width, height) = (monitor.width as f32, monitor.height as f32);

    let tall = height_of(&content) + PADDING * 2.0;

    let card = Rectangle::new()
        .width(WIDTH)
        .height(tall)
        .radius(RADIUS)
        .fill(surface::paint(c, c.surface_container_low))
        .border(1.0, ui::rim(c))
        .padding(PADDING)
        .child(content);

    let (x, y) = (((width - WIDTH) / 2.0).round(), ((height - tall) / 2.0 + (1.0 - motion::spatial(progress)) * 14.0).round());

    let card = surface::mounted(c, card, surface::Spot { x, y, screen: (width, height) }, RADIUS, true).opacity(motion::effects(progress));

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
    let message = text(ask.message.as_str(), BODY, c.on_surface).wrap().max_lines(4);
    let what = text(ask.what.as_str(), SMALL, c.on_surface_variant).wrap().max_lines(3);

    let (message_tall, what_tall) = (message.height_in(INSIDE), what.height_in(INSIDE));

    let mut items = if ask.finger {
        head(c, icons::FINGERPRINT, t("Finger or password", "Палец или пароль"))
    } else {
        head(c, icons::LOCK, t("Password needed", "Нужен пароль"))
    };

    items.extend([
        Box::new(Rectangle::new().width(INSIDE).height(message_tall).child(message)),
        Box::new(Rectangle::new().width(INSIDE).height(what_tall).child(what)),
        Box::new(field(c, ask)),
    ] as [Box<dyn Widget>; 3]);

    if let Some((note, wrong)) = &ask.note {
        let note = text(note.as_str(), SMALL, if *wrong { c.error } else { c.on_surface_variant }).wrap().max_lines(3);
        let tall = note.height_in(INSIDE);

        items.push(Box::new(Rectangle::new().width(INSIDE).height(tall).child(note)));
    }

    items.push(Box::new(buttons(c, ask)));

    Column::new(items).gap(12.0)
}

pub(super) fn head(c: &Scheme, symbol: &str, title: &str) -> Items {
    let badge = ui::badge(symbol, Form::Cookie(9), 56.0, c.secondary_container, c.on_secondary_container);

    vec![
        Box::new(Rectangle::new().width(INSIDE).height(56.0).align_child(Center, Center).child(badge)),
        Box::new(Rectangle::new().width(INSIDE).height(28.0).align_child(Center, Center).child(strong(title, TITLE, c.on_surface))),
    ]
}

fn field(c: &Scheme, ask: &Ask) -> Row {
    const TALL: f32 = 48.0;
    const GAP: f32 = 8.0;

    let hint = match () {
        () if ask.checking => t("Checking", "Проверяю"),
        () if ask.question.is_empty() => t("Password", "Пароль"),
        () => ask.question.as_str(),
    };

    let input = TextInput::new(INPUT)
        .placeholder(hint)
        .focused()
        .on_change(|content| TYPED.set(content))
        .on_submit(|_| send());

    let input = if ask.plain { input } else { input.password() };

    let button = if ask.filling {
        ui::boxed(TALL, TALL, Rectangle::new().width(24.0).height(24.0).child(ui::loader(24.0, c.primary)))
    } else {
        ui::icon_button(c, "polkit fill", icons::KEY, TALL, Look::Tonal, polkit::fill)
    };

    Row::new(children![ui::field(c, None, INSIDE - TALL - GAP, TALL, input), button]).gap(GAP).align(Center)
}

fn buttons(c: &Scheme, ask: &Ask) -> Row {
    let cancel = ui::button(c, "polkit cancel", None, t("Cancel", "Отмена"), Look::Plain, polkit::cancel);
    let allow = ui::button(c, "polkit allow", None, t("Allow", "Разрешить"), Look::Filled, send);

    let tall = height_of(&allow);
    let room = INSIDE - ui::width_of(&cancel) - ui::width_of(&allow) - 16.0;

    let name = text(ask.user.as_str(), BODY, c.on_surface_variant).elide();

    let user = Rectangle::new().width(room).height(tall).align_child(amane::Start, Center);

    let user = if ask.others {
        let row = Row::new(children![ui::icon(icons::SWAP_VERT, 20.0, c.on_surface_variant), name]).gap(6.0).align(Center).width(Parent);

        ui::tap(user.radius(tall / 2.0).fill(ui::lit("polkit user", Color::TRANSPARENT, c.on_surface)).child(row), "polkit user", polkit::next_user)
    } else {
        user.child(name)
    };

    Row::new(children![user, cancel, allow]).gap(8.0).align(End)
}
