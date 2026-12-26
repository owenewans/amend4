//! The player card: cover, synced lyrics, seeking. The desktop widget and the panel are the same card.

use amane::{
    Center, Column, Image, Media, Parent, Rectangle, Row, Service, Stack, Start, Weight, Widget, children,
};

use crate::i18n::t;
use crate::services::track::{self, Playhead, Track, time_text};
use crate::theme::{Scheme, alpha};
use crate::ui::motion::{self, STEADY, glide, spring};
use crate::ui::shapes::Form;
use crate::ui::{self, BODY, Items, Look, SMALL, TITLE, icons, squeezed, strong, surface, tap, text};

pub const WIDTH: f32 = 400.0;

/// The card without lyrics, and what they add on the desktop and in the panel.
pub const SHORT: f32 = PADDING * 2.0 + COVER + 10.0 + SKIP;
pub const SOME: f32 = 10.0 + SMALL_LINE * 2.0;
const MANY: f32 = 10.0 + LARGE_LINE * 5.0;

const PADDING: f32 = 16.0;
const COVER: f32 = 76.0;
const PLAY: f32 = 60.0;
const SKIP: f32 = 40.0;

const SMALL_LINE: f32 = 26.0;
const LARGE_LINE: f32 = 32.0;

/// How much of the lyrics a card shows.
#[derive(Clone, Copy, PartialEq)]
pub enum Lines {
    /// This line and the next.
    Some,
    /// The lines around this one, too.
    Many,
}

pub fn view(c: &Scheme) -> Rectangle {
    if Media::read().title().is_empty() {
        let title = t("Nothing is playing", "Ничего не играет");

        return ui::sheet(c, WIDTH, 176.0, 16.0).child(ui::empty(c, icons::MUSIC_NOTE, title, ""));
    }

    let height = SHORT + if Track::read().lyrics.is_empty() { 0.0 } else { MANY };

    card(c, (WIDTH, glide("media panel", height, STEADY)), Lines::Many, true)
        .fill(surface::paint(c, c.surface_container_low))
        .border(1.0, ui::rim(c))
        .on_hover(|_| ui::motion::set_hovered("", true))
        .on_click(|_| {})
}

/// The played part ripples while the song goes on, unless nobody is there to see it.
pub fn card(c: &Scheme, (width, height): (f32, f32), lines: Lines, seen: bool) -> Rectangle {
    let media = Media::read();
    let track = Track::read();
    let playhead = Playhead::read();

    let playing = media.playing();

    let cover: Rectangle = match &track.cover {
        Some(path) => {
            Rectangle::new().width(COVER).height(COVER).radius(20.0).fill(Image::cover(path).thumbnail(228, 228))
        }
        None => ui::badge(icons::MUSIC_NOTE, Form::Cookie(9), COVER, c.secondary_container, c.on_secondary_container),
    };

    let title = if media.title().is_empty() { t("Player", "Плеер") } else { media.title() };

    let mut words: Items = vec![Box::new(strong(title, TITLE, c.on_surface).elide())];

    if !media.artist().is_empty() {
        words.push(Box::new(text(media.artist(), BODY, c.on_surface_variant).elide()));
    }

    if !playhead.length.is_zero() {
        let time = format!("{} / {}", time_text(playhead.position), time_text(playhead.length));

        words.push(Box::new(text(time, SMALL, c.on_surface_variant)));
    }

    // square while a song plays and round while it waits
    let shape = spring("play shape", if playing { 18.0 } else { PLAY / 2.0 });

    let play = Rectangle::new()
        .width(PLAY)
        .height(PLAY)
        .radius(squeezed("media play", shape, 12.0))
        .fill(c.primary)
        .align_child(Center, Center)
        .child(ui::icon(if playing { icons::PAUSE } else { icons::PLAY_ARROW }, 32.0, c.on_primary));

    let header = Row::new(children![
        cover,
        ui::fill_width(COVER).align_child(Start, Center).child(Column::new(words).gap(2.0).width(Parent)),
        tap(play, "media play", Media::play_pause),
    ])
    .gap(14.0)
    .align(Center)
    .width(Parent);

    let mut parts: Items = vec![Box::new(header), Box::new(ui::space(1.0, 10.0))];

    let inside = width - PADDING * 2.0;
    let room = height - SHORT - 10.0;

    if room > 20.0 && !track.lyrics.is_empty() {
        parts.push(Box::new(lyrics(c, &track, &playhead, (inside, room), lines)));
        parts.push(Box::new(ui::space(1.0, 10.0)));
    }

    let part = if playhead.length.is_zero() { 0.0 } else { playhead.position.as_secs_f32() / playhead.length.as_secs_f32() };

    let seek = ui::Track {
        height: 6.0,
        front: c.primary,
        back: c.surface_container_highest,
        symbol: None,
        wave: playing.then(|| motion::seconds(seen)),
    };

    parts.push(Box::new(
        Row::new(children![
            ui::icon_button(c, "media previous", icons::SKIP_PREVIOUS, SKIP, Look::Plain, Media::previous),
            ui::slider_with("seek", part, inside - SKIP * 2.0 - 16.0, seek, seek_soon),
            ui::icon_button(c, "media next", icons::SKIP_NEXT, SKIP, Look::Plain, Media::next),
        ])
        .gap(8.0)
        .align(Center),
    ));

    Rectangle::new()
        .width(width)
        .height(height)
        .radius(28.0)
        .fill(surface::paint(c, c.surface_container))
        .clip()
        .padding(PADDING)
        .child(Column::new(parts).width(Parent))
}

