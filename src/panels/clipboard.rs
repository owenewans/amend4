//! What has been copied, to be copied again.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::time::{Duration, Instant};

use amane::{
    Center, Color, Column, Full, Image, Key, Padding, Parent, Rectangle, Row, Scroll, Service, Stack, Start, TextInput, Widget, children,
};

use crate::i18n::t;
use crate::services::clipboard::{Clip, Clips};
use crate::services::held::shared;
use crate::state::Panels;
use crate::theme::Scheme;
use crate::ui::motion::{self, QUICK, STEADY, glide};
use crate::ui::{self, BODY, Items, Look, icon, icons, text};

const WIDTH: f32 = 440.0;
const FIELD: f32 = 48.0;
const GAP: f32 = 10.0;

const INPUT: &str = "clipboard";

/// How far out of sight a row still slides to its place.
const NEAR: f32 = 400.0;

/// The height of a copied picture in the list.
const PICTURE: f32 = 116.0;

#[derive(Default)]
pub struct Shown {
    query: String,
    selected: usize,
    /// How far the list is scrolled.
    offset: f32,
    /// How far down the list the pointer is. Entries move away from under it when one is pinned or
    /// deleted, and amane tells neither of them.
    pointer: Option<f32>,
}

shared!(Shown);

impl Service for Shown {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub fn reset() {
    TextInput::set_text(INPUT, "");

    *Shown::write() = Shown::default();
}

/// What a copied text is, for its sign.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Link,
    Files,
    Color(u32),
    Picture,
}

fn kind_of(clip: &Clip) -> Kind {
    let text = clip.text.trim();

    if !clip.picture.is_empty() {
        return Kind::Picture;
    }

    if !clip.files.is_empty() {
        return Kind::Files;
    }

    if !text.contains(char::is_whitespace) && ["http://", "https://"].iter().any(|start| text.starts_with(start)) {
        return Kind::Link;
    }

    match text.strip_prefix('#') {
        Some(code) if code.len() == 6 => u32::from_str_radix(code, 16).map_or(Kind::Text, Kind::Color),
        _ => Kind::Text,
    }
}

/// The pinned ones first, and of all only what has the words in it.
fn found<'a>(list: &'a [Clip], query: &str) -> Vec<&'a Clip> {
    let wanted = query.trim().to_lowercase();

    let fits = |clip: &&Clip| wanted.is_empty() || clip.text.to_lowercase().contains(&wanted);

    let mut found: Vec<&Clip> = list.iter().filter(fits).collect();

    found.sort_by_key(|clip| !clip.pinned);

    found
}

/// How a text looks in a list: without the space around it and with no more lines than it needs.
fn preview(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|line| !line.trim().is_empty()).take(3).collect();

    // what all lines are moved in by says nothing here
    let margin = lines.iter().map(|line| line.len() - line.trim_start().len()).min().unwrap_or(0);

    lines.iter().map(|line| line.get(margin..).unwrap_or(line).chars().take(160).collect::<String>()).collect::<Vec<_>>().join("\n")
}

