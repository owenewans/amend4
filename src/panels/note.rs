//! What is on the card of a notification: what it says and when, and what can be done about it. Who
//! sent it is the sign on the Material shape beside the words, and only said where that is unknown.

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
use crate::theme::{Scheme, alpha, mix};
use crate::ui::motion::{self, QUICK, STEADY, glide, glide_from};
use crate::ui::shapes::{self, Form};
use crate::ui::{self, Items, SMALL, icon, icons, strong, text, tint};

/// Around what is on a card.
pub const PAD: f32 = 14.0;

/// The picture of the sender, and the room between it and the words.
const FACE: f32 = 48.0;
const BESIDE: f32 = 14.0;

/// How round what lies on a card is.
const ROUND: f32 = 14.0;

/// The line with the title, and how large it and the words under it are.
const LINE: f32 = 22.0;
const HEAD: f32 = 16.0;
const WORDS: f32 = 14.0;

/// How wide a photo is before the card is unfolded. It is as tall as the picture on the other side.
const SMALL_PHOTO: f32 = 64.0;

const BUTTON: f32 = 40.0;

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

/// The colours of a card: the last one that came stands out in the colour of the theme, an urgent
/// one in the one for errors, and the others lie back.
#[derive(Clone, Copy)]
pub struct Tone {
    pub paper: Color,
    pub ink: Color,
    /// What matters less.
    soft: Color,
    /// The shape with the sign of the sender.
    sign: (Color, Color),
    /// The button that is meant the most, and the others.
    strong: (Color, Color),
    plain: (Color, Color),
}

impl Tone {
    pub fn of(c: &Scheme, name: &str, front: bool, urgent: bool) -> Self {
        if urgent {
            // the whole container would shout louder than everything else on the screen
            let paper = mix(c.surface_container_high, c.error_container, 0.5);

            return Self {
                paper,
                ink: c.on_error_container,
                soft: mix(paper, c.on_error_container, 0.82),
                sign: (c.error, c.on_error),
                strong: (c.error, c.on_error),
                plain: (mix(paper, c.error, 0.2), c.on_error_container),
            };
        }

        let front = glide(format!("{name} front"), if front { 1.0 } else { 0.0 }, STEADY);

        let pair = |back: (Color, Color), ahead: (Color, Color)| (mix(back.0, ahead.0, front), mix(back.1, ahead.1, front));

        Self {
            paper: mix(c.surface_container_high, c.primary_container, front),
            ink: mix(c.on_surface, c.on_primary_container, front),
            soft: mix(c.on_surface_variant, mix(c.primary_container, c.on_primary_container, 0.82), front),
            sign: pair((c.primary_container, c.on_primary_container), (c.primary, c.on_primary)),
            strong: pair((c.secondary_container, c.on_secondary_container), (c.primary, c.on_primary)),
            plain: pair((c.surface_container_highest, c.on_surface), (mix(c.primary_container, c.primary, 0.24), c.on_primary_container)),
        }
    }
}

/// How a notification is shown where it is.
pub struct Place {
    /// The width inside the card.
    pub width: f32,
    /// How many lines of the text are there before it is unfolded.
    pub lines: usize,
    /// Whether the card has to show who sent it. In a group that stands above.
    pub signed: bool,
    /// A photo or a screenshot is large right away, and not only once the card is unfolded.
    pub large: bool,
    pub tone: Tone,
}

