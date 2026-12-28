//! Every notification that has not been dismissed.

use std::time::SystemTime;

use amane::{
    Center, Column, Image, Notification, Notifications, Parent, Rectangle, Row, ScrollArea, Service, Start, Urgency,
    Widget, children,
};

use crate::config::Settings;
use crate::i18n::t;
use crate::services::app_icon;
use crate::services::clock::Clock;
use crate::services::web;
use crate::state::Panels;
use crate::theme::{Scheme, alpha};
use crate::ui::grip::{self, Release};
use crate::ui::motion::{STEADY, glide};
use crate::ui::{self, BODY, Items, Look, SMALL, icons, strong, text};

const WIDTH: f32 = 420.0;
const PADDING: f32 = 16.0;
const INSIDE: f32 = WIDTH - PADDING * 2.0;

/// The text of a notification without its markup.
pub fn plain(body: &str) -> String {
    let mut text = String::with_capacity(body.len());
    let mut rest = body;

    while let Some(at) = rest.find('<') {
        text.push_str(&rest[..at]);

        let after = &rest[at + 1..];

        // "a < b" is not a tag, tags start with a letter or a slash
        let is_tag = after.starts_with(|letter: char| letter.is_ascii_alphabetic() || letter == '/');

        match after.find('>') {
            Some(end) if is_tag => rest = &after[end + 1..],
            _ => {
                text.push('<');

                rest = after;
            }
        }
    }

    text.push_str(rest);

    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// A title without what cannot be seen at its start and end: terminals and scripts like to put
/// marks there from fonts that nobody else has.
pub fn title(text: &str) -> String {
    let blank = |letter: char| {
        letter.is_whitespace()
            || letter.is_control()
            || matches!(letter,
                '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}'
                | '\u{e000}'..='\u{f8ff}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{f0000}'..='\u{10ffff}')
    };

    String::from(text.trim_matches(blank))
}

fn ago(received: SystemTime) -> String {
    let minutes = received.elapsed().map_or(0, |time| time.as_secs() / 60);

    match minutes {
        0 => String::from(t("now", "сейчас")),
        1..60 => format!("{minutes} {}", t("min", "мин")),
        60..1440 => format!("{} {}", minutes / 60, t("h", "ч")),
        _ => format!("{} {}", minutes / 1440, t("d", "дн")),
    }
}

/// The contents of one notification and how tall they are at this width.
pub fn contents(c: &Scheme, note: &Notification, width: f32, place: &str, lines: usize) -> (Column, f32) {
    const PICTURE: f32 = 40.0;

    let apps = amane::Apps::read();

    let path = |name: &str| {
        let path = web::decode(name.strip_prefix("file://").unwrap_or(name));

        path.starts_with('/').then(|| std::path::PathBuf::from(path))
    };

    let urgent = note.urgency() == Urgency::Critical;

    // many programs send their own icon as the picture, so it is not cut to a rounder shape
    let picture: Rectangle = if let Some(path) = path(note.image()) {
        Rectangle::new().width(PICTURE).height(PICTURE).radius(6.0).border(1.0, alpha(c.outline_variant, 0.6)).fill(Image::cover(path).thumbnail(96, 96))
    } else if let Some(path) = path(note.icon()).or_else(|| app_icon(&apps, note.icon())).or_else(|| app_icon(&apps, note.app_name())) {
        Rectangle::new().width(PICTURE).height(PICTURE).fill(Image::contain(path).thumbnail(96, 96))
    } else {
        let (fill, ink, symbol) = if urgent {
            (c.error_container, c.on_error_container, icons::ERROR)
        } else {
            (c.secondary_container, c.on_secondary_container, icons::NOTIFICATIONS)
        };

        Rectangle::new().width(PICTURE).height(PICTURE).radius(12.0).fill(fill).align_child(Center, Center).child(ui::icon(symbol, 22.0, ink))
    };

    let inside = width - PICTURE - 14.0;

    let when = text(ago(note.received()), SMALL, c.on_surface_variant);

    let heading = Row::new(children![
        strong(title(note.summary()), BODY, if urgent { c.error } else { c.on_surface }).elide(),
        when,
    ])
    .gap(10.0)
    .align(Center)
    .width(Parent);

    let mut height = 20.0;

    let mut words: Items = vec![Box::new(heading)];

    let body = plain(note.body());

    if !body.trim().is_empty() {
        let paragraph = text(body.trim(), SMALL, c.on_surface_variant).wrap();

        let one = ui::height_of(&text("x", SMALL, c.on_surface));

        let tall = paragraph.height_in(inside).min(one * lines as f32);

        height += tall + 3.0;

        words.push(Box::new(ui::fill_width(tall).child(paragraph.max_lines(lines).elide())));
    }

    // a title alone sits in the middle of its picture
    let tall = height.max(PICTURE);

    let words = Rectangle::new().width(inside).height(tall).align_child(Start, Center).child(
        Rectangle::new().width(inside).height(height).child(Column::new(words).gap(3.0).width(Parent)),
    );

    let mut column: Items = vec![Box::new(Row::new(children![picture, words]).gap(14.0))];

    let mut total = tall;

    let actions: Vec<_> = note.actions().iter().filter(|action| action.key() != "default" && !action.label().is_empty()).collect();

    if !actions.is_empty() {
        const TALL: f32 = 36.0;

        // they share the width under the text, joined like any other group of choices
        let count = actions.len().min(3);
        let each = ((inside - 3.0 * (count - 1) as f32) / count as f32).floor();

        let mut row: Items = Vec::new();

        for (index, action) in actions.into_iter().take(3).enumerate() {
            let (id, key) = (note.id(), String::from(action.key()));
            let name = format!("{place} {id} {key}");

            let (fill, ink) = Look::Tonal.colors(c);

            let button = Rectangle::new()
                .width(each)
                .height(TALL)
                .fill(ui::lit(&name, fill, ink))
                .padding(amane::Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 })
                .align_child(Center, Center);

            let label = strong(action.label(), SMALL + 1.0, ink);

            // one that is cut off takes the whole width, and would not be in the middle
            let button = button.child(if ui::width_of(&label) > each - 20.0 { label.elide() } else { label });

            let inner = ui::squeezed(&name, 6.0, 12.0);

            row.push(Box::new(ui::tap(
                ui::joined(button, (index == 0, index + 1 == count), 12.0, inner),
                &name,
                move || Notifications::invoke(id, &key),
            )));
        }

        column.push(Box::new(Row::new(children![ui::space(PICTURE + 14.0, 1.0), Row::new(row).gap(3.0)])));

        total += TALL + 10.0;
    }

    (Column::new(column).gap(10.0), total)
}