pub fn view(c: &Scheme, room: f32) -> Rectangle {
    let clips = Clips::read();
    let shown = Shown::read();

    let padding = super::inset();
    let inside = WIDTH - padding * 2.0;

    let list = found(&clips.list, &shown.query);

    let selected = shown.selected.min(list.len().saturating_sub(1));

    let (heights, all) = heights_of(c, &list, inside);

    if !all {
        motion::once_more();
    }

    let tall = heights.iter().sum::<f32>() + ui::ROW_GAP * heights.len().saturating_sub(1) as f32;

    let head = padding * 2.0 + FIELD + GAP;
    let most = (room - head).min(560.0);

    let view = if list.is_empty() { 140.0 } else { tall.min(most) };

    let last = (tall - view).max(0.0);

    let offset = glide("clipboard offset", shown.offset.clamp(0.0, last), QUICK);

    let mut rows: Items = Vec::new();
    let mut top = 0.0;

    for (index, (clip, height)) in list.iter().zip(&heights).enumerate() {
        // there may be thousands of them, and only what is near moves
        if top - offset > view + NEAR || top + height - offset < -NEAR {
            top += height + ui::ROW_GAP;

            continue;
        }

        let id = format!("clip {}", clip.id);

        // a row slides to its new place when one before it goes
        let y = glide(format!("{id} top"), top, STEADY) - offset;

        if y < view && y + height > 0.0 {
            // the pinned ones and the others are two groups
            let first = index == 0 || list[index - 1].pinned != clip.pinned;
            let end = list.get(index + 1).is_none_or(|next| next.pinned != clip.pinned);

            let over = shown.pointer.is_some_and(|at| (y..y + height).contains(&at));

            let row = ui::grouped(&id, row(c, clip, &id, *height, index == selected, over, inside), (first, end));

            rows.push(Box::new(ui::fill_width(*height).translate(0.0, y).child(Stack::new(children![row]))));
        }

        top += height + ui::ROW_GAP;
    }

    let body: Box<dyn Widget> = if list.is_empty() {
        let (symbol, words) = match () {
            () if !clips.works => (icons::ERROR, t("Not supported by the compositor", "Композитор этого не умеет")),
            () if shown.query.trim().is_empty() => (icons::CONTENT_PASTE, t("The clipboard is empty", "Буфер обмена пуст")),
            () => (icons::SEARCH, t("Nothing found", "Ничего не найдено")),
        };

        Box::new(ui::empty(c, symbol, words, ""))
    } else {
        Box::new(Stack::new(rows))
    };

    let body = ui::fill_width(view).radius(18.0).clip().child(Column::new(vec![body]).width(Parent).height(Parent));

    let body = body.on_move(|point| Shown::write().pointer = Some(point.y)).on_hover(|inside| {
        if !inside {
            Shown::write().pointer = None;
        }
    });

    let body = body.on_scroll(move |scroll: Scroll| {
        let mut shown = Shown::write();

        shown.offset = (shown.offset.clamp(0.0, last) + scroll.y * 40.0).clamp(0.0, last);
    });

    ui::sheet(c, WIDTH, head + view, padding)
        .child(Column::new(children![field(c, &shown.query, !clips.list.is_empty()), body]).gap(GAP).width(Parent))
}

fn field(c: &Scheme, query: &str, filled: bool) -> Rectangle {
    let input = super::typed_into(TextInput::new(INPUT))
        .placeholder(t("Clipboard", "Буфер обмена"))
        .size(BODY)
        .color(c.on_surface)
        .on_change(|query| *Shown::write() = Shown { query, ..Default::default() })
        .on_submit(|_| choose_selected());

    let mut row: Items =
        vec![Box::new(icon(icons::SEARCH, 22.0, c.on_surface_variant)), Box::new(ui::fill_width(24.0).align_child(Start, Center).child(input))];

    if !query.is_empty() {
        row.push(Box::new(ui::icon_button(c, "clipboard leave", icons::CLOSE, 38.0, Look::Plain, reset)));
    } else if filled {
        row.push(Box::new(ui::icon_button(c, "clipboard clear", icons::DELETE_SWEEP, 38.0, Look::Plain, Clips::forget)));
    }

    ui::fill_width(FIELD)
        .radius(Full)
        .fill(ui::surface::inner(c.surface_container_highest))
        .padding(Padding { left: 16.0, right: 5.0, ..Default::default() })
        .align_child(Start, Center)
        .child(Row::new(row).gap(12.0).align(Center).width(Parent))
}

const SIGN: f32 = 36.0;
const BUTTON: f32 = 32.0;

/// The width of the buttons at the end of an entry, which are only there while the pointer is on it.
/// The pin of a pinned one stays.
fn buttons(clip: &Clip, over: f32) -> f32 {
    let rest = if clip.pinned { BUTTON } else { 0.0 };

    rest + (BUTTON * 2.0 - rest) * over
}

/// The width of the text between the sign and the buttons.
fn words_width(inside: f32, buttons: f32) -> f32 {
    let apart = 8.0 * (buttons / BUTTON).min(1.0);

    inside - 10.0 - SIGN - 12.0 - 8.0 - buttons - apart
}

/// Parts a word that is wider than a line, like the address of a page, or it would run out of the
/// entry. The last one may, since what is too much at the end becomes three points.
fn parted(words: &str, fits: impl Fn(&str) -> bool) -> String {
    /// No word with fewer letters is that wide.
    const LONG: usize = 24;

    let mut parted = String::new();
    let mut left = words;

    for word in words.split_inclusive([' ', '\n']) {
        left = &left[word.len()..];

        let mut rest = word;

        while !left.trim().is_empty() && rest.chars().count() > LONG && !fits(rest.trim_end()) {
            let ends: Vec<usize> = rest.char_indices().map(|(at, _)| at).skip(1).collect();

            // the most letters that still fit
            let end = ends[ends.partition_point(|end| fits(&rest[..*end])).max(1) - 1];

            parted.push_str(&rest[..end]);
            parted.push('\n');

            rest = &rest[end..];
        }

        parted.push_str(rest);
    }

    parted
}

