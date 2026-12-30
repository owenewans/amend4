//! What has been copied, to be copied again.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use amane::{
    Button, Center, Color, Column, Image, Key, Padding, Parent, Point, Pointer, Rectangle, Row, Service, Stack, Start, TextInput,
    Widget, children,
};

use crate::i18n::t;
use crate::services::clipboard::{Clip, Clips};
use crate::services::held::shared;
use crate::state::Panels;
use crate::theme::{Scheme, mix};
use crate::ui::motion::{self, STEADY, glide};
use crate::ui::scroll::{self, Sight};
use crate::ui::{self, BODY, Items, Look, icon, icons, text};

const WIDTH: f32 = 440.0;
const FIELD: f32 = 48.0;
const GAP: f32 = 10.0;

const INPUT: &str = "clipboard";
const LIST: &str = "clips";

/// How far out of sight a row still slides to its place.
const NEAR: f32 = 400.0;

/// How far out of sight a picture is loaded, to be there when the list gets to it.
const FAR: f32 = 2400.0;

/// The height of a copied picture in the list.
const PICTURE: f32 = 116.0;

#[derive(Default)]
pub struct Shown {
    query: String,
    selected: usize,
    /// Another one for every opening and every query. Rows only slide within one of them: what is
    /// found is another list, and its rows have nothing to do with where they were in the last.
    turn: u64,
    /// The entries in the order they had when one of them was chosen. That one becomes the first of
    /// all, which must not be seen while the panel goes.
    kept: Option<Vec<u64>>,
}

impl Shown {
    fn of(query: String) -> Self {
        static TURNS: AtomicU64 = AtomicU64::new(1);

        Self { query, selected: 0, turn: TURNS.fetch_add(1, Ordering::Relaxed), kept: None }
    }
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

    *Shown::write() = Shown::of(String::new());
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

/// The pinned ones first, and of all only what has the words in it, by where they are in the list.
fn found(list: &[Clip], among: impl Iterator<Item = usize>, query: &str) -> Vec<usize> {
    let wanted = query.trim().to_lowercase();

    let mut found: Vec<usize> = among.filter(|index| wanted.is_empty() || list[*index].text.to_lowercase().contains(&wanted)).collect();

    found.sort_by_key(|index| !list[*index].pinned);

    found
}

/// Where these entries are by now, without those that are gone.
fn places_of(list: &[Clip], ids: &[u64]) -> Vec<usize> {
    let places: HashMap<u64, usize> = list.iter().enumerate().map(|(index, clip)| (clip.id, index)).collect();

    ids.iter().filter_map(|id| places.get(id).copied()).collect()
}

/// What has been found, for which state of the list and which query.
struct Found {
    turn: u64,
    query: String,
    kept: bool,
    order: Rc<Vec<usize>>,
}

thread_local! {
    static FOUND: RefCell<Option<Found>> = const { RefCell::new(None) };
}

/// The same, found only once. All that was ever copied is a lot to look through for every frame.
fn listed(clips: &Clips, shown: &Shown) -> Rc<Vec<usize>> {
    let (query, kept) = (shown.query.as_str(), shown.kept.is_some());

    FOUND.with_borrow_mut(|known| {
        let before = known.take().filter(|known| known.turn == clips.turn && known.kept == kept);

        let order = match (before, &shown.kept) {
            (Some(known), _) if known.query == query => known.order,
            (_, Some(ids)) => Rc::new(places_of(&clips.list, ids)),
            // one more letter only leaves some of them out
            (Some(known), None) if query.starts_with(&known.query) => Rc::new(found(&clips.list, known.order.iter().copied(), query)),
            _ => Rc::new(found(&clips.list, 0..clips.list.len(), query)),
        };

        *known = Some(Found { turn: clips.turn, query: String::from(query), kept, order: Rc::clone(&order) });

        order
    })
}

/// How a text looks in a list: without the space around it and with no more lines than it needs.
fn preview(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|line| !line.trim().is_empty()).take(3).collect();