const PAD: f32 = 14.0;

pub fn view(c: &Scheme, room: f32) -> Rectangle {
    // read so that "5 min" moves on
    let _now = Clock::read();

    let notifications = Notifications::read();
    let quiet = Settings::read().config.notifications.quiet;

    let mut blocks: Items = Vec::new();
    let mut tall = 0.0;

    // what one program sent lies together, the program that sent something last comes first
    let mut senders: Vec<(&str, Vec<&Notification>)> = Vec::new();

    for note in notifications.list().iter().rev() {
        match senders.iter_mut().find(|(sender, _)| *sender == note.app_name() && !sender.is_empty()) {
            Some((_, notes)) => notes.push(note),
            None => senders.push((note.app_name(), vec![note])),
        }
    }

    for (_, notes) in senders {
        let count = notes.len();

        for (index, note) in notes.into_iter().enumerate() {
            let name = note_name(note.id());

            let (body, height) = contents(c, note, INSIDE - PAD * 2.0, "panel", 4);

            let height = height + PAD * 2.0;

            let aside = grip::swiped(&name, INSIDE);

            let hovered = name.clone();

            let (first, last) = (index == 0, index + 1 == count);

            // a card that is pulled out of its group rounds off on its own
            let free = (aside.abs() / 40.0).min(1.0);
            let (top, bottom) = (if first { 16.0 } else { 4.0 + 12.0 * free }, if last { 16.0 } else { 4.0 + 12.0 * free });

            let card = ui::fill_width(height)
                .radius_top_left(top)
                .radius_top_right(top)
                .radius_bottom_left(bottom)
                .radius_bottom_right(bottom)
                .fill(ui::lit(&name, ui::surface::inner(c.surface_container_high), c.on_surface))
                .padding(PAD)
                .cursor(amane::Pointer)
                .on_hover(move |inside| ui::motion::set_hovered(&hovered, inside))
                .opacity((1.0 - aside.abs() / INSIDE).clamp(0.0, 1.0).sqrt())
                .translate(aside, 0.0)
                .child(body);

            blocks.push(Box::new(grip::piece(ui::fill_width(height), &name).child(card)));

            let gap = if last { BETWEEN } else { ui::ROW_GAP };

            blocks.push(Box::new(ui::space(1.0, gap)));

            tall += height + gap;
        }
    }

    let empty = blocks.is_empty();

    let list: Box<dyn Widget> = if empty {
        Box::new(ui::empty(
            c,
            if quiet { icons::NOTIFICATIONS_OFF } else { icons::NOTIFICATIONS },
            t("No notifications", "Уведомлений нет"),
            if notifications.running() { "" } else { t("Handled by another program", "Их показывает другая программа") },
        ))
    } else {
        Box::new(ScrollArea::new("notifications", Column::new(blocks).width(Parent)))
    };

    let toggle = ui::icon_toggle(c, "notifications quiet", icons::DO_NOT_DISTURB_ON, 40.0, quiet, || {
        Settings::change(|config| config.notifications.quiet = !config.notifications.quiet);
    });

    let clear: Box<dyn Widget> = if empty {
        Box::new(ui::space(1.0, 40.0))
    } else {
        Box::new(ui::button(c, "notifications clear", None, t("Clear all", "Очистить"), Look::Tonal, Notifications::clear))
    };

    let height = (PADDING * 2.0 + 40.0 + 10.0 + if empty { 148.0 } else { tall }).min(room);

    let height = glide("notifications height", height, STEADY);

    let list = Rectangle::new().width(Parent).height(Parent).child(Column::new(vec![list]).width(Parent).height(Parent));

    let footer = Row::new(vec![Box::new(toggle), clear]).width(Parent).justify(amane::SpaceBetween).align(Center);

    grip::ground(ui::sheet(c, WIDTH, height, PADDING), let_go)
        .clip()
        .child(Column::new(vec![Box::new(list), Box::new(footer)]).gap(10.0).width(Parent).height(Parent))
}

/// Between what different programs sent.
const BETWEEN: f32 = 8.0;

fn note_name(id: u32) -> String {
    format!("note {id}")
}

fn let_go(release: Release) {
    let number = |name: &str| name.strip_prefix("note ").and_then(|id| id.parse::<u32>().ok());

    match release {
        Release::Click { button, id: name, .. } => {
            // only the left button takes hold of a card, the others go by where the pointer is
            let name = if name.is_empty() { ui::motion::hovered() } else { name };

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
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{plain, title};

    #[test]
    fn titles_start_with_something_visible() {
        assert_eq!(title("\u{f489} \u{200b}\u{279c} new_bog_telegram "), "\u{279c} new_bog_telegram");
        assert_eq!(title("Привет"), "Привет");
    }

    #[test]
    fn markup_goes_and_text_stays() {
        assert_eq!(plain("<b>Hi</b> <a href=\"x\">there</a> &amp; 1 < 2"), "Hi there & 1 < 2");
        assert_eq!(plain("&amp;lt;"), "&lt;");
        assert_eq!(plain("я <3 тебя"), "я <3 тебя");
    }
}
