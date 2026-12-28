//! Flags for the keyboard layouts, drawn for the size of a letter: 24 units wide and 18 tall, with
//! nothing on them that would be a blot in the bar.

use std::collections::HashMap;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};

use crate::paths;

const WIDE: f32 = 24.0;
const TALL: f32 = 18.0;

/// Goes up when flags are drawn in another way, so that the old ones are left behind.
const KIND: u32 = 1;

/// What xkb calls a layout, and the country whose flag stands for it. The more special name of two
/// comes first.
const LAYOUTS: [(&str, &str); 66] = [
    ("English (UK", "gb"),
    ("English (Canada", "ca"),
    ("English (Ireland", "ie"),
    ("English", "us"),
    ("German (Austria", "at"),
    ("German (Switzerland", "ch"),
    ("German", "de"),
    ("French (Switzerland", "ch"),
    ("French (Canada", "ca"),
    ("French (Belg", "be"),
    ("French", "fr"),
    ("Canadian", "ca"),
    ("Portuguese (Brazil", "br"),
    ("Portuguese", "pt"),
    ("Spanish (Latin", "mx"),
    ("Spanish", "es"),
    ("Russian", "ru"),
    ("Ukrainian", "ua"),
    ("Belarusian", "by"),
    ("Kazakh", "kz"),
    ("Polish", "pl"),
    ("Czech", "cz"),
    ("Slovak", "sk"),
    ("Slovenian", "si"),
    ("Bulgarian", "bg"),
    ("Serbian", "rs"),
    ("Croatian", "hr"),
    ("Hungarian", "hu"),
    ("Romanian", "ro"),
    ("Moldavian", "ro"),
    ("Greek", "gr"),
    ("Turkish", "tr"),
    ("Italian", "it"),
    ("Dutch", "nl"),
    ("Belgian", "be"),
    ("Danish", "dk"),
    ("Swedish", "se"),
    ("Norwegian", "no"),
    ("Finnish", "fi"),
    ("Icelandic", "is"),
    ("Irish", "ie"),
    ("Estonian", "ee"),
    ("Latvian", "lv"),
    ("Lithuanian", "lt"),
    ("Georgian", "ge"),
    ("Armenian", "am"),
    ("Azerbaijani", "az"),
    ("Hebrew", "il"),
    ("Japanese", "jp"),
    ("Korean", "kr"),
    ("Chinese", "cn"),
    ("Vietnamese", "vn"),
    ("Thai", "th"),
    ("Indian", "in"),
    ("Hindi", "in"),
    ("Indonesian", "id"),
    ("Persian", "ir"),
    ("Arabic", "sa"),
    ("Uzbek", "uz"),
    // a compositor that only tells the code
    ("us", "us"),
    ("gb", "gb"),
    ("ua", "ua"),
    ("by", "by"),
    ("latam", "mx"),
    ("cz", "cz"),
    ("il", "il"),
];

fn country(layout: &str) -> Option<&str> {
    let known = LAYOUTS.iter().find(|(name, _)| layout.starts_with(name)).map(|(_, code)| *code);

    // most codes of a layout are the ones of its country
    known.or_else(|| (layout.len() == 2 && drawing(layout).is_some()).then_some(layout))
}

/// The picture of the flag for a layout, or nothing when there is none.
pub fn of(layout: &str) -> Option<PathBuf> {
    static MADE: LazyLock<Mutex<HashMap<String, Option<PathBuf>>>> = LazyLock::new(Mutex::default);

    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);

    made.entry(String::from(layout)).or_insert_with(|| make(country(layout)?)).clone()
}

fn make(code: &str) -> Option<PathBuf> {
    let path = paths::cache("flags").join(format!("{code}-{KIND}.svg"));

    let text = framed(&drawing(code)?);

    fs::create_dir_all(path.parent()?).and_then(|()| fs::write(&path, text)).ok()?;

    Some(path)
}

fn framed(drawing: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {WIDE} {TALL}\" width=\"{WIDE}\" height=\"{TALL}\">\
         <clipPath id=\"a\"><rect width=\"{WIDE}\" height=\"{TALL}\" rx=\"3.6\"/></clipPath>\
         <g clip-path=\"url(#a)\">{drawing}</g></svg>"
    )
}

fn block(x: f32, y: f32, wide: f32, tall: f32, color: &str) -> String {
    format!("<rect x=\"{x}\" y=\"{y}\" width=\"{wide}\" height=\"{tall}\" fill=\"{color}\"/>")
}

fn path(line: &str, color: &str) -> String {
    format!("<path d=\"{line}\" fill=\"{color}\"/>")
}

