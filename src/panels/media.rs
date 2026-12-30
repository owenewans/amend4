//! The player: the cover behind everything, lyrics in large letters that are followed to the word,
//! and the buttons. The desktop widget and the panel are the same card.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use amane::{
    Center, Color, Column, End, Full, Image, Pointer, Rectangle, Row, Stack, Start, Weight, Widget, children,
};

use crate::config::{Mode, Settings, WidgetKind};
use crate::i18n::t;
use crate::services::player::{Media, Repeat};
use crate::services::track::{Line, Playhead, Track, time_text};
use crate::theme::{Scheme, alpha, blend, luminance};
use crate::ui::motion::{self, glide, spring};
use crate::ui::shapes::{Form, Wave, wavy_line};
use crate::ui::{self, BODY, Items, SMALL, TITLE, at, icons, squeezed, strong, tap, text};

pub const WIDTH: f32 = 400.0;

/// Around everything on the card in the desktop. The panel follows the settings.
const PADDING: f32 = 12.0;

const COVER: f32 = 64.0;
const SEEK: f32 = 20.0;
const BUTTONS: f32 = 48.0;
const GAP: f32 = 10.0;
const PLAYERS: f32 = 32.0;

/// The card without its padding and without lyrics.
const BASE: f32 = COVER + GAP + SEEK + GAP + BUTTONS;

/// The height of the desktop card, and what lyrics add to it.
pub const SHORT: f32 = BASE + PADDING * 2.0;
pub const SOME: f32 = GAP + 76.0;
const MANY: f32 = GAP + 248.0;

/// How much of the lyrics a card shows.
#[derive(Clone, Copy, PartialEq)]
pub enum Lines {
    /// This line and the next.
    Some,
    /// The lines around this one, too.
    Many,
}

/// How lyrics are set.
struct Type {
    size: f32,
    /// The height of a row, and the space after a line of one or more rows.
    row: f32,
    gap: f32,
    /// Where the line being sung stands.
    top: f32,
}

impl Lines {
    fn set(self) -> Type {
        match self {
            Lines::Some => Type { size: 20.0, row: 26.0, gap: 10.0, top: 2.0 },
            Lines::Many => Type { size: 27.0, row: 35.0, gap: 15.0, top: 52.0 },
        }
    }
}

pub fn view(c: &Scheme) -> Rectangle {
    let media = Media::read();

    if media.title().is_empty() {
        let title = t("Nothing is playing", "Ничего не играет");

        return ui::sheet(c, WIDTH, 176.0, 16.0).child(ui::empty(c, icons::MUSIC_NOTE, title, ""));
    }

    let several = media.players.iter().filter(|player| !player.title().is_empty()).count() > 1;

    let padding = super::inset();

    let height = padding * 2.0
        + BASE
        + if Track::read().lyrics.is_empty() { 0.0 } else { MANY }
        + if several { PLAYERS + GAP } else { 0.0 };

    let width = WIDTH + 20.0;

    let height = glide("media panel", height, motion::STEADY).round();

    card(c, "panel", (width, height), Lines::Many, true, padding)
        .border(1.0, ui::rim(c))
        .on_hover(|_| motion::set_hovered("", true))
        .on_click(|_| {})
}

thread_local! {
    /// The colours the player had with the cover before this one, and the ones it has now.
    static COLORS: RefCell<HashMap<&'static str, (String, Scheme, Scheme)>> = RefCell::default();
}

/// The colours of the cover, or the ones of the shell when they are not wanted.
fn colors(c: &Scheme, track: &Track, place: &'static str) -> Scheme {
    let config = &Settings::read().config;

    let own = config.widgets.iter().find(|placement| place == "desk" && placement.kind == WidgetKind::Media).and_then(|placement| placement.mode);
    let mode = own.unwrap_or(config.theme.mode);

    let of_cover = track.colors.filter(|_| config.cover_colors && config.theme.scheme.is_empty());

    let target = match (of_cover, mode) {
        (Some((dark, _)), Mode::Dark) => dark,
        (Some((_, light)), Mode::Light) => light,
        (None, _) => *c,
    };

    let key = format!("{:?} {:?} {}", mode, track.cover, of_cover.is_some());

    let part = motion::fresh(&format!("cover colors {place}"), &key);

    COLORS.with_borrow_mut(|known| {
        let (from, now) = match known.remove(place) {
            Some((last, from, _)) if last == key => (from, target),
            Some((_, _, before)) => (before, target),
            None => (target, target),
        };

        known.insert(place, (key, from, now));

        blend(from, now, part)
    })
}