fn words(c: &Scheme, clip: &Clip, width: f32) -> amane::Text {
    let words = parted(&preview(&clip.text), |word| ui::width_of(&text(word, BODY, c.on_surface)) <= width);

    text(words, BODY, c.on_surface).wrap()
}

thread_local! {
    /// How tall each entry is, which takes long to find out for thousands of them, and for which
    /// height of a line and width of the list that holds.
    static HEIGHTS: RefCell<((f32, f32), HashMap<(u64, bool), f32>)> = RefCell::default();
}

/// How long one drawing may spend on finding them out.
const PATIENCE: Duration = Duration::from_millis(8);

/// The height of every entry, and whether that is known of all of them yet. The rest, which is far
/// down, counts as one line until its turn comes.
fn heights_of(c: &Scheme, list: &[&Clip], inside: f32) -> (Vec<f32>, bool) {
    let one = ui::height_of(&text("x", BODY, c.on_surface));

    let began = Instant::now();

    HEIGHTS.with_borrow_mut(|(holds, known)| {
        if *holds != (one, inside) {
            *holds = (one, inside);

            known.clear();
        }

        let mut all = true;

        let height = |clip: &&Clip| match known.entry((clip.id, clip.pinned)) {
            Entry::Occupied(known) => *known.get(),
            Entry::Vacant(place) if began.elapsed() < PATIENCE => *place.insert(height_of(c, clip, inside, one)),
            Entry::Vacant(_) => {
                all = false;

                (one + 16.0).max(SIGN + 16.0).ceil()
            }
        };

        (list.iter().map(height).collect(), all)
    })
}

fn height_of(c: &Scheme, clip: &Clip, inside: f32, one: f32) -> f32 {
    if !clip.picture.is_empty() {
        return PICTURE + 16.0;
    }

    let wide = words_width(inside, buttons(clip, 0.0));

    (words(c, clip, wide).height_in(wide).clamp(one, one * 3.0) + 16.0).max(SIGN + 16.0).ceil()
}

fn row(c: &Scheme, clip: &Clip, id: &str, height: f32, selected: bool, over: bool, inside: f32) -> Rectangle {
    let number = clip.id;

    let fill = motion::color(&format!("{id} fill"), if selected { c.secondary_container } else { ui::surface::inner(c.surface_container_high) });
    let ink = if selected { c.on_secondary_container } else { c.on_surface };

    // the words make room for the buttons, and take it back when the pointer goes
    let over = glide(format!("{id} over"), if over { 1.0 } else { 0.0 }, QUICK);

    let taken = buttons(clip, over);

    let content: Box<dyn Widget> = if let Some(path) = clip.path() {
        let room = inside - 16.0 - taken - 8.0 * (taken / BUTTON).min(1.0);

        let picture = Rectangle::new().width(room).height(PICTURE).radius(12.0).fill(Image::cover(path).thumbnail(640, 240));

        Box::new(picture)
    } else {
        let sign: Rectangle = match kind_of(clip) {
            Kind::Color(code) => Rectangle::new()
                .width(SIGN)
                .height(SIGN)
                .radius(12.0)
                .fill(Color::rgba((code >> 16) as u8, (code >> 8) as u8, code as u8, 255)),
            kind => {
                let symbol = match kind {
                    Kind::Link => icons::LINK,
                    Kind::Files => icons::DESCRIPTION,
                    _ => icons::SUBJECT,
                };

                Rectangle::new()
                    .width(SIGN)
                    .height(SIGN)
                    .radius(12.0)
                    .fill(if selected { c.primary } else { c.surface_container_highest })
                    .align_child(Center, Center)
                    .child(icon(symbol, 20.0, if selected { c.on_primary } else { c.on_surface_variant }))
            }
        };

        let wide = words_width(inside, taken);

        // as many lines as there are without the buttons, so the entry keeps its height
        let one = ui::height_of(&text("x", BODY, ink));
        let rest = words_width(inside, buttons(clip, 0.0));
        let tall = words(c, clip, rest).height_in(rest).clamp(one, one * 3.0);

        let line = Rectangle::new().width(wide).height(height - 16.0).align_child(Start, Center).child(
            Rectangle::new().width(wide).height(tall).child(
                words(c, clip, wide).color(ink).max_lines((tall / one).round() as usize).elide(),
            ),
        );

        Box::new(Row::new(children![sign, line]).gap(12.0).align(Center))
    };

    let pin = ui::icon_button(c, &format!("{id} pin"), icons::KEEP, BUTTON, if clip.pinned { Look::Tonal } else { Look::Plain }, move || {
        Clips::pin(number);
    });

    // the pin gives its place at the end to the bin
    let pin = pin.opacity(if clip.pinned { 1.0 } else { over }).translate(inside - 8.0 - BUTTON * if clip.pinned { 1.0 + over } else { 2.0 }, 0.0);

    let delete = ui::icon_button(c, &format!("{id} delete"), icons::DELETE, BUTTON, Look::Plain, move || Clips::remove(number)).opacity(over).translate(inside - 8.0 - BUTTON, 0.0);

    let content = Rectangle::new()
        .width(inside)
        .height(height)
        .padding(Padding { left: 10.0 - 2.0 * f32::from(u8::from(!clip.picture.is_empty())), ..Default::default() })
        .align_child(Start, Center)
        .child(Row::new(vec![content]));

    let ends = Rectangle::new().width(inside).height(height).align_child(Start, Center).child(Stack::new(children![pin, delete]));

    let body = ui::fill_width(height).fill(ui::lit(id, fill, ink)).child(Stack::new(children![content, ends]));

    ui::tap(body, id, move || choose(number))
}

