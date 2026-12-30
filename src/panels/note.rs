//! What is on the card of a notification: who sent it and when, what it says, and what can be done
//! about it. The layout is the one of Android, so everything hangs on one line beside the sender.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use amane::{
    Apps, Center, Color, Image, Notification, Notifications, Parent, Rectangle, Row, Stack, Start, Urgency, Widget,
    children,
};

use crate::i18n::t;
use crate::picture;
use crate::services::held::held;
use crate::services::{app_icon, app_name, menu_icon, web};
use crate::theme::{Scheme, alpha};
use crate::ui::motion::{self, QUICK, STEADY, glide};
use crate::ui::{self, BODY, Items, Look, SMALL, icon, icons, strong, text, tint};

/// Around what is on a card.
pub const PAD: f32 = 16.0;

/// The picture of the sender, and the room between it and the words.
const FACE: f32 = 40.0;
const BESIDE: f32 = 12.0;

/// How round what lies on a card is.
const ROUND: f32 = 12.0;

/// The line with the sender and the time, and the one with the title.
const LINE: f32 = 20.0;

const BUTTON: f32 = 36.0;

/// As much of a text as a card ever shows.
const LONG: usize = 16;

thread_local! {
    /// The notifications and the senders that were unfolded.
    static OPEN: RefCell<HashSet<String>> = RefCell::default();
    static SIZES: RefCell<HashMap<PathBuf, Option<(u32, u32)>>> = RefCell::default();
}

pub fn is_open(name: &str) -> bool {
    OPEN.with_borrow(|open| open.contains(name))
}

pub fn unfold(name: &str) {
    OPEN.with_borrow_mut(|open| {
        if !open.remove(name) {
            open.insert(String::from(name));
        }
    });
}

/// Folds everything whose name starts like this.
pub fn fold_all(start: &str) {
    OPEN.with_borrow_mut(|open| open.retain(|name| !name.starts_with(start)));
}

/// How a notification is shown where it is.
pub struct Place {
    /// The width inside the card.
    pub width: f32,
    /// How many lines of the text are there before it is unfolded.
    pub lines: usize,
    /// Whether the card has to say who sent it. In a group that stands above.
    pub signed: bool,
    /// A photo or a screenshot is large right away, and not only once the card is unfolded.
    pub large: bool,
    /// The colour of the card.
    pub paper: Color,
}

/// The contents of one card and how tall they are.
pub fn contents(c: &Scheme, note: &Notification, name: &str, place: &Place) -> (Rectangle, f32) {
    let left = FACE + BESIDE;
    let inside = place.width - left;
    let open = is_open(name);

    let photo = photo(note);

    // how large the photo is, from a small one at the side to the whole width
    let grown = if photo.is_some() { glide(format!("{name} photo"), if open || place.large { 1.0 } else { 0.0 }, STEADY) } else { 0.0 };
    let beside = if photo.is_some() && !place.large { 68.0 * (1.0 - grown) } else { 0.0 };

    let words = plain(note.body());
    let words = words.trim();

    let paragraph = |lines| text(words, SMALL, c.on_surface_variant).wrap().max_lines(lines).elide();

    let (few, all) = if words.is_empty() {
        (0.0, 0.0)
    } else {
        (paragraph(place.lines).height_in(inside - beside).ceil(), paragraph(LONG).height_in(inside - beside).ceil())
    };

    let folds = all > few || (photo.is_some() && !place.large);

    let mut parts: Items = vec![Box::new(face(c, note, place))];
    let mut put = |x: f32, y: f32, part: Rectangle| parts.push(Box::new(ui::at(x, y, part)));

    let (tools, taken) = tools(c, note, name, folds.then_some((name, None)));

    let when = ago(note.received());
    let title = title(note.summary());

    let title = strong(if title.is_empty() { sender(note) } else { title }, BODY, c.on_surface).elide();

    let mut y;

    if place.signed {
        put(left, 0.0, signature(c, &sender(note), &when, inside - taken));
        put(left, LINE, line(inside - beside, title));

        y = LINE * 2.0;
    } else {
        // the time follows the title, as there is no line above
        let when = text(when, SMALL, c.on_surface_variant);
        let wide = ui::width_of(&when);
        let room = inside - taken - if wide > 0.0 { wide + 10.0 } else { 0.0 };

        put(left, 0.0, line(room, title));

        if wide > 0.0 {
            put(left + room + 10.0, 0.0, line(wide, when));
        }

        y = LINE;
    }

    put(place.width - taken, 0.0, tools);

    if all > 0.0 {
        let tall = glide(format!("{name} text"), if open { all } else { few }, STEADY);

        // while it folds, the lines that go are still there
        let lines = if tall > few + 0.5 { LONG } else { place.lines };

        let shown = Rectangle::new().width(inside - beside).height(tall).child(paragraph(lines));

        put(left, y + 2.0, if tall < all - 0.5 { shown.clip() } else { shown });

        y += tall + 2.0;
    }

    if let Some((path, (wide, high))) = photo {
        if beside > 0.0 {
            let small = Rectangle::new().width(56.0).height(40.0).radius(10.0).fill(Image::cover(&path).thumbnail(160, 120));

            put(place.width - 56.0, LINE + 4.0, small.opacity(1.0 - grown));

            y = y.max(LINE + 44.0);
        }

        if grown > 0.0 {
            let whole = (place.width * high as f32 / wide as f32).clamp(96.0, 210.0).round();
            let tall = whole * grown;

            let large = Rectangle::new().width(place.width).height(tall).radius(ROUND).fill(Image::cover(&path).thumbnail(800, 480));

            y = y.max(FACE);

            put(0.0, y + 12.0 * grown, large.opacity(grown));

            y += tall + 12.0 * grown;
        }
    }

    // a card with little on it is still as tall as the picture beside the words
    y = y.max(FACE);

    if let Some(buttons) = buttons(c, note, name, place.width) {
        put(0.0, y + 12.0, buttons);

        y += BUTTON + 12.0;
    }

    (Rectangle::new().width(place.width).height(y).child(Stack::new(parts).width(place.width).height(y)), y)
}

