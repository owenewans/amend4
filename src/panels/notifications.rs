//! Every notification that has not been dismissed.

use amane::{
    Center, Column, Notification, Notifications, Parent, Rectangle, Row, Stack, Urgency, Widget,
};

use crate::config::Settings;
use crate::i18n::t;
use crate::services::clock::Clock;
use crate::services::held::held;
use crate::state::Panels;
use crate::theme::{Scheme, mix};
use crate::ui::grip::{self, Release};
use crate::ui::{self, APART, Corners, Ends, INNER, Items, Look, ROW_GAP, corner, icons, motion};

use super::note::{self, PAD, Place, Tone};

const INSIDE: f32 = 392.0;
const FOOTER: f32 = 44.0;

/// Folds everything up again and forgets where the cards were.
pub fn reset() {
    note::fold_all("note ");
    note::fold_all("sent ");

    motion::forget_all("place ");

    // the signs turn into place again
    motion::forget_all("note ");
    motion::forget_all("sent ");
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
fn card(name: &str, tone: Tone, (top, bottom): (f32, f32), (body, height): (Rectangle, f32)) -> Rectangle {
    let height = height + PAD * 2.0;
    let aside = grip::swiped(name, INSIDE);

    // one that is pulled out of its group is round on its own
    let free = (aside.abs() / 40.0).min(1.0);
    let (top, bottom) = (top + (corner() - top) * free, bottom + (corner() - bottom) * free);

    let (hovered, over) = (String::from(name), String::from(name));

    let card = Corners(top, top, bottom, bottom)
        .on(ui::fill_width(height))
        .fill(ui::lit(name, ui::surface::inner(tone.paper), tone.ink))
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

    let mut blocks: Items = Vec::new();
    let mut tall = 0.0;

    // everything keeps its place under what is above it, and moves there when that changes
    let place = |name: &str, y: f32| motion::glide(format!("place {name}"), y, motion::STEADY).round();

    let inside = |lines, signed, tone| Place { width: INSIDE - PAD * 2.0, lines, signed, large: false, tone };

    let urgent = |note: &Notification| note.urgency() == Urgency::Critical;

    let senders = senders(notifications.list());

    // all of them are one piece, and one that is unfolded comes out of it
    let is_open = |sender: &str, notes: &[&Notification]| notes.len() > 1 && note::is_open(&format!("sent {sender}"));

    let open: Vec<bool> = senders.iter().map(|(sender, notes)| is_open(sender, notes)).collect();
    let parted = |index: usize| index == 0 || index == open.len() || open[index - 1] || open[index];

    for (index, (sender, notes)) in senders.into_iter().enumerate() {
        if index > 0 {
            tall += if parted(index) { APART } else { ROW_GAP };
        }

        let ends = |name: &str| ui::turned(&format!("place {name}"), (parted(index), parted(index + 1)));

        if let [note] = notes[..] {
            let name = note_name(note.id());
            let tone = Tone::of(c, &name, index == 0, urgent(note));
            let body = note::contents(note, &name, &inside(3, true, tone));

            let card = card(&name, tone, ends(&name), body);
            let height = ui::height_of(&card);

            blocks.push(Box::new(ui::below(place(&name, tall), card)));

            tall += height;

            continue;
        }

        let key = format!("sent {sender}");
        let tone = Tone::of(c, &key, index == 0, urgent(notes[0]));

        let mut group: Items = Vec::new();
        let mut height = 0.0;

        if note::is_open(&key) {
            let line = note::heading(&notes, &key, &key, &inside(1, true, tone));

            let over = key.clone();

            let line = Ends::ALL
                .below(0, 2)
                .on(ui::fill_width(note::HEADING + 20.0))
                .fill(ui::surface::inner(tone.paper))
                .padding(amane::Padding { top: 10.0, right: PAD, bottom: 10.0, left: PAD })
                .on_hover(move |inside| motion::set_over(&over, inside))
                .child(line);

            group.push(Box::new(line));

            height += note::HEADING + 20.0;

            for (index, note) in notes.iter().enumerate() {
                let name = note_name(note.id());
                let last = index + 1 == notes.len();

                let tone = Tone::of(c, &name, false, urgent(note));
                let body = note::contents(note, &name, &inside(3, false, tone));

                let card = card(&name, tone, (INNER, if last { corner() } else { INNER }), body);

                height += ROW_GAP;

                let own = ui::height_of(&card);

                group.push(Box::new(ui::below(place(&name, height), card)));

                height += own;
            }
        } else {
            let body = note::pile(&notes, &key, &key, &inside(1, true, tone));
            let card = card(&key, tone, ends(&key), body);

            height = ui::height_of(&card);

            group.push(Box::new(card));
        }

        // it folds and unfolds under its own edge
        let now = motion::glide(format!("place {key} height"), height, motion::STEADY).round();

        let group = Rectangle::new().width(INSIDE).height(now).child(Stack::new(group).width(INSIDE).height(height));
        let group = if (now - height).abs() > 0.5 { group.radius(corner()).clip() } else { group };

        blocks.push(Box::new(ui::below(place(&key, tall), group)));

        tall += height;
    }

    let empty = blocks.is_empty();

    // the row of buttons under the list
    let around = super::inset() * 2.0 + FOOTER + APART;

    let height = (around + if empty { 148.0 } else { tall }).min(room);

    let list: Box<dyn Widget> = if empty {
        Box::new(ui::empty(
            c,
            if quiet { icons::NOTIFICATIONS_OFF } else { icons::NOTIFICATIONS },
            t("No notifications", "Уведомлений нет"),
            if notifications.running() { "" } else { t("Handled by another program", "Их показывает другая программа") },
        ))
    } else {
        Box::new(ui::scroll::rounded(c, "notifications", (INSIDE, height - around), corner(), 0.0, Stack::new(blocks).width(INSIDE).height(tall)))
    };

    let list = Rectangle::new().width(Parent).height(Parent).child(Column::new(vec![list]).width(Parent).height(Parent));

    grip::ground("notifications ground", ui::sheet(c, INSIDE + super::inset() * 2.0, height, super::inset()), let_go)
        .clip()
        .child(Column::new(vec![Box::new(list), Box::new(footer(c, quiet, empty))]).gap(APART).width(Parent).height(Parent))
}

/// Silence, and beside it what clears the list. Without a list there is room to say what the first is.
fn footer(c: &Scheme, quiet: bool, empty: bool) -> Row {
    const QUIET: f32 = 72.0;

    let on = motion::glide("notifications quiet on", if quiet { 1.0 } else { 0.0 }, motion::QUICK);

    let fill = mix(c.surface_container_high, c.primary, on);
    let ink = mix(c.on_surface_variant, c.on_primary, on);

    let sign = if quiet { ui::icon(icons::DO_NOT_DISTURB_ON, 22.0, ink) } else { ui::line_icon(icons::DO_NOT_DISTURB_ON, 22.0, ink) };

    let mut words: Items = vec![Box::new(sign)];

    if empty {
        words.push(Box::new(ui::strong(t("Do not disturb", "Не беспокоить"), ui::BODY, ink)));
    }

    let width = if empty { INSIDE } else { QUIET };
    let ends = if empty { Ends::ALL } else { Ends::ALL.beside(0, 2) };

    let words = Row::new(words).gap(8.0).align(Center);

    let toggle = ui::piece("notifications quiet", (width, FOOTER), ends, (fill, ink), words, || {
        Settings::change(|config| config.notifications.quiet = !config.notifications.quiet);
    });

    let mut row: Items = vec![Box::new(toggle)];

    if !empty {
        let colors = Look::Tonal.colors(c);

        let label = ui::strong(t("Clear all", "Очистить"), ui::BODY, colors.1);

        let size = (INSIDE - QUIET - ROW_GAP, FOOTER);

        row.push(Box::new(ui::piece("notifications clear", size, Ends::ALL.beside(1, 2), colors, label, Notifications::clear)));
    }

    Row::new(row).gap(ROW_GAP)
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