/// The played part ripples while the song goes on, unless nobody is there to see it.
pub fn card(
    c: &Scheme,
    place: &'static str,
    (width, height): (f32, f32),
    lines: Lines,
    seen: bool,
    padding: f32,
) -> Rectangle {
    let media = Media::read();
    let track = Track::read();
    let playhead = Playhead::read();

    let c = &colors(c, &track, place);

    let playing = media.playing();
    let inside = width - padding * 2.0;

    // between two seconds only the eye can tell, so the exact place is only worked out for it
    let position = if seen && playing { media.position() } else { playhead.position };
    let time = motion::seconds(seen && playing);

    let mut parts: Items = Vec::new();
    let mut top = padding;

    let mut put = |top: f32, part: Rectangle| parts.push(Box::new(at(padding, top, part)));

    put(top, header(c, &media, &track, inside));

    top += COVER + GAP;

    let players: Vec<(String, String)> = media
        .players
        .iter()
        .filter(|player| !player.title().is_empty())
        .map(|player| (String::from(player.name()), player.identity.clone()))
        .collect();

    if lines == Lines::Many && players.len() > 1 {
        let active = media.active().map(|player| String::from(player.name())).unwrap_or_default();

        put(top, choice(c, &players, &active, inside));

        top += PLAYERS + GAP;
    }

    let bottom = height - padding - BUTTONS;

    put(bottom - GAP - SEEK, seek(c, place, &playhead, position, inside, playing.then_some(time)));
    put(bottom, buttons(c, place, &media, inside));

    let room = bottom - GAP - SEEK - GAP - top;

    // the number of lines changes all the time, so they come after everything that can be pressed
    if room > 20.0 && !track.lyrics.is_empty() {
        let song = format!("{} {}", media.title(), media.artist());

        let words = lyrics(c, place, &song, &track.lyrics, (position, playhead.length), (inside, room), lines);

        put(top, words);
    }

    let mut layers: Items = Vec::new();

    let fill = ui::surface::paint(c, c.surface_container);

    match &track.cover {
        Some(path) if Settings::read().config.cover_back => {
            let new = motion::fresh(&format!("{place} cover back"), &path.to_string_lossy());

            // nothing sharp is left of it, so a few pixels are enough
            let picture = Rectangle::new().width(width).height(height).fill(Image::cover(path).thumbnail(72, 72).blurred(6));

            let veil = if luminance(c.surface) > 0.5 { 0.8 } else { 0.72 };

            layers.push(Box::new(Rectangle::new().width(width).height(height).fill(c.surface_container)));
            layers.push(Box::new(picture.opacity(new)));
            layers.push(Box::new(Rectangle::new().width(width).height(height).fill(alpha(c.surface_container_lowest, veil))));
        }
        _ => layers.push(Box::new(Rectangle::new().width(width).height(height).fill(fill))),
    }

    layers.extend(parts);

    Rectangle::new().width(width).height(height).radius(ui::SHEET).clip().child(Stack::new(layers).width(width).height(height))
}

fn header(c: &Scheme, media: &Media, track: &Track, width: f32) -> Rectangle {
    let cover: Rectangle = match &track.cover {
        Some(path) => Rectangle::new().width(COVER).height(COVER).radius(ui::corner()).fill(Image::cover(path).thumbnail(192, 192)),
        None => ui::badge(icons::MUSIC_NOTE, Form::Cookie(9), COVER, c.secondary_container, c.on_secondary_container),
    };

    let title = if media.title().is_empty() { t("Player", "Плеер") } else { media.title() };

    let mut words: Items = vec![Box::new(text(title, TITLE + 1.0, c.on_surface).weight(Weight::Bold).elide())];

    if !media.artist().is_empty() {
        words.push(Box::new(strong(media.artist(), BODY, c.on_surface_variant).elide()));
    }

    let new = motion::fresh("player title", title);

    let left = width - COVER - 14.0;

    let words = Rectangle::new()
        .width(left)
        .height(COVER)
        .align_child(Start, Center)
        .opacity(new)
        .translate(0.0, (1.0 - new) * 10.0)
        .child(Column::new(words).gap(2.0).width(left));

    Rectangle::new().width(width).height(COVER).child(Row::new(children![cover, words]).gap(14.0).align(Center))
}