/// The line being sung stays in its place as the rest scrolls by.
fn lyrics(c: &Scheme, track: &Track, playhead: &Playhead, (width, height): (f32, f32), lines: Lines) -> Rectangle {
    let (line, size, before) = match lines {
        Lines::Some => (SMALL_LINE, 16.0, 0.0),
        Lines::Many => (LARGE_LINE, 16.0, 2.0),
    };

    // before the first line there is nothing to sing yet, but something to look forward to
    let current = playhead.line.map_or(0.0, |line| line as f32);

    let scrolled = glide(format!("lyrics {line}"), current, 320);

    let mut shown: Vec<Box<dyn Widget>> = Vec::new();

    for (index, words) in track.lyrics.iter().enumerate() {
        let away = index as f32 - scrolled;

        let y = (before + away) * line;

        if y < -line || y > height {
            continue;
        }

        let sung = if playhead.line.is_some() { (1.0 - away.abs().min(1.0)).max(0.0) } else { 0.0 };

        // fades towards the top and the bottom instead of being cut
        let edge = match lines {
            Lines::Some => (1.0 + (y / line).min(0.0)).clamp(0.0, 1.0),
            Lines::Many => (1.0 - away.abs() / 3.2).clamp(0.0, 1.0),
        };

        let ink = alpha(crate::theme::mix(c.on_surface_variant, c.primary, sung), (0.72 + 0.28 * sung) * edge.sqrt());

        let words = if words.text.is_empty() { "♪" } else { words.text.as_str() };

        shown.push(Box::new(
            Rectangle::new()
                .width(width)
                .height(line)
                .align_child(Start, Center)
                .translate(0.0, y)
                .child(text(words, size, ink).weight(Weight::Medium).elide()),
        ));
    }

    Rectangle::new().width(width).height(height).clip().child(Stack::new(shown))
}

/// Seeks once the slider has rested, because players stutter when they are asked on every pixel.
fn seek_soon(part: f32) {
    use std::sync::atomic::{AtomicU32, Ordering};

    static LATEST: AtomicU32 = AtomicU32::new(0);

    LATEST.store(part.to_bits(), Ordering::Relaxed);

    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(120));

        if LATEST.load(Ordering::Relaxed) == part.to_bits() {
            track::seek(part);
        }
    });
}
