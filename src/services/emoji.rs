//! Emoji pictures. The renderer draws outlines only, so they are taken out of the colour font.

use std::fs;
use std::path::PathBuf;
use std::sync::LazyLock;

use emojis::Emoji;

use crate::paths;

static FONT: LazyLock<Option<Vec<u8>>> = LazyLock::new(|| {
    let path = amane::output("fc-match -f '%{file}' 'Noto Color Emoji'");

    path.ends_with("NotoColorEmoji.ttf").then(|| fs::read(path).ok()).flatten()
});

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

/// A picture of the emoji, or None without the Noto Color Emoji font.
pub fn picture(emoji: &Emoji) -> Option<PathBuf> {
    let letter = letter(emoji)?;

    let path = paths::cache("emoji").join(format!("{:x}.png", u32::from(letter)));

    if path.is_file() {
        return Some(path);
    }

    let face = ttf_parser::Face::parse(FONT.as_ref()?, 0).ok()?;

    let image = face.glyph_raster_image(face.glyph_index(letter)?, u16::MAX)?;

    if image.format != ttf_parser::RasterImageFormat::PNG {
        return None;
    }

    fs::create_dir_all(path.parent()?).ok()?;
    fs::write(&path, image.data).ok()?;

    Some(path)
}