/// Which of several players is shown.
fn choice(c: &Scheme, players: &[(String, String)], active: &str, width: f32) -> Rectangle {
    const JOINT: f32 = ui::ROW_GAP;

    let count = players.len().min(4);

    let each = ((width - JOINT * (count - 1) as f32) / count as f32).floor();

    let cells = players.iter().take(count).enumerate().map(|(index, (name, identity))| {
        let id = format!("player {name}");
        let on = name == active;

        let round = spring(format!("{id} round"), if on { 1.0 } else { 0.0 });

        let fill = motion::color(&id, if on { c.secondary_container } else { alpha(c.surface_container_highest, 0.7) });
        let ink = if on { c.on_secondary_container } else { c.on_surface_variant };

        let label = strong(if identity.is_empty() { name.as_str() } else { identity.as_str() }, SMALL, ink);

        let label = if ui::width_of(&label) > each - 20.0 { label.elide() } else { label };

        let cell = Rectangle::new()
            .width(each)
            .height(PLAYERS)
            .fill(ui::lit(&id, fill, c.on_surface))
            .padding(amane::Padding { left: 10.0, right: 10.0, ..Default::default() })
            .align_child(Center, Center)
            .child(label);

        let cell = ui::joined(cell, (index == 0, index + 1 == count), ui::corner(), squeezed(&id, ui::INNER + (ui::corner() - ui::INNER) * round, 4.0));

        let name = name.clone();

        Box::new(tap(cell, &id, move || Media::pick(&name))) as Box<dyn Widget>
    });

    Rectangle::new().width(width).height(PLAYERS).child(Row::new(cells.collect()).gap(JOINT))
}

fn seek(c: &Scheme, place: &'static str, playhead: &Playhead, position: Duration, width: f32, wave: Option<f32>) -> Rectangle {
    let length = playhead.length;

    let part = if length.is_zero() { 0.0 } else { position.as_secs_f32() / length.as_secs_f32() };

    let track = ui::Track { height: 8.0, front: c.primary, back: alpha(c.on_surface, 0.16), symbol: None, wave, wheel: true };

    let id = if place == "panel" { "seek panel" } else { "seek desk" };

    // a live stream has no end to show or to go to
    if length.is_zero() {
        return Rectangle::new().width(width).height(SEEK).child(ui::slider_with(id, 0.0, width, track, |_| {}));
    }

    let time = |time: Duration| strong(time_text(time), SMALL, c.on_surface_variant);

    let (now, end) = (time(position), time(length));

    // as wide as the longest it gets, or the slider would change its length every second
    let side = ui::width_of(&time(length)).max(28.0) + 8.0;

    let label = || Rectangle::new().width(side).height(SEEK);

    Rectangle::new().width(width).height(SEEK).child(
        Row::new(children![
            label().align_child(Start, Center).child(now),
            ui::slider_with(id, part, width - side * 2.0, track, seek_soon),
            label().align_child(End, Center).child(end),
        ])
        .align(Center),
    )
}

