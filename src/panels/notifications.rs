//! Every notification that has not been dismissed.

use amane::{
    Center, Color, Column, Notification, Notifications, Parent, Rectangle, Row, Stack, Widget,
};

use crate::config::Settings;
use crate::i18n::t;
use crate::services::clock::Clock;
use crate::services::held::held;
use crate::state::Panels;
use crate::theme::Scheme;
use crate::ui::grip::{self, Release};
use crate::ui::{self, Items, Look, icons, motion};

use super::note::{self, PAD, Place};

const INSIDE: f32 = 392.0;

/// Between two cards of one program, and between two programs.
const CLOSE_BY: f32 = 3.0;
const APART: f32 = 8.0;

const OUTER: f32 = 22.0;
const INNER: f32 = 6.0;

/// Folds everything up again and forgets where the cards were.
pub fn reset() {
    note::fold_all("note ");
    note::fold_all("sent ");

    motion::forget_all("place ");
}

/// What one program sent, the last one first.
type Sent<'a> = (&'a str, Vec<&'a Notification>);

/// What lies together: the program that sent something last comes first.
fn senders(notes: &[Notification]) -> Vec<Sent<'_>> {
    let mut senders: Vec<Sent> = Vec::new();

    for note in notes.iter().rev() {
        match senders.iter_mut().find(|(sender, _)| *sender == note.app_name() && !sender.is_empty()) {
            Some((_, notes)) => notes.push(note),
            None => senders.push((note.app_name(), vec![note])),
        }
    }

    senders
}

/// A card that can be thrown aside, at its place under the others.
fn card(name: &str, paper: Color, (top, bottom): (f32, f32), (body, height): (Rectangle, f32), ink: Color) -> Rectangle {
    let height = height + PAD * 2.0;
    let aside = grip::swiped(name, INSIDE);

    // one that is pulled out of its group is round on its own
    let free = (aside.abs() / 40.0).min(1.0);
    let (top, bottom) = (top + (OUTER - top) * free, bottom + (OUTER - bottom) * free);

    let (hovered, over) = (String::from(name), String::from(name));

    let card = ui::fill_width(height)
        .radius_top_left(top)
        .radius_top_right(top)
        .radius_bottom_left(bottom)
        .radius_bottom_right(bottom)
        .fill(ui::lit(name, paper, ink))
        .padding(PAD)
        .cursor(amane::Pointer)
        .name(name)
        .on_hover(move |inside| motion::set_hovered(&hovered, inside))
        .opacity((1.0 - aside.abs() / INSIDE).clamp(0.0, 1.0).sqrt())
        .translate(aside, 0.0)
        .child(body);

    grip::piece(Rectangle::new().width(INSIDE).height(height), name)
        .name(&format!("{name} place"))
        .on_hover(move |inside| motion::set_over(&over, inside))
        .child(card)
}