/// The contents of one card and how tall they are.
pub fn contents(note: &Notification, name: &str, place: &Place) -> (Rectangle, f32) {
    let left = FACE + BESIDE;
    let inside = place.width - left;
    let open = is_open(name);
    let tone = place.tone;

    let photo = photo(note);

    // how large the photo is, from a small one at the side to the whole width
    let grown = if photo.is_some() { glide(format!("{name} photo"), if open || place.large { 1.0 } else { 0.0 }, STEADY) } else { 0.0 };
    let beside = if photo.is_some() && !place.large { (SMALL_PHOTO + 10.0) * (1.0 - grown) } else { 0.0 };

    let words = plain(note.body());
    let words = words.trim();

    let paragraph = |lines| text(words, WORDS, tone.soft).wrap().max_lines(lines).elide();

    let (few, all) = if words.is_empty() {
        (0.0, 0.0)
    } else {
        (paragraph(place.lines).height_in(inside - beside).ceil(), paragraph(LONG).height_in(inside - beside).ceil())
    };

    let folds = all > few || (photo.is_some() && !place.large);

    let tall = if all > 0.0 { glide(format!("{name} text"), if open { all } else { few }, STEADY) } else { 0.0 };

    // little text is in the middle of the picture beside it
    let down = ((FACE - LINE - tall) / 2.0).max(0.0).round();

    let mut parts: Items = vec![Box::new(face(note, name, place))];
    let mut put = |x: f32, y: f32, part: Rectangle| parts.push(Box::new(ui::at(x, y, part)));

    let (tools, taken) = tools(tone, note, name, folds.then_some((name, None)));

    let title = title(note.summary());
    let title = if title.is_empty() { sender(note) } else { title };

    let detail = detail(note, &title, place.signed);

    put(left, down, headline(tone, &title, &detail, inside - taken - beside));
    put(place.width - taken - beside, down, tools);

    let mut y = down + LINE;

    if tall > 0.0 {
        // while it folds, the lines that go are still there
        let lines = if tall > few + 0.5 { LONG } else { place.lines };

        let shown = Rectangle::new().width(inside - beside).height(tall).child(paragraph(lines));

        put(left, y, if tall < all - 0.5 { shown.clip() } else { shown });

        y += tall;
    }

    if let Some((path, (wide, high))) = photo {
        if beside > 0.0 {
            let small = Rectangle::new().width(SMALL_PHOTO).height(FACE).radius(ROUND).fill(Image::cover(&path).thumbnail(160, 120));

            put(place.width - SMALL_PHOTO, 0.0, small.opacity(1.0 - grown));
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

    if let Some(buttons) = buttons(tone, note, name, place.width) {
        put(0.0, y + 12.0, buttons);

        y += BUTTON + 12.0;
    }

    (Rectangle::new().width(place.width).height(y).child(Stack::new(parts).width(place.width).height(y)), y)
}

/// Everything one program sent, as one card with a line for each of the last ones.
pub fn pile(notes: &[&Notification], name: &str, key: &str, place: &Place) -> (Rectangle, f32) {
    const LINES: usize = 3;
    const LOW: f32 = 20.0;

    let left = FACE + BESIDE;
    let inside = place.width - left;
    let tone = place.tone;

    let newest = notes[0];

    let (tools, taken) = tools(tone, newest, name, Some((key, Some(notes.len()))));

    let mut parts: Items = vec![
        Box::new(face(newest, name, place)),
        Box::new(ui::at(left, 0.0, headline(tone, &sender(newest), &ago(newest.received()), inside - taken))),
        Box::new(ui::at(place.width - taken, 0.0, tools)),
    ];

    let mut y = LINE;

    for note in notes.iter().take(LINES) {
        let heading = strong(title(note.summary()), SMALL, tone.ink);
        let words = plain(note.body()).split_whitespace().collect::<Vec<_>>().join(" ");

        let wide = ui::width_of(&heading);

        // a title that takes it all leaves no room for the text
        let row = if wide > inside * 0.7 {
            Row::new(children![heading.elide()])
        } else {
            Row::new(children![heading, text(words, SMALL, tone.soft).elide()]).gap(8.0)
        };

        parts.push(Box::new(ui::at(left, y, Rectangle::new().width(inside).height(LOW).align_child(Start, Center).child(row.align(Center).width(Parent)))));

        y += LOW;
    }

    let tall = y.max(FACE);

    (Rectangle::new().width(place.width).height(tall).child(Stack::new(parts).width(place.width).height(tall)), tall)
}

/// How tall the line over an unfolded group is.
pub const HEADING: f32 = 32.0;

/// The line over what one program sent, once it is unfolded.
pub fn heading(notes: &[&Notification], name: &str, key: &str, place: &Place) -> Rectangle {
    let (tools, taken) = tools(place.tone, notes[0], name, Some((key, Some(notes.len()))));

    let down = (HEADING - LINE) / 2.0;

    let parts: Items = vec![
        Box::new(ui::boxed(FACE, HEADING, sign(notes[0], name, HEADING, place.tone))),
        Box::new(ui::at(FACE + BESIDE, down, headline(place.tone, &sender(notes[0]), "", place.width - FACE - BESIDE - taken))),
        Box::new(ui::at(place.width - taken, down, tools)),
    ];

    Rectangle::new().width(place.width).height(HEADING).child(Stack::new(parts).width(place.width).height(HEADING))
}

fn line(width: f32, what: impl Widget + 'static) -> Rectangle {
    Rectangle::new().width(width.max(0.0)).height(LINE).align_child(Start, Center).child(what)
}

/// The title, and right after it what is said about it in small letters.
fn headline(tone: Tone, title: &str, detail: &str, room: f32) -> Rectangle {
    const APART: f32 = 8.0;

    let title = strong(title, HEAD, tone.ink);

    if detail.is_empty() {
        return line(room, title.elide());
    }

    // the title gives way, but it keeps more than half
    let detail = text(detail, SMALL, tone.soft);
    let small = ui::width_of(&detail).ceil().min(room * 0.45);
    let wide = (ui::width_of(&title) + 1.0).min(room - small - APART);

    line(room, Row::new(children![line(wide, title.elide()), line(small, detail.elide())]).gap(APART).align(Center))
}

/// How long ago it came, and who sent it when there is no sign to tell.
fn detail(note: &Notification, title: &str, signed: bool) -> String {
    let when = ago(note.received());

    let ours = note.app_name() == "amend4";

    let who = if signed && !ours && program(note).is_none() { sender(note) } else { String::new() };

    match (who.is_empty() || who == title, when.is_empty()) {
        (true, _) => when,
        (false, true) => who,
        (false, false) => format!("{who}, {when}"),
    }
}

/// What is at the right end of the first line, and how wide it is: a cross while the pointer is on
/// the card, and the arrow that unfolds it, with a number for a group.
fn tools(tone: Tone, note: &Notification, name: &str, folds: Option<(&str, Option<usize>)>) -> (Rectangle, f32) {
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
            .fill(ui::lit(&id, Color::TRANSPARENT, tone.ink))
            .align_child(Center, Center)
            .child(icon(icons::CLOSE, 16.0, tone.soft));

        let cross = ui::tap(cross, &id, move || ids.iter().for_each(|id| Notifications::dismiss(*id)));

        row.push(Box::new(Rectangle::new().width(TALL * here).height(TALL).opacity(here).child(cross)));

        wide += TALL * here;
    }

    if let Some((key, count)) = folds {
        let id = format!("{name} fold");
        let turned = glide(format!("{key} arrow"), if is_open(key) { 180.0 } else { 0.0 }, STEADY);

        let arrow = Rectangle::new().width(18.0).height(18.0).align_child(Center, Center).rotate(turned).child(icon(icons::EXPAND_MORE, 18.0, tone.ink));

        let (inner, width): (Box<dyn Widget>, f32) = match count {
            Some(count) => {
                let number = strong(count.to_string(), SMALL, tone.ink);
                let width = ui::width_of(&number) + 18.0 + 2.0 + 16.0;

                (Box::new(Row::new(children![number, arrow]).gap(2.0).align(Center)), width)
            }
            None => (Box::new(arrow), 30.0),
        };

        let pill = Rectangle::new()
            .width(width)
            .height(TALL)
            .radius(ui::squeezed(&id, TALL / 2.0, 7.0))
            .fill(ui::lit(&id, alpha(tone.ink, 0.14), tone.ink))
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

/// The buttons under everything else, from one side of the card to the other like a picture: a
/// connected group, with the first one filled.
fn buttons(tone: Tone, note: &Notification, name: &str, width: f32) -> Option<Rectangle> {
    const GAP: f32 = ui::ROW_GAP;
    const SIDE: f32 = 16.0;

    let actions: Vec<_> =
        note.actions().iter().filter(|action| action.key() != "default" && !action.label().trim().is_empty()).take(3).collect();

    if actions.is_empty() {
        return None;
    }

    let label = |words: &str, ink: Color| strong(words.trim(), WORDS, ink);

    let wanted: Vec<f32> = actions.iter().map(|action| ui::width_of(&label(action.label(), tone.ink)) + SIDE * 2.0).collect();
    let given = shared_out(&wanted, width - GAP * (actions.len() - 1) as f32);

    let last = actions.len() - 1;

    let mut row: Items = Vec::new();

    for (index, (action, (wanted, given))) in actions.into_iter().zip(wanted.into_iter().zip(given)).enumerate() {
        let (id, key) = (note.id(), String::from(action.key()));
        let name = format!("{name} {key}");

        let (fill, ink) = if index == 0 { tone.strong } else { tone.plain };

        let button = Rectangle::new()
            .width(given)
            .height(BUTTON)
            .fill(ui::lit(&name, fill, ink))
            .padding(amane::Padding { top: 0.0, right: SIDE - 1.0, bottom: 0.0, left: SIDE - 1.0 })
            .align_child(Center, Center);

        let button = ui::joined(button, (index == 0, index == last), ui::squeezed(&name, BUTTON / 2.0, 10.0), ui::squeezed(&name, ui::INNER, 10.0));

        let words = label(action.label(), ink);

        // one that is cut off takes the whole width, and would not be in the middle
        let button = button.child(if wanted > given { words.elide() } else { words });

        row.push(Box::new(ui::tap(button, &name, move || Notifications::invoke(id, &key))));
    }

    Some(Rectangle::new().width(width).height(BUTTON).child(Row::new(row).gap(GAP)))
}

/// How wide each button gets: what is left over goes to all of them alike, and where there is too
/// little the widest ones give way first.
fn shared_out(wanted: &[f32], room: f32) -> Vec<f32> {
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
fn face(note: &Notification, name: &str, place: &Place) -> Rectangle {
    const BADGE: f32 = 24.0;

    let Some(path) = portrait(note) else {
        return sign(note, name, FACE, place.tone);
    };

    let round = Rectangle::new().width(FACE).height(FACE).radius(FACE / 2.0).fill(Image::cover(path).thumbnail(96, 96));

    if !place.signed || program(note).is_none() {
        return round;
    }

    // cut out of the picture by a ring in the colour of the card
    let badge = Rectangle::new().width(BADGE).height(BADGE).child(ui::stack_center_of(
        BADGE,
        shapes::shape(SIGN, BADGE, 0.0, place.tone.paper),
        sign(note, name, BADGE - 4.0, place.tone),
    ));

    let badge = ui::at(FACE - BADGE + 4.0, FACE - BADGE + 4.0, badge);

    Rectangle::new().width(FACE).height(FACE).child(Stack::new(children![round, badge]).width(FACE).height(FACE))
}

/// What a sign stands on, and what it is for something urgent.
const SIGN: Form = Form::Cookie(9);
const URGENT: Form = Form::Clover(4);

/// The sign of the program that sent it, on a shape that turns into place when it is new, and by one
/// lobe more under the pointer.
fn sign(note: &Notification, name: &str, size: f32, tone: Tone) -> Rectangle {
    let urgent = note.urgency() == Urgency::Critical;

    let (form, lobe) = if urgent { (URGENT, 90.0) } else { (SIGN, 40.0) };

    let (fill, ink) = tone.sign;

    let come = glide_from(format!("{name} sign"), 0.0, 1.0, 600);
    let over = motion::spring(format!("{name} sign over"), if motion::is_over(name) { 1.0 } else { 0.0 });

    let back = shapes::morph(Form::Circle, form, come, size, (come - 1.0) * 120.0 + over * lobe, fill);

    let part = (size * 0.56).round();

    let front = match program(note) {
        Some(path) if !urgent => tint::mark(&path, part, ink),
        _ => ui::boxed(part, part, icon(symbol(note, urgent), part, ink)),
    };

    ui::stack_center_of(size, back, front)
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