/// One group from edge to edge: a held button takes a little room from the large one.
fn buttons(c: &Scheme, place: &str, media: &Media, width: f32) -> Rectangle {
    const JOINT: f32 = ui::ROW_GAP;
    const SIDE: f32 = 54.0;
    const GROWS: f32 = 10.0;

    let playing = media.playing();

    let (shuffle, repeat) = media.active().map_or((None, None), |player| (player.shuffle, player.repeat));

    let back = alpha(c.surface_container_highest, 0.75);

    let mut sides: Vec<(&str, &str, bool, Box<dyn Fn()>)> = Vec::new();

    if let Some(on) = shuffle {
        sides.push(("shuffle", icons::SHUFFLE, on, Box::new(move || Media::shuffle(!on))));
    }

    sides.push(("previous", icons::SKIP_PREVIOUS, false, Box::new(Media::previous)));

    let before = sides.len();

    sides.push(("next", icons::SKIP_NEXT, false, Box::new(Media::next)));

    if let Some(repeat) = repeat {
        let (symbol, next) = match repeat {
            Repeat::Off => (icons::REPEAT, Repeat::All),
            Repeat::All => (icons::REPEAT, Repeat::One),
            Repeat::One => (icons::REPEAT_ONE, Repeat::Off),
        };

        sides.push(("repeat", symbol, repeat != Repeat::Off, Box::new(move || Media::repeat(next))));
    }

    let count = sides.len();

    let grown: f32 = sides.iter().map(|(name, ..)| GROWS * motion::pressed(&format!("{place} {name}"))).sum();

    let large = width - count as f32 * (SIDE + JOINT) - grown;

    let mut row: Items = Vec::new();

    for (index, (name, symbol, on, action)) in sides.into_iter().enumerate() {
        if index == before {
            row.push(Box::new(play(c, place, playing, large)));
        }

        let id = format!("{place} {name}");

        let round = spring(format!("{id} round"), if on { 1.0 } else { 0.0 });

        let fill = motion::color(&id, if on { c.secondary_container } else { back });
        let ink = if on { c.on_secondary_container } else { c.on_surface };

        let button = Rectangle::new()
            .width((SIDE + GROWS * motion::pressed(&id)).max(1.0))
            .height(BUTTONS)
            .fill(ui::lit(&id, fill, c.on_surface))
            .align_child(Center, Center)
            .child(ui::icon(symbol, 24.0, ink));

        let outer = ui::corner();
        let inner = squeezed(&id, ui::INNER + (outer - ui::INNER) * round, 4.0);

        let button = ui::joined(button, (index == 0, index + 1 == count), squeezed(&id, outer, 10.0), inner);

        row.push(Box::new(tap(button, &id, action)));
    }

    Rectangle::new().width(width).height(BUTTONS).child(Row::new(row).gap(JOINT))
}

/// Square while a song plays and round while it waits.
fn play(c: &Scheme, place: &str, playing: bool, width: f32) -> Rectangle {
    let id = format!("{place} play");

    let shape = spring(format!("{id} shape"), if playing { ui::corner() } else { BUTTONS / 2.0 });

    let button = Rectangle::new()
        .width(width.max(1.0))
        .height(BUTTONS)
        .radius(squeezed(&id, shape, 10.0))
        .fill(ui::lit(&id, c.primary, c.on_primary))
        .align_child(Center, Center)
        .child(ui::icon(if playing { icons::PAUSE } else { icons::PLAY_ARROW }, 30.0, c.on_primary));

    tap(button, &id, Media::play_pause)
}

/// A line of the lyrics broken into rows that fit the card.
struct Laid {
    rows: Vec<(String, f32)>,
    top: f32,
    tall: f32,
}

/// The lyrics of one song at one width.
struct Page {
    song: String,
    lines: Vec<Laid>,
    /// Seconds for a letter.
    pace: f32,
}

