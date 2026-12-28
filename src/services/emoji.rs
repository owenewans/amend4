//! Emoji pictures. The renderer draws outlines only, so they are taken out of a colour font.

use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, Mutex, PoisonError};

use amane::Service;
use emojis::Emoji;

use crate::fonts::{self, EmojiFont};
use crate::paths;

use super::glyph;
use super::held::shared;

/// Goes up when they are drawn in another way, so that the old ones are left behind.
const KIND: u32 = 1;

type Wanted = (&'static EmojiFont, char);

#[derive(Clone)]
pub enum Picture {
    Ready(PathBuf),
    /// It is being drawn.
    Soon,
    /// The font does not have it.
    Never,
}

/// The pictures that were asked for.
#[derive(Default)]
pub struct Emojis(HashMap<Wanted, Picture>);

shared!(Emojis);

/// A view may not wait for a picture, so it only asks for it.
static ASKED: LazyLock<(Sender<Wanted>, Mutex<Receiver<Wanted>>)> = LazyLock::new(|| {
    let (sender, receiver) = channel();

    (sender, Mutex::new(receiver))
});

impl Service for Emojis {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let asked = ASKED.1.lock().unwrap_or_else(PoisonError::into_inner);

        while let Ok(first) = asked.recv() {
            // a font takes megabytes, so it is only kept for what is asked at once
            let mut open: Option<(&EmojiFont, Vec<u8>)> = None;

            for wanted in std::iter::once(first).chain(asked.try_iter()) {
                if Self::read().0.contains_key(&wanted) {
                    continue;
                }

                // a font so broken that it ends this thread is not tried again
                Self::write().0.insert(wanted, Picture::Soon);

                let made = make(wanted, &mut open).map_or(Picture::Never, Picture::Ready);

                Self::write().0.insert(wanted, made);
            }
        }
    }
}

/// The font with this name, or else the one the system prefers.
pub fn font(name: &str) -> Option<&'static EmojiFont> {
    let fonts = fonts::emoji();

    fonts.iter().find(|font| font.name == name).or_else(|| fonts.first())
}

/// The single letter an emoji is, for those that are one. The rest are ligatures of several.
fn letter(emoji: &Emoji) -> Option<char> {
    let mut letters = emoji.as_str().chars().filter(|letter| *letter != '\u{fe0f}');

    let first = letters.next()?;

    letters.next().is_none().then_some(first)
}

/// Whole names first, then names that start with the query, then the rest.
pub fn find(query: &str, limit: usize) -> Vec<&'static Emoji> {
    let query = query.trim().to_lowercase();

    let mut found: Vec<(u8, &'static Emoji)> = emojis::iter()
        .filter(|emoji| letter(emoji).is_some())
        .filter_map(|emoji| {
            let names = std::iter::once(emoji.name()).chain(emoji.shortcodes());

            let rank = names
                .filter_map(|name| match name.to_lowercase() {
                    name if name == query => Some(0),
                    name if name.starts_with(&query) => Some(1),
                    name if name.contains(&query) => Some(2),
                    _ => None,
                })
                .min()?;

            Some((rank, emoji))
        })
        .collect();

    found.sort_by_key(|(rank, _)| *rank);

    found.into_iter().take(limit).map(|(_, emoji)| emoji).collect()
}

/// The emoji as this font draws it.
pub fn picture(font: Option<&'static EmojiFont>, emoji: &Emoji) -> Picture {
    let (Some(font), Some(letter)) = (font, letter(emoji)) else {
        return Picture::Never;
    };

    let wanted = (font, letter);

    if let Some(known) = Emojis::read().0.get(&wanted) {
        return known.clone();
    }

    let _ = ASKED.0.send(wanted);

    Picture::Soon
}

fn make((font, letter): Wanted, open: &mut Option<(&'static EmojiFont, Vec<u8>)>) -> Option<PathBuf> {
    let changed = fs::metadata(&font.file).and_then(|data| data.modified()).ok();

    let mut hasher = DefaultHasher::new();

    (&font.file, font.index, letter, changed, KIND).hash(&mut hasher);

    let target = paths::cache("emoji").join(format!("{:016x}.png", hasher.finish()));

    if target.is_file() {
        return Some(target);
    }

    if open.as_ref().is_none_or(|(known, _)| known.file != font.file) {
        *open = Some((font, fs::read(&font.file).ok()?));
    }

    let (_, bytes) = open.as_ref()?;

    let picture = glyph::draw(bytes, font.index, letter)?;

    fs::create_dir_all(target.parent()?).ok()?;

    // written aside first, so a half-made file is never shown
    let part = target.with_extension("part");

    fs::write(&part, picture).ok()?;
    fs::rename(&part, &target).ok()?;

    Some(target)
}