/// Everything one program sent, as one card with a line for each of the last ones.
pub fn pile(c: &Scheme, notes: &[&Notification], name: &str, key: &str, place: &Place) -> (Rectangle, f32) {
    const LINES: usize = 3;

    let left = FACE + BESIDE;
    let inside = place.width - left;

    let newest = notes[0];

    let (tools, taken) = tools(c, newest, name, Some((key, Some(notes.len()))));

    let mut parts: Items = vec![
        Box::new(face(c, newest, place)),
        Box::new(ui::at(left, 0.0, signature(c, &sender(newest), &ago(newest.received()), inside - taken))),
        Box::new(ui::at(place.width - taken, 0.0, tools)),
    ];

    let mut y = LINE;

    for note in notes.iter().take(LINES) {
        let heading = strong(title(note.summary()), SMALL, c.on_surface);
        let words = plain(note.body()).split_whitespace().collect::<Vec<_>>().join(" ");

        let wide = ui::width_of(&heading);

        // a title that takes it all leaves no room for the text
        let row = if wide > inside * 0.7 {
            Row::new(children![heading.elide()])
        } else {
            Row::new(children![heading, text(words, SMALL, c.on_surface_variant).elide()]).gap(8.0)
        };

        parts.push(Box::new(ui::at(left, y, Rectangle::new().width(inside).height(LINE).align_child(Start, Center).child(row.align(Center).width(Parent)))));

        y += LINE;
    }

    let tall = y.max(FACE);

    (Rectangle::new().width(place.width).height(tall).child(Stack::new(parts).width(place.width).height(tall)), tall)
}

/// How tall the line over an unfolded group is.
pub const HEADING: f32 = 26.0;

/// The line over what one program sent, once it is unfolded.
pub fn heading(c: &Scheme, notes: &[&Notification], name: &str, key: &str, place: &Place) -> Rectangle {
    let (tools, taken) = tools(c, notes[0], name, Some((key, Some(notes.len()))));

    let parts: Items = vec![
        Box::new(ui::boxed(FACE, HEADING, sign(c, notes[0], HEADING))),
        Box::new(ui::at(
            FACE + BESIDE,
            0.0,
            Rectangle::new()
                .width(place.width - FACE - BESIDE - taken)
                .height(HEADING)
                .align_child(Start, Center)
                .child(strong(sender(notes[0]), SMALL, c.on_surface_variant).elide()),
        )),
        Box::new(ui::at(place.width - taken, (HEADING - LINE) / 2.0, tools)),
    ];

    Rectangle::new().width(place.width).height(HEADING).child(Stack::new(parts).width(place.width).height(HEADING))
}

fn line(width: f32, words: amane::Text) -> Rectangle {
    line_of(width, words)
}

fn line_of(width: f32, what: impl Widget + 'static) -> Rectangle {
    Rectangle::new().width(width.max(0.0)).height(LINE).align_child(Start, Center).child(what)
}

