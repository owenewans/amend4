use swash::FontRef;
use swash::zeno::Bounds;

use crate::graphics::font;

// how text that is too wide for its area gets handled
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Rules {
    pub wrap: bool,
    pub elide: bool,
    pub max_lines: Option<usize>,
}

pub fn measure(content: &str, font: FontRef<'static>, size: f32) -> f32 {
    let mut total = 0.0;

    for letter in content.chars() {
        total += font::measure_letter(font, letter, size).advance;
    }

    total
}

// the height of one line, from the top of the tallest letter to the bottom of the lowest
pub fn height(font: FontRef<'static>, size: f32) -> f32 {
    let metrics = font.metrics(font::coords(font)).scale(size);

    // swash counts descent downward from the baseline, so both add up
    metrics.ascent + metrics.descent
}

// the distance from the top of one line to the top of the next
pub fn spacing(font: FontRef<'static>, size: f32) -> f32 {
    let gap = font.metrics(font::coords(font)).scale(size).leading;

    height(font, size) + gap
}

// the height of several lines stacked, without a gap after the last one
pub fn stack_height(font: FontRef<'static>, size: f32, count: usize) -> f32 {
    if count == 0 {
        return 0.0;
    }

    let above_last = spacing(font, size) * (count - 1) as f32;

    above_last + height(font, size)
}

pub fn arrange(
    content: &str,
    font: FontRef<'static>,
    size: f32,
    width: f32,
    rules: Rules,
) -> Vec<String> {
    let mut lines = match rules.wrap {
        true => wrap(content, font, size, width),
        false => vec![String::from(content)],
    };

    let limit = rules.max_lines.unwrap_or(usize::MAX);

    let cut = lines.len() > limit;

    lines.truncate(limit);

    if !rules.elide {
        return lines;
    }

    let Some(last) = lines.last_mut() else {
        return lines;
    };

    // a line that was cut off also gets the "…", even if it fits
    if cut || measure(last, font, size) > width {
        *last = elide(last, font, size, width);
    }

    lines
}

// fills each line with whole words until the next one would not fit
fn wrap(content: &str, font: FontRef<'static>, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();

    for paragraph in content.split('\n') {
        let mut line = String::new();

        for word in paragraph.split(' ') {
            if line.is_empty() {
                line = parted(word, font, size, width, &mut lines);

                continue;
            }

            let longer = format!("{line} {word}");

            if measure(&longer, font, size) <= width {
                line = longer;

                continue;
            }

            lines.push(line);

            line = parted(word, font, size, width, &mut lines);
        }

        lines.push(line);
    }

    lines
}

/*
 * breaks a word that is wider than the area, after a sign if there is one not too far back;
 * all but the last part go to the lines
 */
fn parted(
    word: &str,
    font: FontRef<'static>,
    size: f32,
    width: f32,
    lines: &mut Vec<String>,
) -> String {
    let mut rest = word;

    while measure(rest, font, size) > width {
        let mut wide = 0.0;
        let mut fits = 0;
        let mut good = 0;

        for (at, letter) in rest.char_indices() {
            wide += font::measure_letter(font, letter, size).advance;

            if wide > width {
                break;
            }

            fits = at + letter.len_utf8();

            if matches!(
                letter,
                '/' | '-' | '_' | '.' | ':' | '@' | '&' | '?' | '=' | ','
            ) {
                good = fits;
            }
        }

        let at = if good * 2 > fits { good } else { fits };

        if at == 0 || at == rest.len() {
            break;
        }

        lines.push(String::from(&rest[..at]));

        rest = &rest[at..];
    }

    String::from(rest)
}

// drops letters from the end until the rest and "…" fit
fn elide(line: &str, font: FontRef<'static>, size: f32, width: f32) -> String {
    let mut kept = String::from(line.trim_end());

    loop {
        let shortened = format!("{kept}…");

        if kept.is_empty() || measure(&shortened, font, size) <= width {
            return shortened;
        }

        kept.pop();
    }
}

// where the letters' ink starts and ends, counted from the pen's starting point
pub fn ink(content: &str, font: FontRef<'static>, size: f32) -> (f32, f32) {
    let mut pen = 0.0;

    let mut left = f32::MAX;
    let mut right = f32::MIN;

    for letter in content.chars() {
        let measured = font::measure_letter(font, letter, size);

        // a space has no ink, only an advance
        if let Some(bounds) = bounds(measured.font, measured.id) {
            left = left.min(pen + bounds.min.x * measured.units);
            right = right.max(pen + bounds.max.x * measured.units);
        }

        pen += measured.advance;
    }

    // nothing but spaces is as wide as its advance
    if left > right {
        return (0.0, pen);
    }

    (left, right)
}

// the box around a letter's outline, in the font's own units; none for a space
fn bounds(font: FontRef<'static>, id: u16) -> Option<Bounds> {
    font::with_context(|context| {
        let mut scaler = context
            .builder(font)
            .normalized_coords(font::coords(font))
            .build();

        let shape = scaler.scale_outline(id)?;

        let bounds = shape.bounds();

        if bounds.width() == 0.0 {
            return None;
        }

        Some(bounds)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Weight;

    #[test]
    fn a_word_wider_than_the_area_is_parted() {
        let font = font::load_weighted(None, Weight::Regular);

        let long = "see /usr/share/some/very/long/path/without/spaces/ййййййййййййййййййййййй now";

        let lines = wrap(long, font, 16.0, 120.0);

        assert!(
            lines.len() > 3 && lines.iter().all(|line| measure(line, font, 16.0) <= 120.0),
            "{lines:?}"
        );
        assert_eq!(lines.concat().replace(' ', ""), long.replace(' ', ""));

        assert_eq!(wrap("word", font, 16.0, 1.0), ["word"]);
        assert_eq!(wrap("", font, 16.0, 120.0), [""]);
    }
}
