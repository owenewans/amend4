//! Every notification that has not been dismissed.

use std::time::SystemTime;

use amane::{
    Center, Column, Image, Notification, Notifications, Parent, Rectangle, Row, ScrollArea, Service, Urgency,
    Widget, children,
};

use crate::config::Settings;
use crate::i18n::t;
use crate::services::app_icon;
use crate::services::clock::Clock;
use crate::services::web;
use crate::state::Panels;
use crate::theme::Scheme;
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

    let picture: Rectangle = if let Some(path) = path(note.image()) {
        Rectangle::new().width(PICTURE).height(PICTURE).radius(12.0).fill(Image::cover(path).thumbnail(96, 96))
    } else if let Some(path) = path(note.icon()).or_else(|| app_icon(&apps, note.icon())).or_else(|| app_icon(&apps, note.app_name())) {
        Rectangle::new().width(PICTURE).height(PICTURE).radius(10.0).fill(Image::contain(path).thumbnail(96, 96))
    } else {
        let (fill, ink, symbol) = if urgent {
            (c.error_container, c.on_error_container, icons::ERROR)
        } else {
            (c.secondary_container, c.on_secondary_container, icons::NOTIFICATIONS)
        };

        let form = if urgent { ui::shapes::Form::Sunny(12) } else { ui::shapes::Form::Cookie(9) };

        ui::badge(symbol, form, PICTURE, fill, ink)
    };

    let inside = width - PICTURE - 14.0;

    let when = text(ago(note.received()), SMALL, c.on_surface_variant);

    let title = Row::new(children![
        strong(note.summary(), BODY, if urgent { c.error } else { c.on_surface }).elide(),
        when,
    ])
    .gap(10.0)
    .align(Center)
    .width(Parent);

    let mut height = 20.0;

    let mut words: Items = vec![Box::new(title)];

    let body = plain(note.body());

    if !body.trim().is_empty() {
        let paragraph = text(body.trim(), SMALL, c.on_surface_variant).wrap();

        let one = ui::height_of(&text("x", SMALL, c.on_surface));

        let tall = paragraph.height_in(inside).min(one * lines as f32);

        height += tall + 3.0;

        words.push(Box::new(ui::fill_width(tall).child(paragraph.max_lines(lines).elide())));
    }

    let mut column: Items = vec![Box::new(
        Row::new(children![picture, Rectangle::new().width(inside).height(height).child(Column::new(words).gap(3.0).width(Parent))])
            .gap(14.0),
    )];

    let mut total = height.max(PICTURE);

    let actions: Vec<_> = note.actions().iter().filter(|action| action.key() != "default" && !action.label().is_empty()).collect();

    if !actions.is_empty() {
        let mut row: Items = vec![Box::new(ui::space(PICTURE + 6.0, 1.0))];

        for action in actions.into_iter().take(3) {
            let (id, key) = (note.id(), String::from(action.key()));

            row.push(Box::new(ui::button(
                c,
                &format!("{place} {id} {key}"),
                None,
                action.label(),
                Look::Tonal,
                move || Notifications::invoke(id, &key),
            )));
        }

        column.push(Box::new(Row::new(row).gap(8.0)));

        total += ui::BUTTON + 8.0;
    }

    (Column::new(column).gap(8.0), total)
}

pub fn view(c: &Scheme, room: f32) -> Rectangle {
    // read so that "5 min" moves on
    let _now = Clock::read();

    let notifications = Notifications::read();
    let quiet = Settings::read().config.notifications.quiet;

    let mut rows: Vec<Rectangle> = Vec::new();
    let mut tall = 0.0;

    for note in notifications.list().iter().rev() {
        let id = note.id();
        let name = format!("note {id}");

        let (body, height) = contents(c, note, INSIDE - 28.0 - 40.0, "panel", 4);

        let dismiss =
            ui::icon_button(c, &format!("dismiss {id}"), icons::CLOSE, 32.0, Look::Plain, move || Notifications::dismiss(id));

        let row = Row::new(children![body, dismiss]).gap(8.0);

        rows.push(ui::tap(
            ui::fill_width(height + 28.0)
                .fill(ui::lit(&name, ui::surface::inner(c.surface_container_high), c.on_surface))
                .padding(14.0)
                .child(row),
            &name,
            move || {
                Notifications::click(id);
                Panels::close();
            },
        ));

        tall += height + 28.0 + ui::ROW_GAP;
    }

    let empty = rows.is_empty();

    let list: Box<dyn Widget> = if empty {
        Box::new(ui::empty(
            c,
            if quiet { icons::NOTIFICATIONS_OFF } else { icons::NOTIFICATIONS },
            t("No notifications", "Уведомлений нет"),
            if notifications.running() { "" } else { t("Handled by another program", "Их показывает другая программа") },
        ))
    } else {
        Box::new(ScrollArea::new("notifications", ui::rows(rows)))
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

    ui::sheet(c, WIDTH, height, PADDING)
        .clip()
        .child(Column::new(vec![Box::new(list), Box::new(footer)]).gap(10.0).width(Parent).height(Parent))
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn markup_goes_and_text_stays() {
        assert_eq!(plain("<b>Hi</b> <a href=\"x\">there</a> &amp; 1 < 2"), "Hi there & 1 < 2");
        assert_eq!(plain("&amp;lt;"), "&lt;");
        assert_eq!(plain("я <3 тебя"), "я <3 тебя");
    }
}