pub fn view(c: &Scheme, room: f32) -> Rectangle {
    // read so that "5 min" moves on
    let _now = Clock::read();

    let notifications = held::<Notifications>();
    let quiet = Settings::read().config.notifications.quiet;

    let paper = ui::surface::inner(c.surface_container_high);

    let mut blocks: Items = Vec::new();
    let mut tall = 0.0;

    // everything keeps its place under what is above it, and moves there when that changes
    let place = |name: &str, y: f32| motion::glide(format!("place {name}"), y, motion::STEADY).round();

    let inside = |lines, signed| Place { width: INSIDE - PAD * 2.0, lines, signed, large: false, paper };

    for (sender, notes) in senders(notifications.list()) {
        if tall > 0.0 {
            tall += APART;
        }

        if let [note] = notes[..] {
            let name = note_name(note.id());
            let body = note::contents(c, note, &name, &inside(3, true));

            let card = card(&name, paper, (OUTER, OUTER), body, c.on_surface);
            let height = ui::height_of(&card);

            blocks.push(Box::new(ui::below(place(&name, tall), card)));

            tall += height;

            continue;
        }

        let key = format!("sent {sender}");

        let mut group: Items = Vec::new();
        let mut height = 0.0;

        if note::is_open(&key) {
            let line = note::heading(c, &notes, &key, &key, &inside(1, true));

            let over = key.clone();

            let line = ui::fill_width(note::HEADING + 20.0)
                .radius_top_left(OUTER)
                .radius_top_right(OUTER)
                .radius_bottom_left(INNER)
                .radius_bottom_right(INNER)
                .fill(paper)
                .padding(amane::Padding { top: 10.0, right: PAD, bottom: 10.0, left: PAD })
                .on_hover(move |inside| motion::set_over(&over, inside))
                .child(line);

            group.push(Box::new(line));

            height += note::HEADING + 20.0;

            for (index, note) in notes.iter().enumerate() {
                let name = note_name(note.id());
                let last = index + 1 == notes.len();

                let body = note::contents(c, note, &name, &inside(3, false));

                let card = card(&name, paper, (INNER, if last { OUTER } else { INNER }), body, c.on_surface);

                height += CLOSE_BY;

                let own = ui::height_of(&card);

                group.push(Box::new(ui::below(place(&name, height), card)));

                height += own;
            }
        } else {
            let body = note::pile(c, &notes, &key, &key, &inside(1, true));
            let card = card(&key, paper, (OUTER, OUTER), body, c.on_surface);

            height = ui::height_of(&card);

            group.push(Box::new(card));
        }

        // it folds and unfolds under its own edge
        let now = motion::glide(format!("place {key} height"), height, motion::STEADY).round();

        let group = Rectangle::new().width(INSIDE).height(now).child(Stack::new(group).width(INSIDE).height(height));
        let group = if (now - height).abs() > 0.5 { group.radius(OUTER).clip() } else { group };

        blocks.push(Box::new(ui::below(place(&key, tall), group)));

        tall += height;
    }

    if tall > 0.0 {
        tall += APART;
    }

    let empty = blocks.is_empty();

    // the row of buttons under the list
    let around = super::inset() * 2.0 + 40.0 + 10.0;

    let height = (around + if empty { 148.0 } else { tall }).min(room);

    let list: Box<dyn Widget> = if empty {
        Box::new(ui::empty(
            c,
            if quiet { icons::NOTIFICATIONS_OFF } else { icons::NOTIFICATIONS },
            t("No notifications", "Уведомлений нет"),
            if notifications.running() { "" } else { t("Handled by another program", "Их показывает другая программа") },
        ))
    } else {
        Box::new(ui::scroll(c, "notifications", (INSIDE, height - around), 0.0, Stack::new(blocks).width(INSIDE).height(tall)))
    };

    let toggle = ui::icon_toggle(c, "notifications quiet", icons::DO_NOT_DISTURB_ON, 40.0, quiet, || {
        Settings::change(|config| config.notifications.quiet = !config.notifications.quiet);
    });

    let clear: Box<dyn Widget> = if empty {
        Box::new(ui::space(1.0, 40.0))
    } else {
        Box::new(ui::button(c, "notifications clear", None, t("Clear all", "Очистить"), Look::Tonal, Notifications::clear))
    };

    let list = Rectangle::new().width(Parent).height(Parent).child(Column::new(vec![list]).width(Parent).height(Parent));

    let footer = Row::new(vec![Box::new(toggle), clear]).width(Parent).justify(amane::SpaceBetween).align(Center);

    grip::ground(ui::sheet(c, INSIDE + super::inset() * 2.0, height, super::inset()), let_go)
        .clip()
        .child(Column::new(vec![Box::new(list), Box::new(footer)]).gap(10.0).width(Parent).height(Parent))
}

fn note_name(id: u32) -> String {
    format!("note {id}")
}

fn let_go(release: Release) {
    let number = |name: &str| name.strip_prefix("note ").and_then(|id| id.parse::<u32>().ok());

    match release {
        Release::Click { button, id: name, .. } => {
            // only the left button takes hold of a card, the others go by where the pointer is
            let name = if name.is_empty() { ui::motion::hovered() } else { name };

            if let Some(sender) = name.strip_prefix("sent ") {
                match button {
                    amane::Button::Left => note::unfold(&name),
                    _ => note::sent_by(sender).into_iter().for_each(Notifications::dismiss),
                }

                return;
            }

            match (button, number(&name)) {
                (amane::Button::Left, Some(id)) => {
                    Notifications::click(id);
                    Panels::close();
                }
                (_, Some(id)) => Notifications::dismiss(id),
                _ => {}
            }
        }
        Release::Drop { id: name, from, at, speed, .. } => {
            if let Some(id) = number(&name) {
                grip::threw(&name, at.x - from.x, speed, INSIDE, move || Notifications::dismiss(id));
            } else if let Some(sender) = name.strip_prefix("sent ") {
                let ids = note::sent_by(sender);

                grip::threw(&name, at.x - from.x, speed, INSIDE, move || ids.into_iter().for_each(Notifications::dismiss));
            }
        }
    }
}