/// What lies on a card and stays lighter than it, also while the pointer lights the card up.
fn raised(c: &Scheme) -> Color {
    alpha(c.on_surface, 0.14)
}

/// Who sent it, and how long ago unless that was just now.
fn signature(c: &Scheme, name: &str, when: &str, room: f32) -> Rectangle {
    const APART: f32 = 8.0;

    let name = strong(name, SMALL, c.on_surface_variant);

    if when.is_empty() {
        return line(room, name.elide());
    }

    let when = text(when, SMALL, c.on_surface_variant);

    // the name gives way, the time stays
    let wide = (ui::width_of(&name) + 1.0).min(room - ui::width_of(&when) - APART);

    line_of(room, Row::new(children![line(wide, name.elide()), when]).gap(APART).align(Center))
}

/// What is at the right end of the first line, and how wide it is: a cross while the pointer is on
/// the card, and the arrow that unfolds it, with a number for a group.
fn tools(c: &Scheme, note: &Notification, name: &str, folds: Option<(&str, Option<usize>)>) -> (Rectangle, f32) {
    const TALL: f32 = 24.0;

    let here = glide(format!("{name} cross"), if motion::is_over(name) { 1.0 } else { 0.0 }, QUICK);

    let mut row: Items = Vec::new();
    let mut wide = 0.0;

    if here > 0.01 {
        let id = format!("{name} close");

        let ids: Vec<u32> = match folds {
            Some((_, Some(_))) => sent_by(note.app_name()),
            _ => vec![note.id()],
        };

        let cross = Rectangle::new()
            .width(TALL)
            .height(TALL)
            .radius(TALL / 2.0)
            .fill(ui::lit(&id, Color::TRANSPARENT, c.on_surface))
            .align_child(Center, Center)
            .child(icon(icons::CLOSE, 16.0, c.on_surface_variant));

        let cross = ui::tap(cross, &id, move || ids.iter().for_each(|id| Notifications::dismiss(*id)));

        row.push(Box::new(Rectangle::new().width(TALL * here).height(TALL).opacity(here).child(cross)));

        wide += TALL * here;
    }

    if let Some((key, count)) = folds {
        let id = format!("{name} fold");
        let turned = glide(format!("{key} arrow"), if is_open(key) { 180.0 } else { 0.0 }, STEADY);

        let arrow = Rectangle::new().width(18.0).height(18.0).align_child(Center, Center).rotate(turned).child(icon(icons::EXPAND_MORE, 18.0, c.on_surface));

        let (inner, width): (Box<dyn Widget>, f32) = match count {
            Some(count) => {
                let number = strong(count.to_string(), SMALL, c.on_surface);
                let width = ui::width_of(&number) + 18.0 + 2.0 + 16.0;

                (Box::new(Row::new(children![number, arrow]).gap(2.0).align(Center)), width)
            }
            None => (Box::new(arrow), 30.0),
        };

        let pill = Rectangle::new()
            .width(width)
            .height(TALL)
            .radius(ui::squeezed(&id, TALL / 2.0, 7.0))
            .fill(ui::lit(&id, raised(c), c.on_surface))
            .align_child(Center, Center);

        let key = String::from(key);

        let gap = 4.0 * here;

        row.push(Box::new(ui::space(gap, 1.0)));
        row.push(Box::new(ui::tap(pill.child(Row::new(vec![inner]).align(Center)), &id, move || unfold(&key))));

        wide += gap + width;
    }

    // a little taller than the line it is on, which stays where it is
    let row = Rectangle::new().width(wide).height(TALL).translate(0.0, (LINE - TALL) / 2.0).child(Row::new(row).align(Center));

    (Rectangle::new().width(wide).height(LINE).child(row), wide)
}

/// The numbers of everything a program sent.
pub fn sent_by(name: &str) -> Vec<u32> {
    held::<Notifications>().list().iter().filter(|note| note.app_name() == name).map(Notification::id).collect()
}