fn dot(x: f32, y: f32, radius: f32, color: &str) -> String {
    format!("<circle cx=\"{x}\" cy=\"{y}\" r=\"{radius}\" fill=\"{color}\"/>")
}

/// Stripes that lie on each other, each as thick as its number says.
fn down(stripes: &[(&str, f32)]) -> String {
    let whole: f32 = stripes.iter().map(|(_, part)| part).sum();
    let mut from = 0.0;

    stripes.iter().fold(String::new(), |mut all, (color, part)| {
        let tall = TALL * part / whole;

        // under the next one, so that no line shows between them
        let _ = write!(all, "{}", block(0.0, from, WIDE, TALL - from, color));

        from += tall;

        all
    })
}

/// Stripes that stand next to each other.
fn across(stripes: &[&str]) -> String {
    let wide = WIDE / stripes.len() as f32;

    stripes.iter().enumerate().map(|(index, color)| block(index as f32 * wide, 0.0, WIDE - index as f32 * wide, TALL, color)).collect()
}

fn even(stripes: &[&str]) -> String {
    down(&stripes.iter().map(|color| (*color, 1.0)).collect::<Vec<_>>())
}

/// The cross of the north, with a thinner one on it for some.
fn cross(ground: &str, outer: &str, inner: Option<&str>) -> String {
    let one = |thick: f32, color: &str| {
        block(8.5 - thick / 2.0, 0.0, thick, TALL, color) + &block(0.0, 9.0 - thick / 2.0, WIDE, thick, color)
    };

    match inner {
        Some(inner) => block(0.0, 0.0, WIDE, TALL, ground) + &one(5.6, outer) + &one(2.6, inner),
        None => block(0.0, 0.0, WIDE, TALL, ground) + &one(4.0, outer),
    }
}

/// A star with this many points, one of them up.
fn star(x: f32, y: f32, radius: f32, points: u32, color: &str) -> String {
    let line = (0..points * 2)
        .map(|index| {
            let angle = std::f32::consts::PI * index as f32 / points as f32;
            let reach = if index % 2 == 0 { radius } else { radius * if points > 5 { 0.58 } else { 0.42 } };

            format!("{} {:.2} {:.2}", if index == 0 { "M" } else { "L" }, x + angle.sin() * reach, y - angle.cos() * reach)
        })
        .collect::<Vec<_>>()
        .join(" ");

    path(&format!("{line} Z"), color)
}

/// A moon that is open to the right.
fn moon(x: f32, y: f32, radius: f32, color: &str, ground: &str) -> String {
    dot(x, y, radius, color) + &dot(x + radius * 0.3, y, radius * 0.8, ground)
}