    // what all lines are moved in by says nothing here
    let margin = lines.iter().map(|line| line.len() - line.trim_start().len()).min().unwrap_or(0);

    lines.iter().map(|line| line.get(margin..).unwrap_or(line).chars().take(160).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// A row that is in sight, and where on the list it is.
struct Placed {
    id: u64,
    pinned: bool,
    top: f32,
    height: f32,
    /// How far from its end the buttons are.
    edge: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Row,
    Delete,
    Pin,
}

/// Something that can be clicked: which entry, and what of it.
type Hit = (u64, Part);

/// What is at this point of the list. The buttons only count when they are seen: `lit` is the entry
/// the pointer has been on for long enough.
fn hit(rows: &[Placed], inside: f32, offset: f32, lit: Option<u64>, at: Point) -> Option<Hit> {
    let y = at.y + offset;

    // between two of them it is the nearer one, since nobody aims at the gap
    let gap = ui::ROW_GAP / 2.0;

    let row = rows.iter().find(|row| (row.top - gap..row.top + row.height + gap).contains(&y))?;

    // a little more than what is seen of them, or whoever just misses the bin pastes instead
    let level = (y - row.top - row.height / 2.0).abs() <= TALL / 2.0 + 6.0;

    let part = match inside - row.edge - at.x {
        from if !level || from < 0.0 => Part::Row,
        from if from < BUTTON && (row.pinned || lit == Some(row.id)) => Part::Pin,
        from if (BUTTON..BUTTON * 2.0 + APART).contains(&from) && lit == Some(row.id) => Part::Delete,
        _ => Part::Row,
    };

    Some((row.id, part))
}

/// What the pointer does on the list.
///
/// amane tells the things that can be clicked apart by their number, and that belongs to another row
/// as soon as the rows have moved. So the list is one thing for it, and what is where is found out here.
#[derive(Default)]
struct Hand {
    turn: u64,
    at: Option<Point>,
    /// The entry it is on, and since when.
    on: Option<(u64, Instant)>,
    pressed: Option<(Hit, Point)>,
}

impl Hand {
    /// The entry whose buttons are there by now.
    fn lit(&self) -> Option<u64> {
        const COMES: Duration = Duration::from_millis(100);

        self.on.filter(|(_, since)| since.elapsed() > COMES).map(|(id, _)| id)
    }
}

thread_local! {
    static HAND: RefCell<Hand> = RefCell::default();

    /// The pictures that have been loaded, or are about to be.
    static LOADED: RefCell<HashSet<u64>> = RefCell::default();
}

/// Finds out what the pointer is on, for everything that lights up under it. Nothing does while the
/// list moves: one row after the other would flash up as it passes by.
fn point(rows: &[Placed], turn: u64, inside: f32, sight: &Sight) -> Option<u64> {
    HAND.with_borrow_mut(|hand| {
        // whoever types looks at what is found, and the pointer only happens to be there
        if hand.turn != turn {
            *hand = Hand { turn, ..Default::default() };
        }

        let on = hand.at.filter(|_| sight.rests).and_then(|at| hit(rows, inside, sight.offset, hand.lit(), at));

        match on {
            Some((id, part)) => {
                if hand.on.is_none_or(|(before, _)| before != id) {
                    hand.on = Some((id, Instant::now()));
                }

                motion::set_hovered(&name_of(turn, id, part), true);
            }
            None => {
                hand.on = None;

                if motion::hovered().starts_with("clip ") {
                    motion::set_hovered("", true);
                }
            }
        }

        on.map(|(id, _)| id)
    })
}

fn name_of(turn: u64, id: u64, part: Part) -> String {
    let end = match part {
        Part::Row => "",
        Part::Delete => " delete",
        Part::Pin => " pin",
    };

    format!("clip {turn} {id}{end}")
}

fn press(rows: &[Placed], turn: u64, inside: f32, offset: f32, at: Point) {
    HAND.with_borrow_mut(|hand| {
        // this comes again with every move for as long as it is held down, and before the move is
        // told, so only a new press is where the pointer is already
        let new = hand.at == Some(at) || hand.pressed.is_none();

        hand.at = Some(at);

        if new {
            hand.pressed = hit(rows, inside, offset, hand.lit(), at).map(|on| (on, at));

            if let Some(((id, part), _)) = hand.pressed {
                motion::press(&name_of(turn, id, part));
            }
        }
    });
}

/// What was clicked: pressed and let go of without having gone elsewhere. The list may have moved
/// on under the pointer in between.
fn let_go(rows: &[Placed], inside: f32, offset: f32) -> Option<Hit> {
    const STILL: f32 = 4.0;

    HAND.with_borrow_mut(|hand| {
        let (pressed, from) = hand.pressed.take()?;

        let at = hand.at.unwrap_or(from);

        let still = (at.x - from.x).abs() <= STILL && (at.y - from.y).abs() <= STILL;

        (still || hit(rows, inside, offset, hand.lit(), at) == Some(pressed)).then_some(pressed)
    })
}

pub fn view(c: &Scheme, room: f32) -> Rectangle {
    let clips = Clips::read();
    let shown = Shown::read();

    let padding = super::inset();
    let inside = WIDTH - padding * 2.0;

    let list: Vec<&Clip> = listed(&clips, &shown).iter().map(|index| &clips.list[*index]).collect();

    let selected = shown.selected.min(list.len().saturating_sub(1));

    let (heights, all) = heights_of(c, &list, inside);

    if !all {
        motion::once_more();
    }

    let tall = heights.iter().sum::<f32>() + ui::ROW_GAP * heights.len().saturating_sub(1) as f32;

    let head = padding * 2.0 + FIELD + GAP;
    let most = (room - head).min(560.0).round();

    let view = if list.is_empty() { 140.0 } else { tall.min(most) };

    let body = if list.is_empty() {
        let (symbol, words) = match () {
            () if !clips.works => (icons::ERROR, t("Not supported by the compositor", "Композитор этого не умеет")),
            () if shown.query.trim().is_empty() => (icons::CONTENT_PASTE, t("The clipboard is empty", "Буфер обмена пуст")),
            () => (icons::SEARCH, t("Nothing found", "Ничего не найдено")),
        };

        ui::fill_width(view).child(ui::empty(c, symbol, words, ""))
    } else {
        rows(c, &list, &heights, shown.turn, selected, (inside, view, tall))
    };

    ui::sheet(c, WIDTH, head + view, padding)
        .child(Column::new(children![field(c, &shown.query, !clips.list.is_empty()), body]).gap(GAP).width(Parent))
}

/// The list itself, of which only what is in sight is made: there may be thousands of them.
fn rows(c: &Scheme, list: &[&Clip], heights: &[f32], turn: u64, selected: usize, (inside, view, tall): (f32, f32, f32)) -> Rectangle {
    // names of rows that never come back
    HAND.with_borrow(|hand| {
        if hand.turn != turn {
            motion::forget_with(&format!("clip {} ", hand.turn));
        }
    });

    let sight = scroll::sight(LIST, turn, view, tall);

    let mut near = Vec::new();
    let mut placed = Vec::new();
    let mut coming: Option<(f32, usize)> = None;
    let mut top = 0.0;

    for (index, (clip, height)) in list.iter().zip(heights).enumerate() {
        let from = top;

        top += height + ui::ROW_GAP;

        // how far it is out of sight
        let away = (from - sight.offset - view).max(sight.offset - from - height);

        if away > 0.0 && away < FAR && !clip.picture.is_empty() && coming.is_none_or(|(least, _)| away < least) {
            let new = LOADED.with_borrow(|loaded| !loaded.contains(&clip.id));

            if new {
                coming = Some((away, index));
            }
        }

        if away > NEAR {
            continue;
        }

        // a row slides to its new place when one before it goes
        let from = glide(format!("clip {turn} {} top", clip.id), from, STEADY).round();

        if from - sight.offset < view && from + height - sight.offset > 0.0 {
            placed.push(Placed { id: clip.id, pinned: clip.pinned, top: from, height: *height, edge: edge(clip) });
            near.push((index, from));
        }
    }

    let on = point(&placed, turn, inside, &sight);

    let mut rows: Items = Vec::new();

    for (index, from) in near {
        let clip = list[index];

        let id = name_of(turn, clip.id, Part::Row);

        // the pinned ones and the others are two groups
        let first = index == 0 || list[index - 1].pinned != clip.pinned;
        let end = list.get(index + 1).is_none_or(|next| next.pinned != clip.pinned);

        let row = row(c, clip, &id, heights[index], index == selected, on == Some(clip.id), inside);

        rows.push(Box::new(ui::below(from, ui::grouped(&id, row, (first, end)))));

        if !clip.picture.is_empty() {
            LOADED.with_borrow_mut(|loaded| loaded.insert(clip.id));
        }
    }

    // one with every frame, since each keeps a core busy for a moment
    if let Some((_, index)) = coming
        && let Some(path) = list[index].path()
    {
        LOADED.with_borrow_mut(|loaded| loaded.insert(list[index].id));

        // amane loads what it is about to draw, also when nothing is seen of it
        rows.push(Box::new(picture_of(path, inside - 16.0).opacity(0.0)));

        motion::once_more();
    }

    let content = ui::fill_width(tall).child(Stack::new(rows));

    let placed = Rc::new(placed);
    let pressed = Rc::clone(&placed);

    let offset = sight.offset;

    Rectangle::new()
        .width(inside)
        .height(view)
        .cursor(Pointer)
        .on_move(|at| HAND.with_borrow_mut(|hand| hand.at = Some(at)))
        .on_hover(|inside| {
            if !inside {
                HAND.with_borrow_mut(|hand| (hand.at, hand.pressed) = (None, None));
            }
        })
        .on_drag(move |at| press(&pressed, turn, inside, offset, at))
        .on_click(move |button| {
            motion::release();

            let clicked = let_go(&placed, inside, offset).filter(|_| button == Button::Left);

            match clicked {
                Some((id, Part::Row)) => choose(id),
                Some((id, Part::Pin)) => Clips::pin(id),
                Some((id, Part::Delete)) => Clips::remove(id),
                None => {}
            }
        })
        .child(scroll::rounded(c, LIST, (inside, view), ui::corner(), 0.0, content))
}

fn field(c: &Scheme, query: &str, filled: bool) -> Rectangle {
    let input = super::typed_into(TextInput::new(INPUT))
        .placeholder(t("Clipboard", "Буфер обмена"))
        .size(BODY)
        .color(c.on_surface)
        .reach(18.0, 14.0)
        .on_change(|query| *Shown::write() = Shown::of(query))
        .on_submit(|_| choose_selected());

    let mut row: Items =
        vec![Box::new(icon(icons::SEARCH, 22.0, c.on_surface_variant)), Box::new(ui::fill_width(24.0).align_child(Start, Center).child(input))];

    if !query.is_empty() {
        row.push(Box::new(ui::icon_button(c, "clipboard leave", icons::CLOSE, 38.0, Look::Plain, reset)));
    } else if filled {
        row.push(Box::new(ui::icon_button(c, "clipboard clear", icons::DELETE_SWEEP, 38.0, Look::Plain, Clips::forget)));
    }

    ui::fill_width(FIELD)
        .radius(ui::corner())
        .fill(ui::surface::inner(c.surface_container_highest))
        .padding(Padding { left: 16.0, right: 5.0, ..Default::default() })
        .align_child(Start, Center)
        .child(Row::new(row).gap(12.0).align(Center).width(Parent))
}

const SIGN: f32 = 36.0;

/// The two buttons of an entry, which are one piece with a line between them.
const BUTTON: f32 = 42.0;
const TALL: f32 = 36.0;
const APART: f32 = 2.0;
const INNER: f32 = ui::INNER;

/// Between the buttons and the end of an entry.
const EDGE: f32 = 8.0;

/// The same on a picture, which ends before the entry does.
fn edge(clip: &Clip) -> f32 {
    if clip.picture.is_empty() { EDGE } else { EDGE * 2.0 }
}

/// The width of the text between the sign and this many buttons.
fn words_width(inside: f32, buttons: u8) -> f32 {
    let taken = match buttons {
        0 => 4.0,
        1 => BUTTON + 10.0,
        _ => BUTTON * 2.0 + APART + 10.0,
    };

    inside - 10.0 - SIGN - 12.0 - EDGE - taken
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

/// How the text of an entry fits into the list.
struct Fit {
    lines: Vec<String>,
    tall: f32,
}

fn fit(c: &Scheme, clip: &Clip, inside: f32, one: f32) -> Fit {
    let wide = words_width(inside, u8::from(clip.pinned));

    let lines = broken(&preview(&clip.text), |words| ui::width_of(&text(words, BODY, c.on_surface)) <= wide);

    Fit { tall: one * lines.len() as f32, lines }
}

/// The lines a text has when each takes as many words as fit. The third holds all that is left.
fn broken(words: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    const MOST: usize = 3;

    let mut lines: Vec<String> = Vec::new();

    for part in parted(words, &fits).split('\n') {
        let mut line = String::new();

        for word in part.split(' ') {
            let longer = if line.is_empty() { String::from(word) } else { format!("{line} {word}") };

            if line.is_empty() || fits(&longer) {
                line = longer;
            } else {
                lines.push(std::mem::replace(&mut line, String::from(word)));
            }
        }

        lines.push(line);
    }

    if lines.len() > MOST {
        let rest = lines.split_off(MOST - 1).join(" ");

        lines.push(rest);
    }

    lines
}

fn line(c: &Scheme) -> f32 {
    ui::height_of(&text("x", BODY, c.on_surface))
}

#[derive(Default)]
struct Fits {
    /// The height of a line and the width of the list these are for.
    holds: (f32, f32),
    known: HashMap<(u64, bool), Rc<Fit>>,
}

thread_local! {
    /// The text of every entry, which takes long to find out for thousands of them.
    static FITS: RefCell<Fits> = RefCell::default();
}

/// How long one frame may spend on finding them out.
const PATIENCE: Duration = Duration::from_millis(3);

/// The height of every entry, and whether that is known of all of them yet. The rest, which is far
/// down, counts as one line until its turn comes.
fn heights_of(c: &Scheme, list: &[&Clip], inside: f32) -> (Vec<f32>, bool) {
    let one = line(c);

    let began = Instant::now();

    let mut all = true;

    let around = |tall: f32| (tall + 16.0).max(SIGN + 16.0).ceil();

    let height = |clip: &&Clip| {
        if !clip.picture.is_empty() {
            return PICTURE + 16.0;
        }

        match fit_of(c, clip, inside, one, began.elapsed() < PATIENCE) {
            Some(fit) => around(fit.tall),
            None => {
                all = false;

                around(one)
            }
        }
    };

    (list.iter().map(height).collect(), all)
}

/// The same found out only once, and only if there is time for it now.
fn fit_of(c: &Scheme, clip: &Clip, inside: f32, one: f32, time: bool) -> Option<Rc<Fit>> {
    FITS.with_borrow_mut(|fits| {
        if fits.holds != (one, inside) {
            *fits = Fits { holds: (one, inside), known: HashMap::new() };
        }

        if let Some(known) = fits.known.get(&(clip.id, clip.pinned)) {
            return Some(Rc::clone(known));
        }

        time.then(|| {
            let fit = Rc::new(fit(c, clip, inside, one));

            fits.known.insert((clip.id, clip.pinned), Rc::clone(&fit));

            fit
        })
    })
}

fn row(c: &Scheme, clip: &Clip, id: &str, height: f32, selected: bool, on: bool, inside: f32) -> Rectangle {
    let fill = motion::color(&format!("{id} fill"), if selected { c.secondary_container } else { ui::surface::inner(c.surface_container_high) });
    let ink = if selected { c.on_secondary_container } else { c.on_surface };

    // the buttons come in from the end, and the words make room for them as they do
    let on = glide(format!("{id} on"), if on { 1.0 } else { 0.0 }, STEADY);

    let mut layers: Items = Vec::new();

    if let Some(path) = clip.path() {
        let picture = Rectangle::new().width(inside - 16.0).height(PICTURE).radius(12.0);

        // the darker ground is there until the picture is loaded
        let picture = picture.fill(c.surface_container_highest).child(picture_of(path, inside - 16.0));

        layers.push(Box::new(ui::at(8.0, 8.0, picture)));
    } else {
        layers.push(Box::new(ui::at(10.0, (height - SIGN) / 2.0, sign(c, clip, selected))));

        let (wide, narrow) = (words_width(inside, u8::from(clip.pinned)), words_width(inside, 2));

        let left = (wide + (narrow - wide) * on).round();

        if let Some(fit) = fit_of(c, clip, inside, line(c), true) {
            // lines that broke elsewhere whenever the pointer comes by would be nothing to read, so
            // each of them only ends earlier
            let words = fit.lines.iter().map(|line| Box::new(text(line.as_str(), BODY, ink).elide()) as Box<dyn Widget>);

            let words = Rectangle::new().width(left).height(fit.tall).child(Column::new(words.collect()).width(Parent));

            layers.push(Box::new(ui::at(10.0 + SIGN + 12.0, ((height - fit.tall) / 2.0).round(), words)));
        }
    }

    let up = ((height - TALL) / 2.0).round();
    let end = inside - edge(clip);

    let quiet = if selected { mix(c.secondary_container, c.on_secondary_container, 0.18) } else { c.secondary_container };

    let button = |part: &str, symbol: &str, (fill, ink): (Color, Color), place: f32, ends: (bool, bool)| {
        let id = format!("{id} {part}");

        let face = Rectangle::new().width(BUTTON).height(TALL).fill(ui::lit(&id, fill, ink)).align_child(Center, Center);

        let face = face.child(icon(symbol, 20.0, ink));

        Box::new(ui::at(place, up, ui::joined(face, ends, ui::squeezed(&id, TALL / 2.0, 10.0), INNER))) as Box<dyn Widget>
    };

    // a pinned one shows its pin at all times, and the bin comes out from under it
    let gone = (1.0 - on) * if clip.pinned { BUTTON + APART } else { (BUTTON + APART) * 2.0 + EDGE };

    if on > 0.0 {
        let place = end - BUTTON * 2.0 - APART + gone;

        layers.push(button("delete", icons::DELETE, (quiet, c.on_secondary_container), place.round(), (true, false)));
    }

    if clip.pinned {
        layers.push(button("pin", icons::KEEP, (c.primary, c.on_primary), end - BUTTON, (on == 0.0, true)));
    } else if on > 0.0 {
        layers.push(button("pin", icons::KEEP, (quiet, c.on_secondary_container), (end - BUTTON + gone).round(), (false, true)));
    }

    Rectangle::new().width(inside).height(height).fill(ui::lit(id, fill, ink)).clip().child(Stack::new(layers))
}

fn picture_of(path: std::path::PathBuf, wide: f32) -> Rectangle {
    Rectangle::new().width(wide).height(PICTURE).radius(12.0).fill(Image::cover(path).thumbnail(640, 240))
}

/// What an entry is, at its beginning.
fn sign(c: &Scheme, clip: &Clip, selected: bool) -> Rectangle {
    let sign = Rectangle::new().width(SIGN).height(SIGN).radius(12.0);

    let symbol = match kind_of(clip) {
        Kind::Color(code) => return sign.fill(Color::rgba((code >> 16) as u8, (code >> 8) as u8, code as u8, 255)),
        Kind::Link => icons::LINK,
        Kind::Files => icons::DESCRIPTION,
        _ => icons::SUBJECT,
    };

    sign.fill(if selected { c.primary } else { c.surface_container_highest })
        .align_child(Center, Center)
        .child(icon(symbol, 20.0, if selected { c.on_primary } else { c.on_surface_variant }))
}

fn choose(id: u64) {
    let order: Vec<u64> = {
        let clips = Clips::read();

        listed(&clips, &Shown::read()).iter().map(|index| clips.list[*index].id).collect()
    };

    Shown::write().kept = Some(order);

    // before the panel closes, since it may be pasted as soon as that is gone
    Clips::pick(id);

    Panels::close();
}

fn choose_selected() {
    if let Some(id) = selected() {
        choose(id);
    }
}

fn selected() -> Option<u64> {
    let clips = Clips::read();
    let shown = Shown::read();

    let order = listed(&clips, &shown);

    order.get(shown.selected.min(order.len().checked_sub(1)?)).map(|index| clips.list[*index].id)
}

pub fn key(key: Key) {
    let c = crate::theme::Theme::colors();

    let clips = Clips::read();

    let mut shown = Shown::write();

    let list: Vec<&Clip> = listed(&clips, &shown).iter().map(|index| &clips.list[*index]).collect();

    let Some(last) = list.len().checked_sub(1) else {
        return;
    };

    shown.selected = match key {
        Key::Down | Key::Tab => (shown.selected + 1).min(last),
        Key::Up | Key::BackTab => shown.selected.min(last).saturating_sub(1),
        _ => return,
    };

    // the selected one is always in view
    let (heights, _) = heights_of(&c, &list, WIDTH - super::inset() * 2.0);

    let top: f32 = heights[..shown.selected].iter().map(|height| height + ui::ROW_GAP).sum();

    scroll::reveal(LIST, top, top + heights[shown.selected]);

    // whoever goes on with the keys is not at the pointer, which lights up again as soon as it moves
    HAND.with_borrow_mut(|hand| hand.at = None);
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
    fn lines_take_the_words_that_fit() {
        let fits = |words: &str| words.len() <= 10;

        assert_eq!(broken("one", fits), ["one"]);
        assert_eq!(broken("one two three\nfour", fits), ["one two", "three", "four"]);

        // what does not get a line of its own stands in the last one, which ends in three points
        assert_eq!(broken("one two three four five six", fits), ["one two", "three four", "five six"]);
        assert_eq!(broken("one two\nthree\nfour\nfive six", fits), ["one two", "three", "four five six"]);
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

        let texts = |query: &str| found(&list, 0..3, query).iter().map(|index| list[*index].text.as_str()).collect::<Vec<_>>();

        assert_eq!(texts(""), ["Three", "one", "two"]);
        assert_eq!(texts("t"), ["Three", "two"]);
    }

    fn placed() -> Vec<Placed> {
        let row = |id, pinned, top| Placed { id, pinned, top, height: 52.0, edge: EDGE };

        vec![row(1, true, 0.0), row(2, false, 55.0), row(3, false, 110.0)]
    }

    #[test]
    fn a_click_finds_what_is_seen_there() {
        let rows = placed();

        let at = |x, y, offset, lit| hit(&rows, 400.0, offset, lit, Point { x, y });

        assert_eq!(at(20.0, 60.0, 0.0, None), Some((2, Part::Row)));
        assert_eq!(at(20.0, 60.0, 55.0, None), Some((3, Part::Row)));

        // between two of them, and after the last
        assert_eq!(at(20.0, 53.0, 0.0, None), Some((1, Part::Row)));
        assert_eq!(at(20.0, 54.0, 0.0, None), Some((2, Part::Row)));
        assert_eq!(at(20.0, 170.0, 0.0, None), None);

        // the buttons are at the end, and only there once they are seen
        assert_eq!(at(380.0, 81.0, 0.0, None), Some((2, Part::Row)));
        assert_eq!(at(380.0, 81.0, 0.0, Some(2)), Some((2, Part::Pin)));
        assert_eq!(at(345.0, 81.0, 0.0, Some(2)), Some((2, Part::Delete)));
        assert_eq!(at(345.0, 56.0, 0.0, Some(2)), Some((2, Part::Row)));

        // the pin of a pinned one always is, and stays where it is
        assert_eq!(at(380.0, 26.0, 0.0, None), Some((1, Part::Pin)));
        assert_eq!(at(345.0, 26.0, 0.0, None), Some((1, Part::Row)));
        assert_eq!(at(380.0, 26.0, 0.0, Some(1)), Some((1, Part::Pin)));
    }

    #[test]
    fn a_click_counts_for_what_was_pressed() {
        let rows = placed();

        let pressing = |x, y| press(&rows, 1, 400.0, 0.0, Point { x, y });
        let moving = |x, y| HAND.with_borrow_mut(|hand| hand.at = Some(Point { x, y }));

        // the list has gone on in the meantime
        pressing(20.0, 60.0);

        assert_eq!(let_go(&rows, 400.0, 55.0), Some((2, Part::Row)));
        assert_eq!(let_go(&rows, 400.0, 55.0), None);

        // the hand has moved, but not to another one
        pressing(20.0, 60.0);
        pressing(60.0, 70.0);

        assert_eq!(let_go(&rows, 400.0, 0.0), Some((2, Part::Row)));

        pressing(20.0, 60.0);
        moving(20.0, 120.0);

        assert_eq!(let_go(&rows, 400.0, 0.0), None);

        // one that was never let go of is not what is clicked next
        pressing(20.0, 60.0);
        moving(20.0, 120.0);
        pressing(20.0, 120.0);

        assert_eq!(let_go(&rows, 400.0, 0.0), Some((3, Part::Row)));
    }

    #[test]
    fn more_letters_leave_some_out() {
        let mut clips = Clips::of(vec![clip("one"), clip("tone"), clip("two")]);

        let listed = |clips: &Clips, query: &str| listed(clips, &Shown::of(String::from(query)));

        assert_eq!(*listed(&clips, ""), [0, 1, 2]);
        assert_eq!(*listed(&clips, "o"), [0, 1, 2]);
        assert_eq!(*listed(&clips, "on"), [0, 1]);
        assert_eq!(*listed(&clips, "t"), [1, 2]);

        clips.list.remove(0);
        clips.turn += 1;

        assert_eq!(*listed(&clips, "t"), [0, 1]);
    }

    #[test]
    fn what_is_chosen_stays_where_it_is_until_the_panel_is_gone() {
        let list = [1, 2, 3].map(|id| Clip { id, text: format!("text {id}"), ..Default::default() });

        let mut clips = Clips::of(list.to_vec());
        let mut shown = Shown::of(String::new());

        let ids = |clips: &Clips, shown: &Shown| listed(clips, shown).iter().map(|index| clips.list[*index].id).collect::<Vec<_>>();

        assert_eq!(ids(&clips, &shown), [1, 2, 3]);

        shown.kept = Some(ids(&clips, &shown));

        // the last one goes to the top, and something new comes in
        let last = clips.list.remove(2);

        clips.list.insert(0, last);
        clips.list.insert(0, Clip { id: 4, ..Default::default() });
        clips.turn += 1;

        assert_eq!(ids(&clips, &shown), [1, 2, 3]);
        assert_eq!(ids(&clips, &Shown::of(String::new())), [4, 3, 1, 2]);
    }
}