/// The buttons under everything else, from one side of the card to the other like a picture: one
/// piece with lines between them. A single one is only as wide as what is on it.
fn buttons(c: &Scheme, note: &Notification, name: &str, width: f32) -> Option<Rectangle> {
    const GAP: f32 = 2.0;
    const SIDE: f32 = 16.0;

    let actions: Vec<_> =
        note.actions().iter().filter(|action| action.key() != "default" && !action.label().trim().is_empty()).take(3).collect();

    if actions.is_empty() {
        return None;
    }

    let (fill, ink) = Look::Tonal.colors(c);

    let label = |words: &str| strong(words.trim(), SMALL, ink);

    let wanted: Vec<f32> = actions.iter().map(|action| ui::width_of(&label(action.label())) + SIDE * 2.0).collect();
    let given = shared_out(&wanted, width - GAP * (actions.len() - 1) as f32);

    let last = actions.len() - 1;

    let mut row: Items = Vec::new();

    for (index, (action, (wanted, given))) in actions.into_iter().zip(wanted.into_iter().zip(given)).enumerate() {
        let (id, key) = (note.id(), String::from(action.key()));
        let name = format!("{name} {key}");

        let button = Rectangle::new()
            .width(given)
            .height(BUTTON)
            .fill(ui::lit(&name, fill, ink))
            .padding(amane::Padding { top: 0.0, right: SIDE - 1.0, bottom: 0.0, left: SIDE - 1.0 })
            .align_child(Center, Center);

        let button = ui::joined(button, (index == 0, index == last), ui::squeezed(&name, ROUND, 8.0), ui::squeezed(&name, ui::INNER, 4.0));

        let words = label(action.label());

        // one that is cut off takes the whole width, and would not be in the middle
        let button = button.child(if wanted > given { words.elide() } else { words });

        row.push(Box::new(ui::tap(button, &name, move || Notifications::invoke(id, &key))));
    }

    Some(Rectangle::new().width(width).height(BUTTON).child(Row::new(row).gap(GAP)))
}

/// How wide each button gets: what is left over goes to all of them alike, and where there is too
/// little the widest ones give way first.
fn shared_out(wanted: &[f32], room: f32) -> Vec<f32> {
    if let [one] = wanted {
        return vec![one.min(room)];
    }

    let left = room - wanted.iter().sum::<f32>();

    if left >= 0.0 {
        let more = left / wanted.len() as f32;

        return wanted.iter().map(|wide| (wide + more).floor()).collect();
    }

    let mut most = room;

    while wanted.iter().map(|wide| wide.min(most)).sum::<f32>() > room {
        most -= 1.0;
    }

    wanted.iter().map(|wide| wide.min(most)).collect()
}

/// The picture at the left: a person with the program in the corner, or the program alone.
fn face(c: &Scheme, note: &Notification, place: &Place) -> Rectangle {
    const BADGE: f32 = 20.0;

    let Some(path) = portrait(note) else {
        return sign(c, note, FACE);
    };

    let round = Rectangle::new().width(FACE).height(FACE).radius(FACE / 2.0).fill(Image::cover(path).thumbnail(96, 96));

    if !place.signed || program(note).is_none() {
        return round;
    }

    // cut out of the picture by a ring in the colour of the card
    let badge = Rectangle::new()
        .width(BADGE)
        .height(BADGE)
        .radius(ui::tile_corner(BADGE - 4.0) + 2.0)
        .fill(place.paper)
        .align_child(Center, Center)
        .child(sign(c, note, BADGE - 4.0));

    let badge = ui::at(FACE - BADGE + 4.0, FACE - BADGE + 4.0, badge);

    Rectangle::new().width(FACE).height(FACE).child(Stack::new(children![round, badge]).width(FACE).height(FACE))
}

/// The program that sent it, as a tile like everywhere else.
fn sign(c: &Scheme, note: &Notification, size: f32) -> Rectangle {
    let corner = ui::tile_corner(size);

    let urgent = note.urgency() == Urgency::Critical;

    match program(note) {
        Some(path) if !urgent => tint::tile(c, &path, size, corner, 0.0),
        _ => {
            let (fill, ink) = if urgent { (c.error, c.on_error) } else { (c.secondary_container, c.on_secondary_container) };

            let tile = Rectangle::new().width(size).height(size).radius(corner).fill(fill);

            tile.align_child(Center, Center).child(icon(symbol(note, urgent), (size * 0.55).round(), ink))
        }
    }
}

/// The icon file of the program that sent it.
fn program(note: &Notification) -> Option<PathBuf> {
    let names = [note.icon(), note.image()];

    if let Some(path) = names.into_iter().filter_map(file).find(|path| is_icon(path)) {
        return Some(path);
    }

    let apps = held::<Apps>();
    let all = || names.into_iter().chain([note.app_name()]);

    if let Some(path) = all().find_map(|name| menu_icon(&apps, name)) {
        return Some(path);
    }

    // for what a system says there is a symbol, and the picture an icon theme has for it looks foreign
    if names.into_iter().any(|name| known(name).is_some()) {
        return None;
    }

    all().find_map(|name| app_icon(&apps, name))
}

