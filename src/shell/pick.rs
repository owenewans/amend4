use std::cell::Cell;
use std::sync::Arc;

use amane::{Center, Column, Key, Layer, LayerWindow, Monitor, Parent, Rectangle, Row, TextInput, children};

use super::ask::{INSIDE, dialog, head};
use super::toasts::is_here;
use crate::i18n::t;
use crate::services::filling::{self, Filling, Pick, What};
use crate::services::keepass::Entry;
use crate::theme::{Scheme, Theme};
use crate::ui::scroll::{reveal, sight};
use crate::ui::{self, Look, ROW_GAP, SMALL, icon, icons, text};

const NAME: &str = "amend4-passwords";
const INPUT: &str = "passwords search";
const LIST: &str = "passwords list";

const ROW: f32 = 56.0;
const TALL: f32 = 5.0 * (ROW + ROW_GAP) - ROW_GAP;

const MOST: usize = 60;

thread_local! {
    static OPEN: Cell<bool> = const { Cell::new(false) };
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let filling = Filling::read();

    let Some(pick) = filling.pick.as_ref().filter(|pick| !pick.aside && is_here(monitor)) else {
        if filling.pick.is_none() {
            OPEN.set(false);
        }

        return super::away(NAME, Layer::Overlay);
    };

    if !OPEN.replace(true) {
        TextInput::set_text(INPUT, "");
    }

    sight(LIST, filling.turn, TALL, TALL);

    let c = Theme::colors();

    dialog(&c, monitor, NAME, content(&c, pick, filling.what), filling.progress(), |key| match key {
        Key::Escape => filling::close(),
        Key::Up => show(filling::step(-1)),
        Key::Down => show(filling::step(1)),
        _ => {}
    })
}

fn show(index: usize) {
    let top = index as f32 * (ROW + ROW_GAP);

    reveal(LIST, top, top + ROW);
}

fn content(c: &Scheme, pick: &Pick, what: What) -> Column {
    let mut items = head(c, icons::KEY, t("Fill in a password", "Подставить пароль"));

    let window = pick.window.as_ref().map(|window| if window.title.is_empty() { window.app.as_str() } else { window.title.as_str() });
    let window = match window {
        Some(name) => format!("{} {name}", t("Goes to:", "Куда:")),
        None => String::from(t("No window in front", "Нет активного окна")),
    };

    let window = text(window, SMALL, c.on_surface_variant).elide();

    let search = TextInput::new(INPUT)
        .placeholder(t("Search", "Поиск"))
        .focused()
        .on_change(|query| {
            filling::search(query);

            show(0);
        })
        .on_submit(|_| filling::take_chosen());

    let kinds = [
        (What::Both, String::from(t("Name and password", "Имя и пароль"))),
        (What::Name, String::from(t("Name", "Имя"))),
        (What::Password, String::from(t("Password", "Пароль"))),
    ];

    let kinds = ui::segmented(c, "passwords what", &kinds, what, filling::set_what);

    let cancel = ui::button(c, "passwords cancel", None, t("Cancel", "Отмена"), Look::Plain, filling::close);
    let fill = ui::button(c, "passwords fill", None, t("Fill in", "Подставить"), Look::Filled, filling::take_chosen);

    let tall = ui::height_of(&fill);
    let room = INSIDE - ui::width_of(&cancel) - ui::width_of(&fill) - 8.0;

    items.push(Box::new(Rectangle::new().width(INSIDE).height(18.0).align_child(Center, Center).child(window)));
    items.push(Box::new(ui::field(c, Some(icons::SEARCH), INSIDE, 48.0, search)));
    items.push(Box::new(list(c, pick)));
    items.push(Box::new(Rectangle::new().width(INSIDE).height(ui::height_of(&kinds)).align_child(Center, Center).child(kinds)));
    items.push(Box::new(Row::new(children![ui::space(room, tall), cancel, fill]).gap(4.0)));

    Column::new(items).gap(12.0)
}

fn list(c: &Scheme, pick: &Pick) -> Rectangle {
    let place = Rectangle::new().width(INSIDE).height(TALL).align_child(Center, Center);

    if pick.busy {
        return place.child(Rectangle::new().width(40.0).height(40.0).child(ui::loader(40.0, c.primary)));
    }

    if let Some(trouble) = pick.trouble {
        return place.child(ui::empty(c, icons::ERROR, "KeePassXC", trouble.text()));
    }

    let found = pick.found();

    if found.is_empty() {
        return place.child(ui::empty(c, icons::SEARCH_OFF, t("Nothing found", "Ничего не найдено"), ""));
    }

    let rows = found.into_iter().take(MOST).enumerate().map(|(index, entry)| row(c, index, entry, index == pick.chosen)).collect();

    ui::scroll(c, LIST, (INSIDE, TALL), 0.0, ui::rows(rows))
}

fn row(c: &Scheme, index: usize, entry: Arc<Entry>, chosen: bool) -> Rectangle {
    let detail = [entry.user.as_str(), entry.address.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  ·  ");

    let symbol = if entry.address.is_empty() { icons::KEY } else { icons::PUBLIC };

    let line = Row::new(children![
        icon(symbol, 22.0, if chosen { c.on_secondary_container } else { c.on_surface_variant }),
        ui::two_lines(c, &entry.title, &detail),
    ])
    .gap(12.0)
    .align(Center)
    .width(Parent);

    ui::card_row(c, &format!("passwords {index}"), chosen, ROW, line, move |_| filling::take(entry.clone()))
}