thread_local! {
    static PAGES: RefCell<Vec<(&'static str, Page)>> = const { RefCell::new(Vec::new()) };
}

/// Breaks words into rows no wider than `width`.
pub fn broken(words: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<(String, f32)> {
    let mut rows: Vec<(String, f32)> = Vec::new();

    for word in words.split_whitespace() {
        if let Some((row, wide)) = rows.last_mut() {
            let longer = format!("{row} {word}");
            let size = measure(&longer);

            if size <= width {
                (*row, *wide) = (longer, size);

                continue;
            }
        }

        rows.push((String::from(word), measure(word)));
    }

    rows
}

fn lay(lines: &[Line], width: f32, set: &Type) -> Vec<Laid> {
    let measure = |words: &str| ui::width_of(&text(words, set.size, Color::BLACK).weight(Weight::Bold));

    let mut top = 0.0;

    lines
        .iter()
        .map(|line| {
            let rows = broken(&line.text, width, measure);

            let tall = rows.len().max(1) as f32 * set.row;

            let laid = Laid { rows, top, tall };

            top += tall + set.gap;

            laid
        })
        .collect()
}

/// How long a letter takes in a song: what it is for the line in the middle of them all.
fn pace(lines: &[Line]) -> f32 {
    let mut each: Vec<f32> = lines
        .windows(2)
        .filter_map(|pair| {
            let letters = pair[0].text.chars().count();

            (letters >= 6).then(|| pair[1].at.saturating_sub(pair[0].at).as_secs_f32() / letters as f32)
        })
        .collect();

    each.sort_by(f32::total_cmp);

    each.get(each.len() / 2).map_or(0.09, |middle| middle.clamp(0.03, 0.25))
}

/// How long the words of a line take: until just before the next one begins, unless there is so much
/// time left after them that music has to be playing in between.
fn sung_in(words: &str, until_next: Duration, pace: f32) -> Duration {
    let whole = until_next.as_secs_f32();

    let whole = whole - (whole * 0.08).min(0.2);

    let usual = 0.5 + pace * words.chars().count() as f32;

    let time = if whole > usual * 2.0 + 2.0 { usual * 1.4 } else { whole };

    Duration::from_secs_f32(time.max(0.2))
}

/// The line being sung stays in its place and fills up with the voice. The others follow it one
/// after the other, as if they hung on it.
fn lyrics(
    c: &Scheme,
    place: &'static str,
    song: &str,
    lines: &[Line],
    (position, length): (Duration, Duration),
    (width, height): (f32, f32),
    kind: Lines,
) -> Rectangle {
    let set = kind.set();

    let key = format!("{song} {} {width}", lines.len());

    PAGES.with_borrow_mut(|pages| {
        if pages.iter().any(|(known, page)| *known == place && page.song == key) {
            return;
        }

        motion::forget_all(&format!("lyric {place} "));

        pages.retain(|(known, _)| *known != place);
        pages.push((place, Page { song: key.clone(), lines: lay(lines, width, &set), pace: pace(lines) }));
    });

    let current = lines.partition_point(|line| line.at <= position).checked_sub(1);

    let mut shown: Items = Vec::new();

    PAGES.with_borrow(|pages| {
        let Some((_, page)) = pages.iter().find(|(known, _)| *known == place) else {
            return;
        };

        let from = page.lines.get(current.unwrap_or(0)).map_or(0.0, |line| line.top);

        for (index, laid) in page.lines.iter().enumerate() {
            let away = index as i64 - current.unwrap_or(0) as i64;

            // far lines are neither seen nor moved
            if !(-6..=12).contains(&away) {
                continue;
            }

            let id = format!("lyric {place} {index}");

            let slow = 360 + 60 * away.clamp(0, 6) as u64;

            let y = glide(format!("{id} y"), set.top + laid.top - from, slow);

            if y > height || y + laid.tall < 0.0 {
                continue;
            }

            let now = current == Some(index);

            // what has been sung goes, what comes is there already
            let bright = glide(format!("{id} bright"), if now { 1.0 } else if away < 0 { 0.3 } else { 0.5 }, 280);

            // a row fades out before the edge would cut it
            let seen = |top: f32| {
                let inside = (y + top + set.row).min(height - y - top) / set.row;

                ((inside - 0.6) / 0.4).clamp(0.0, 1.0)
            };

            let next = lines.get(index + 1).map_or(length, |next| next.at);

            let body: Rectangle = if laid.rows.is_empty() {
                pause(c, &lines[index], next, position, now, set.row, bright).opacity(seen(0.0))
            } else {
                let part = if now {
                    let time = sung_in(&lines[index].text, next.saturating_sub(lines[index].at), page.pace);

                    (position.saturating_sub(lines[index].at).as_secs_f32() / time.as_secs_f32()).min(1.0)
                } else {
                    0.0
                };

                words(c, laid, part, now, bright, &set, width, seen)
            };

            let at = lines[index].at;

            let line = Rectangle::new().width(width).height(laid.tall).translate(0.0, y).child(body);

            let line = if length.is_zero() {
                line
            } else {
                line.cursor(Pointer).on_click(move |_| Media::seek(at.as_secs_f32() / length.as_secs_f32()))
            };

            shown.push(Box::new(line));
        }
    });

    Rectangle::new().width(width).height(height).clip().child(Stack::new(shown).width(width).height(height))
}

#[allow(clippy::too_many_arguments)]
fn words(
    c: &Scheme,
    laid: &Laid,
    part: f32,
    now: bool,
    bright: f32,
    set: &Type,
    width: f32,
    seen: impl Fn(f32) -> f32,
) -> Rectangle {
    let whole: f32 = laid.rows.iter().map(|(_, wide)| wide).sum();

    let mut sung = part * whole;

    let mut rows: Items = Vec::new();

    for (index, (row, wide)) in laid.rows.iter().enumerate() {
        let top = index as f32 * set.row;

        let line = |ink: Color| text(row.as_str(), set.size, ink).weight(Weight::Bold);

        // while it is sung the rest of the line waits in the light of the ones after it
        let rest = if now { 0.5 } else { bright };

        let place = Rectangle::new().width(width).height(set.row).translate(0.0, top).align_child(Start, Center);

        rows.push(Box::new(place.child(line(alpha(c.on_surface, rest * seen(top))))));

        let filled = sung.clamp(0.0, *wide);

        sung -= wide;

        if now && filled > 0.5 {
            let front = Rectangle::new().width(filled).height(set.row).clip().align_child(Start, Center).translate(0.0, top);

            rows.push(Box::new(front.child(line(alpha(c.primary, seen(top))))));
        }
    }

    Rectangle::new().width(width).height(laid.tall).child(Stack::new(rows))
}

/// Music without words: a wave that runs towards the next line.
fn pause(c: &Scheme, line: &Line, next: Duration, position: Duration, now: bool, tall: f32, bright: f32) -> Rectangle {
    const WIDE: f32 = 120.0;

    let whole = next.saturating_sub(line.at).as_secs_f32().max(0.1);
    let part = if now { (position.saturating_sub(line.at).as_secs_f32() / whole).clamp(0.0, 1.0) } else { 0.0 };

    let done = if part > 0.05 { WIDE * part + 6.0 } else { 0.0 };

    let back = Rectangle::new()
        .width((WIDE - done).max(0.0))
        .height(6.0)
        .radius(Full)
        .fill(alpha(c.on_surface, 0.22 * (0.4 + bright)))
        .translate(done, (tall - 6.0) / 2.0);

    let mut layers: Items = vec![Box::new(back)];

    if part > 0.05 {
        let wave = Wave { stroke: 6.0, swing: 3.0, length: 24.0, phase: position.as_secs_f32() * 0.8 % 1.0 };

        layers.push(Box::new(wavy_line(WIDE * part, tall, wave, c.primary)));
    }

    Rectangle::new().width(WIDE).height(tall).child(Stack::new(layers))
}

/// Seeks once the slider has rested, because players stutter when they are asked on every pixel.
fn seek_soon(part: f32) {
    use std::sync::atomic::{AtomicU32, Ordering};

    static LATEST: AtomicU32 = AtomicU32::new(0);

    LATEST.store(part.to_bits(), Ordering::Relaxed);

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));

        if LATEST.load(Ordering::Relaxed) == part.to_bits() {
            Media::seek(part);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_broken_between_words() {
        // every letter is ten wide
        let rows = |words: &str| {
            broken(words, 100.0, |words| words.chars().count() as f32 * 10.0).into_iter().map(|(row, _)| row).collect::<Vec<_>>()
        };

        assert_eq!(rows("sharp edges have consequences"), ["sharp", "edges have", "consequences"]);
        assert_eq!(rows("one two"), ["one two"]);
        assert!(rows("  ").is_empty());
    }

    #[test]
    fn a_line_ends_just_before_the_next() {
        let time = |words: &str, seconds: f32| sung_in(words, Duration::from_secs_f32(seconds), 0.08).as_secs_f32();

        assert!((time("a very long line that takes its time", 1.0) - 0.92).abs() < 0.01);
        assert!((time("sharp edges have consequences", 5.0) - 4.8).abs() < 0.01);

        // the music goes on without words
        assert!(time("oh", 20.0) < 2.0);
    }

    #[test]
    fn the_pace_is_that_of_most_lines() {
        let line = |at: f32, text: &str| Line { at: Duration::from_secs_f32(at), text: String::from(text) };

        let lines = [line(0.0, "0123456789"), line(1.0, "0123456789"), line(2.0, "0123456789"), line(40.0, "end")];

        assert!((pace(&lines) - 0.1).abs() < 0.001);
        assert_eq!(pace(&[]), 0.09);
    }
}