/// The picture of who wrote it, or the cover of what is playing.
fn portrait(note: &Notification) -> Option<PathBuf> {
    [note.image(), note.icon()].into_iter().filter_map(file).find(|path| !is_icon(path) && !is_wide(path))
}

/// A photo or a screenshot, which says more when it is large.
fn photo(note: &Notification) -> Option<(PathBuf, (u32, u32))> {
    let path = [note.image(), note.icon()].into_iter().filter_map(file).find(|path| is_wide(path))?;
    let size = size(&path)?;

    Some((path, size))
}

fn is_wide(path: &Path) -> bool {
    size(path).is_some_and(|(width, height)| width >= 200 && width * 4 >= height * 5)
}

/// Programs name their own icon in the same place where others put a picture.
fn is_icon(path: &Path) -> bool {
    path.starts_with("/usr") || path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("svg")) || path.iter().any(|part| part == "icons")
}

fn size(path: &Path) -> Option<(u32, u32)> {
    SIZES.with_borrow_mut(|sizes| {
        if sizes.len() > 256 {
            sizes.clear();
        }

        *sizes.entry(path.to_path_buf()).or_insert_with(|| picture::size(path))
    })
}

fn file(name: &str) -> Option<PathBuf> {
    let path = web::decode(name.strip_prefix("file://").unwrap_or(name));

    path.starts_with('/').then(|| PathBuf::from(path))
}

/// The symbol for a sender without an icon, from the names that programs commonly give.
fn symbol(note: &Notification, urgent: bool) -> &str {
    // libnotify gives the name as if it were a picture
    let known = [note.icon(), note.image()].into_iter().find_map(known);

    known.unwrap_or(if urgent { icons::ERROR } else { icons::NOTIFICATIONS })
}

fn known(name: &str) -> Option<&str> {
    const KNOWN: [(&str, &str); 16] = [
        ("wireless", icons::WIFI),
        ("wifi", icons::WIFI),
        ("network", icons::LAN),
        ("bluetooth", icons::BLUETOOTH),
        ("battery", icons::BATTERY_FULL),
        ("volume", icons::VOLUME_UP),
        ("audio", icons::VOLUME_UP),
        ("brightness", icons::BRIGHTNESS_6),
        ("drive", icons::HARD_DRIVE),
        ("media-removable", icons::HARD_DRIVE),
        ("update", icons::UPDATE),
        ("password", icons::KEY),
        ("calendar", icons::EVENT),
        ("alarm", icons::TIMER),
        ("folder", icons::FOLDER),
        ("information", icons::INFO),
    ];

    // our own ones bring the symbol itself
    if name.chars().count() == 1 && name.starts_with(|letter| matches!(letter, '\u{e000}'..='\u{f8ff}')) {
        return Some(name);
    }

    // a picture may have such a word in its path
    let name = Some(name).filter(|name| !name.contains('/'))?;

    KNOWN.iter().find(|(part, _)| name.contains(part)).map(|(_, symbol)| *symbol)
}

/// What the sender is called. Some send their id instead of a name.
fn sender(note: &Notification) -> String {
    let sent = note.app_name().trim();

    if sent.is_empty() {
        return String::from(t("Notification", "Уведомление"));
    }

    let id = !sent.contains(' ') && (sent.contains('.') || sent.chars().all(|letter| !letter.is_uppercase()));

    match app_name(&held::<Apps>(), sent) {
        Some(name) if id => name,
        _ => String::from(sent),
    }
}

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

/// Nothing for what has only just come.
fn ago(received: SystemTime) -> String {
    let minutes = received.elapsed().map_or(0, |time| time.as_secs() / 60);

    match minutes {
        0 => String::new(),
        1..60 => format!("{minutes} {}", t("min", "мин")),
        60..1440 => format!("{} {}", minutes / 60, t("h", "ч")),
        _ => format!("{} {}", minutes / 1440, t("d", "дн")),
    }
}

#[cfg(test)]
mod tests {
    use super::{known, plain, title};
    use crate::ui::icons;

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

    #[test]
    fn senders_without_an_icon_get_a_symbol() {
        assert_eq!(known("network-wireless"), Some(icons::WIFI));
        assert_eq!(known(icons::TIMER), Some(icons::TIMER));
        assert_eq!(known("/home/me/folder/cat.png"), None);
        assert_eq!(known(""), None);
    }
}