fn drawing(code: &str) -> Option<String> {
    let white = "#f7f7f5";

    Some(match code {
        "ru" => even(&[white, "#1f4fb5", "#d52b1e"]),
        "de" => even(&["#1b1b1b", "#dd1f26", "#ffcf1a"]),
        "at" => even(&["#d8232a", white, "#d8232a"]),
        "nl" => even(&["#b8202e", white, "#21468b"]),
        "hu" => even(&["#ce2939", white, "#477050"]),
        "bg" => even(&[white, "#10966e", "#d62612"]),
        "ee" => even(&["#1b84d6", "#1b1b1b", white]),
        "lt" => even(&["#fdb913", "#0b7a4b", "#c1272d"]),
        "am" => even(&["#d90012", "#0033a0", "#f2a800"]),
        "ua" => even(&["#1f63c1", "#ffd500"]),
        "pl" => even(&[white, "#dc143c"]),
        "id" => even(&["#d8232a", white]),
        "lv" => down(&[("#9e3039", 2.0), (white, 1.0), ("#9e3039", 2.0)]),
        "es" => down(&[("#c60b1e", 1.0), ("#ffc400", 2.0), ("#c60b1e", 1.0)]),
        "th" => down(&[("#d02030", 1.0), (white, 1.0), ("#2d2a4a", 2.0), (white, 1.0), ("#d02030", 1.0)]),
        "in" => even(&["#ff9933", white, "#138808"]) + &dot(12.0, 9.0, 2.3, "#1a3a8f") + &dot(12.0, 9.0, 1.3, white),
        "ir" => even(&["#239f40", white, "#da2032"]) + &dot(12.0, 9.0, 1.9, "#da2032"),
        "rs" => even(&["#c6363c", "#0c4076", white]) + &shield(8.0, "#c6363c", white),
        "hr" => even(&["#e0242b", white, "#1f3f94"]) + &shield(12.0, white, "#e0242b"),
        "si" => even(&[white, "#1f5bb5", "#e0242b"]) + &shield(7.0, "#1f3f94", white),
        "sk" => even(&[white, "#1f4ea1", "#e0242b"]) + &shield(8.0, white, "#e0242b"),
        "fr" => across(&["#1f3a93", white, "#e1323a"]),
        "it" => across(&["#0b9247", white, "#ce2b37"]),
        "ie" => across(&["#169b62", white, "#ff883e"]),
        "be" => across(&["#1b1b1b", "#fdda24", "#e0303a"]),
        "ro" => across(&["#1f3f94", "#fcd116", "#ce1126"]),
        "mx" => across(&["#0a6b4a", white, "#ce1126"]) + &dot(12.0, 9.0, 2.2, "#8a5a2b"),
        "ca" => {
            let leaf = "M12 3.6 L13.3 6.2 L15 5.6 L14.7 8.4 L17 8 L15.9 10.6 L13 12 L12.5 12 L12.5 14.4 L11.5 14.4 L11.5 12 L11 12 L8.1 10.6 L7 8 L9.3 8.4 L9 5.6 L10.7 6.2 Z";

            block(0.0, 0.0, WIDE, TALL, white) + &block(0.0, 0.0, 6.0, TALL, "#e0242b") + &block(18.0, 0.0, 6.0, TALL, "#e0242b") + &path(leaf, "#e0242b")
        }
        "se" => cross("#1a5fa8", "#fecc02", None),
        "dk" => cross("#c8102e", white, None),
        "fi" => cross(white, "#1c3f8a", None),
        "no" => cross("#ba0c2f", white, Some("#152c66")),
        "is" => cross("#1a4f9f", white, Some("#dc1e35")),
        "us" => {
            let stripes: Vec<&str> = (0..7).map(|index| if index % 2 == 0 { "#c8313e" } else { white }).collect();

            // five stars, since fifty of them are only a grey haze
            let stars: String =
                [(2.6, 2.9), (8.0, 2.9), (5.3, 5.2), (2.6, 7.5), (8.0, 7.5)].iter().map(|(x, y)| dot(*x, *y, 0.85, white)).collect();

            even(&stripes) + &block(0.0, 0.0, 10.6, 10.3, "#2c3a78") + &stars
        }
        "gb" => {
            let ground = block(0.0, 0.0, WIDE, TALL, "#1b2f7a");

            let slanted = |thick: f32, color: &str| {
                format!("<path d=\"M0 0 L24 18 M24 0 L0 18\" stroke=\"{color}\" stroke-width=\"{thick}\"/>")
            };

            let upright = |thick: f32, color: &str| block(12.0 - thick / 2.0, 0.0, thick, TALL, color) + &block(0.0, 9.0 - thick / 2.0, WIDE, thick, color);

            ground + &slanted(3.6, white) + &slanted(1.3, "#cf142b") + &upright(6.0, white) + &upright(3.4, "#cf142b")
        }
        "ch" => block(0.0, 0.0, WIDE, TALL, "#dc2a1e") + &block(10.2, 3.6, 3.6, 10.8, white) + &block(6.6, 7.2, 10.8, 3.6, white),
        "jp" => block(0.0, 0.0, WIDE, TALL, white) + &dot(12.0, 9.0, 5.2, "#c8102e"),
        "kr" => {
            let whole = block(0.0, 0.0, WIDE, TALL, white) + &dot(12.0, 9.0, 4.8, "#1f4f9f");

            // the red half, whose edge swings from one side to the other
            let half = "M7.2 9 A4.8 4.8 0 0 1 16.8 9 A2.4 2.4 0 0 1 12 9 A2.4 2.4 0 0 0 7.2 9 Z";

            let bars = "M3.2 4.6 L5.4 1.9 M18.6 16.1 L20.8 13.4 M18.6 1.9 L20.8 4.6 M3.2 13.4 L5.4 16.1";

            whole + &path(half, "#cd2e3a") + &format!("<path d=\"{bars}\" stroke=\"#1b1b1b\" stroke-width=\"1.6\"/>")
        }
        "cn" => block(0.0, 0.0, WIDE, TALL, "#de2910") + &star(6.6, 6.8, 4.0, 5, "#ffde00") + &dot(12.6, 3.6, 0.9, "#ffde00") + &dot(14.2, 6.6, 0.9, "#ffde00") + &dot(12.6, 9.6, 0.9, "#ffde00"),
        "vn" => block(0.0, 0.0, WIDE, TALL, "#da251d") + &star(12.0, 9.4, 5.4, 5, "#ffde00"),
        "tr" => block(0.0, 0.0, WIDE, TALL, "#e0202c") + &moon(9.4, 9.0, 4.8, white, "#e0202c") + &star(15.6, 9.0, 2.5, 5, white),
        "az" => even(&["#1b9ad0", "#e0242b", "#2f9e4a"]) + &moon(11.4, 9.0, 2.4, white, "#e0242b") + &dot(14.6, 9.0, 1.0, white),
        "uz" => even(&["#1b9ad0", white, "#2f9e4a"]) + &moon(4.4, 3.1, 2.0, white, "#1b9ad0") + &block(0.0, 5.7, WIDE, 0.7, "#ce1126") + &block(0.0, 11.7, WIDE, 0.7, "#ce1126"),
        "kz" => block(0.0, 0.0, WIDE, TALL, "#12a5bd") + &star(12.0, 8.2, 4.8, 12, "#ffd21f") + &path("M5.8 11 Q12 17.4 18.2 11 Q12 14.6 5.8 11 Z", "#ffd21f"),
        "cz" => even(&[white, "#d7232e"]) + &path("M0 0 L11.5 9 L0 18 Z", "#1f4a86"),
        "gr" => {
            let stripes: Vec<&str> = (0..7).map(|index| if index % 2 == 0 { "#1b63b5" } else { white }).collect();

            even(&stripes) + &block(0.0, 0.0, 10.3, 10.3, "#1b63b5") + &block(3.9, 0.0, 2.5, 10.3, white) + &block(0.0, 3.9, 10.3, 2.5, white)
        }
        "ge" => block(0.0, 0.0, WIDE, TALL, white) + &block(10.2, 0.0, 3.6, TALL, "#e0202c") + &block(0.0, 7.2, WIDE, 3.6, "#e0202c") + &[(5.1, 3.6), (18.9, 3.6), (5.1, 14.4), (18.9, 14.4)].iter().map(|(x, y)| dot(*x, *y, 1.4, "#e0202c")).collect::<String>(),
        "il" => down(&[(white, 1.6), ("#1f4fb5", 1.8), (white, 6.6), ("#1f4fb5", 1.8), (white, 1.6)]) + "<path d=\"M12 5.6 L14.9 10.7 L9.1 10.7 Z M12 12.4 L9.1 7.3 L14.9 7.3 Z\" fill=\"none\" stroke=\"#1f4fb5\" stroke-width=\"1\"/>",
        "pt" => block(0.0, 0.0, WIDE, TALL, "#dd1f26") + &block(0.0, 0.0, 9.6, TALL, "#0b6b3a") + &dot(9.6, 9.0, 3.9, "#ffd21f") + &dot(9.6, 9.0, 2.2, "#dd1f26"),
        "br" => block(0.0, 0.0, WIDE, TALL, "#0b9a47") + &path("M12 2.2 L21.8 9 L12 15.8 L2.2 9 Z", "#fedd00") + &dot(12.0, 9.0, 3.9, "#1f3a8a"),
        "by" => down(&[("#d22730", 2.0), ("#00965e", 1.0)]) + &block(0.0, 0.0, 3.6, TALL, white) + "<path d=\"M1.8 0 V18\" stroke=\"#d22730\" stroke-width=\"1.8\" stroke-dasharray=\"2.25 1.5\"/>",
        "sa" => block(0.0, 0.0, WIDE, TALL, "#0b7a45") + &block(5.4, 5.4, 13.2, 3.4, white) + &block(6.6, 11.2, 10.8, 1.5, white),
        _ => return None,
    })
}

/// A coat of arms, as far as one can be seen at this size.
fn shield(x: f32, rim: &str, ground: &str) -> String {
    let line = |half: f32, top: f32, low: f32| {
        format!("M{} {top} H{} V9.4 Q{} {low} {x} {low} Q{} {low} {} 9.4 Z", x - half, x + half, x + half, x - half, x - half)
    };

    path(&line(3.4, 4.6, 14.2), rim) + &path(&line(2.2, 5.9, 12.6), ground)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_layout_has_a_flag() {
        for (layout, code) in LAYOUTS {
            assert!(drawing(code).is_some(), "no flag {code} for {layout}");
        }
    }

    #[test]
    fn layouts_find_their_country() {
        let codes = ["English (US)", "English (UK, extd., Windows)", "German (Austria)", "Russian (phonetic)", "de", "xx"].map(country);

        assert_eq!(codes, [Some("us"), Some("gb"), Some("at"), Some("ru"), Some("de"), None]);
    }

    #[test]
    fn flags_can_be_drawn() {
        for (_, code) in LAYOUTS {
            let text = framed(&drawing(code).unwrap());

            assert!(resvg::usvg::Tree::from_str(&text, &resvg::usvg::Options::default()).is_ok(), "{code} is no picture");
        }
    }
}