fn choose(id: u64) {
    Panels::close();

    // it is written to disk, which a click should not wait for
    std::thread::spawn(move || Clips::pick(id));
}

fn choose_selected() {
    if let Some(id) = selected() {
        choose(id);
    }
}

fn selected() -> Option<u64> {
    let clips = Clips::read();
    let shown = Shown::read();

    let list = found(&clips.list, &shown.query);

    list.get(shown.selected.min(list.len().checked_sub(1)?)).map(|clip| clip.id)
}

pub fn key(key: Key, room: f32) {
    let c = crate::theme::Theme::colors();

    let clips = Clips::read();

    let mut shown = Shown::write();

    let list = found(&clips.list, &shown.query);

    let Some(last) = list.len().checked_sub(1) else {
        return;
    };

    shown.selected = match key {
        Key::Down | Key::Tab => (shown.selected + 1).min(last),
        Key::Up => shown.selected.min(last).saturating_sub(1),
        _ => return,
    };

    // the selected one is always in view
    let padding = super::inset();

    let heights: Vec<f32> = heights_of(&c, &list, WIDTH - padding * 2.0).0.iter().map(|height| height + ui::ROW_GAP).collect();

    let view = (room - padding * 2.0 - FIELD - GAP).min(560.0);

    let top: f32 = heights[..shown.selected].iter().sum();
    let bottom = top + heights[shown.selected] - ui::ROW_GAP;

    shown.offset = shown.offset.min(top).max(bottom - view);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(text: &str) -> Clip {
        Clip { text: String::from(text), ..Default::default() }
    }

    #[test]
    fn a_text_is_told_by_what_it_is() {
        assert_eq!(kind_of(&clip("https://void.org/a?b=c")), Kind::Link);
        assert_eq!(kind_of(&clip("https://void.org is down")), Kind::Text);
        assert_eq!(kind_of(&clip(" #ffb4a8\n")), Kind::Color(0xff_b4a8));
        assert_eq!(kind_of(&clip("#include")), Kind::Text);
    }

    #[test]
    fn a_word_that_is_too_wide_goes_on_in_the_next_line() {
        let fits = |word: &str| word.len() <= 30;

        let long = "https://example.org/a/very/long/way/to/a/page";

        assert_eq!(parted(&format!("{long} and more"), fits), "https://example.org/a/very/lon\ng/way/to/a/page and more");
        assert_eq!(parted(&format!("see {long}"), fits), format!("see {long}"));
        assert_eq!(parted("a few short words", fits), "a few short words");
    }

    #[test]
    fn a_preview_starts_with_the_first_words() {
        assert_eq!(preview("\n\n    fn main() {\n        run();\n    }\n\n    more"), "fn main() {\n    run();\n}");
        assert_eq!(preview("one line"), "one line");
    }

    #[test]
    fn pinned_ones_come_first() {
        let mut list = vec![clip("one"), clip("two"), clip("Three")];

        list[2].pinned = true;

        let texts = |query: &str| found(&list, query).iter().map(|clip| clip.text.as_str()).collect::<Vec<_>>();

        assert_eq!(texts(""), ["Three", "one", "two"]);
        assert_eq!(texts("t"), ["Three", "two"]);
    }
}
