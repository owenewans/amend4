use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use amane::Color;
use material_colors::color::Rgb;
use material_colors::hct::Hct;
use sha2::{Digest, Sha256};

use crate::config::{write_as, write_atomically};
use crate::i18n::t;
use crate::theme::{Scheme, mix};

pub const LOOK: &str = "steam";

const FOLDERS: [&str; 2] = ["steamui/css", "clientui/css"];
const LIST: &str = "painted.json";
const DEEP: f64 = 10.5;

type Painted = BTreeMap<String, Vec<String>>;

#[derive(Default, Debug, PartialEq)]
pub struct Standing {
    pub waits: bool,
    pub changed: bool,
}

pub fn put_on(homes: &[PathBuf], copies: &Path, scheme: &Scheme, is_busy: &dyn Fn() -> bool) -> io::Result<Standing> {
    let mut painted = known(copies);
    let mut fresh = Vec::new();

    let mut brush = Brush::new(scheme);

    for file in homes.iter().flat_map(|home| FOLDERS.map(|folder| home.join(folder))).flat_map(|folder| sheets(&folder)) {
        let name = file.to_string_lossy().into_owned();
        let now = fs::read(&file)?;
        let is_ours = painted.get(&name).is_some_and(|marks| marks.contains(&mark(&now)));

        let plain = if is_ours { fs::read(copy(copies, &name)).map_err(|_| lost())? } else { now.clone() };
        let wanted = brush.paint(&plain);

        if wanted == now {
            continue;
        }

        if fresh.is_empty() && is_busy() {
            return Ok(Standing { waits: true, changed: false });
        }

        if !is_ours {
            write_as(&copy(copies, &name), &plain, 0o600)?;
            painted.remove(&name);
        }

        painted.entry(name.clone()).or_default().push(mark(&wanted));
        fresh.push((name, file, wanted));
    }

    if fresh.is_empty() {
        return Ok(Standing::default());
    }

    keep(copies, &painted)?;

    for (name, file, wanted) in fresh {
        put(&file, &wanted)?;

        if let Some(marks) = painted.get_mut(&name) {
            marks.drain(..marks.len() - 1);
        }
    }

    keep(copies, &painted)?;

    Ok(Standing { waits: false, changed: true })
}

pub fn take_off(copies: &Path, is_busy: &dyn Fn() -> bool) -> io::Result<Standing> {
    let painted = known(copies);

    if painted.is_empty() {
        return Ok(Standing::default());
    }

    if is_busy() {
        return Ok(Standing { waits: true, changed: false });
    }

    for (name, marks) in &painted {
        if fs::read(name).is_ok_and(|now| marks.contains(&mark(&now))) {
            put(Path::new(name), &fs::read(copy(copies, name)).map_err(|_| lost())?)?;
        }
    }

    fs::remove_dir_all(copies)?;

    Ok(Standing { waits: false, changed: true })
}

fn lost() -> io::Error {
    io::Error::other(t("The old styles are gone, Steam brings them back with its next update", "Прежние стили потерялись, Steam вернёт их со следующим обновлением"))
}

fn known(copies: &Path) -> Painted {
    fs::read_to_string(copies.join(LIST)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn keep(copies: &Path, painted: &Painted) -> io::Result<()> {
    write_atomically(&copies.join(LIST), &serde_json::to_string_pretty(painted).unwrap_or_default())
}

fn copy(copies: &Path, name: &str) -> PathBuf {
    copies.join(name.trim_start_matches('/').replace('/', "%"))
}

fn put(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mode = fs::metadata(file)?.permissions().mode() & 0o777;

    write_as(file, bytes, mode)?;

    fs::set_permissions(file, fs::Permissions::from_mode(mode))
}

fn mark(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sheets(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> =
        fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ending| ending == "css")).collect();

    found.sort();

    found
}

struct Brush {
    steps: [(f64, Color); 12],
    hue: f64,
    chroma: f64,
    mixed: HashMap<[u8; 3], [u8; 3]>,
}

impl Brush {
    fn new(c: &Scheme) -> Self {
        let of = |color: Color| seen([color.red(), color.green(), color.blue()]);

        let (accent, quiet) = (of(c.primary), of(c.on_surface_variant));

        let above = (of(c.surface).get_tone() - DEEP).max(0.0);
        let lift = above * 0.5;

        let toned = |color: &Hct, tone: f64| {
            let rgb: Rgb = Hct::from(color.get_hue(), color.get_chroma(), tone).into();

            Color::rgb(rgb.red, rgb.green, rgb.blue)
        };

        let ink = |tone: f64| toned(&quiet, tone.min(98.0));

        let ground = |step: f64, color: Color| {
            let highest = step + above + 1.0;

            if of(color).get_tone() > highest { toned(&of(color), highest) } else { color }
        };

        let steps = [
            (0.0, Color::rgb(0, 0, 0)),
            (6.0, c.surface_container_lowest),
            (DEEP, c.surface),
            (15.0, c.surface_container_low),
            (20.0, ground(20.0, c.surface_container)),
            (24.0, ground(24.0, c.surface_container_high)),
            (29.0, ground(29.0, c.surface_container_highest)),
            (46.0, ink(46.0 + lift / 2.0)),
            (60.0, ink(60.0 + lift)),
            (76.0, ink(76.0 + lift)),
            (88.0, ink(88.0 + lift / 2.0)),
            (100.0, Color::rgb(255, 255, 255)),
        ];

        Self { steps, hue: accent.get_hue(), chroma: accent.get_chroma(), mixed: HashMap::new() }
    }

    fn color(&mut self, from: [u8; 3]) -> [u8; 3] {
        if let Some(known) = self.mixed.get(&from) {
            return *known;
        }

        let to = self.mix(from);

        self.mixed.insert(from, to);

        to
    }

    fn mix(&self, from: [u8; 3]) -> [u8; 3] {
        const BLUES: std::ops::RangeInclusive<f64> = 205.0..=290.0;

        let color = seen(from);
        let (chroma, tone) = (color.get_chroma(), color.get_tone());

        let is_blue = BLUES.contains(&color.get_hue());

        if chroma < if is_blue { 18.0 } else { 6.0 } {
            return self.grey(tone);
        }

        if !is_blue {
            return from;
        }

        let rgb: Rgb = Hct::from(self.hue, chroma.min(self.chroma), tone).into();

        [rgb.red, rgb.green, rgb.blue]
    }

    fn grey(&self, tone: f64) -> [u8; 3] {
        let after = self.steps.iter().position(|(step, _)| *step >= tone);

        let color = match after {
            None => self.steps[self.steps.len() - 1].1,
            Some(0) => self.steps[0].1,
            Some(after) => {
                let ((low, from), (high, to)) = (self.steps[after - 1], self.steps[after]);

                mix(from, to, ((tone - low) / (high - low)) as f32)
            }
        };

        [color.red(), color.green(), color.blue()]
    }

    fn paint(&mut self, sheet: &[u8]) -> Vec<u8> {
        let mut painted = sheet.to_vec();
        let mut place = 0;

        while place < sheet.len() {
            let rest = &sheet[place..];

            let long = match rest[0] {
                b'"' | b'\'' => quoted(rest),
                b'/' if rest.starts_with(b"/*") => until(rest, b"*/"),
                b'u' if rest.starts_with(b"url(") => address(rest),
                b'#' | b'r' | b'h' if starts_a_word(sheet, place) => {
                    let word = word(rest);

                    if is_value(&rest[word.len()..])
                        && let Some(new) = self.word(word)
                    {
                        painted[place..place + new.len()].copy_from_slice(&new);
                    }

                    word.len()
                }
                _ => 1,
            };

            place += long.max(1);
        }

        painted
    }

    fn word(&mut self, word: &[u8]) -> Option<Vec<u8>> {
        let text = std::str::from_utf8(word).ok()?;

        let (from, alpha, short) = match text.strip_prefix('#') {
            Some(digits) => hex(digits)?,
            None => function(text)?,
        };

        if from == [0; 3] && alpha.is_some() {
            return None;
        }

        let to = self.color(from);

        if to == from {
            return None;
        }

        let tail = |digits: usize| match alpha {
            Some(alpha) if digits == 1 => format!("{:x}", alpha / 17),
            Some(alpha) => format!("{alpha:02x}"),
            None => String::new(),
        };

        let new = if short {
            let digit = |part: u8| (u16::from(part) + 8) / 17;

            format!("#{:x}{:x}{:x}{}", digit(to[0]), digit(to[1]), digit(to[2]), tail(1))
        } else {
            format!("#{:02x}{:02x}{:02x}{}", to[0], to[1], to[2], tail(2))
        };

        (new.len() <= word.len()).then(|| format!("{new:<0$}", word.len()).into_bytes())
    }
}

type Found = ([u8; 3], Option<u8>, bool);

fn hex(digits: &str) -> Option<Found> {
    let part = |from: usize, long: usize| {
        let value = u8::from_str_radix(digits.get(from..from + long)?, 16).ok()?;

        Some(if long == 1 { value * 17 } else { value })
    };

    let short = digits.len() < 6;
    let long = if short { 1 } else { 2 };

    let alpha = match digits.len() {
        3 | 6 => None,
        4 | 8 => Some(part(3 * long, long)?),
        _ => return None,
    };

    Some(([part(0, long)?, part(long, long)?, part(2 * long, long)?], alpha, short))
}

fn function(text: &str) -> Option<Found> {
    let (name, rest) = text.split_once('(')?;

    let parts: Vec<&str> = rest.strip_suffix(')')?.split([',', '/', ' ']).filter(|part| !part.is_empty()).collect();

    let number = |part: &str| part.parse::<f64>().ok();
    let share = |part: &str| number(part.strip_suffix('%')?).map(|share| share / 100.0);

    let [first, second, third, alpha @ ..] = parts.as_slice() else {
        return None;
    };

    let color = match name {
        "rgb" | "rgba" => [number(first)? / 255.0, number(second)? / 255.0, number(third)? / 255.0],
        "hsl" | "hsla" => from_hsl(number(first.trim_end_matches("deg"))?, share(second)?, share(third)?),
        _ => return None,
    };

    let alpha = match alpha {
        [] => None,
        [alpha] => Some(byte(share(alpha).or_else(|| number(alpha))?)),
        _ => return None,
    };

    Some((color.map(byte), alpha, false))
}

fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> [f64; 3] {
    let reach = saturation * lightness.min(1.0 - lightness);

    [0.0, 8.0, 4.0].map(|shift| {
        let turn = (shift + hue / 30.0).rem_euclid(12.0);

        lightness - reach * (turn - 3.0).min(9.0 - turn).clamp(-1.0, 1.0)
    })
}

fn byte(part: f64) -> u8 {
    (part.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn seen([red, green, blue]: [u8; 3]) -> Hct {
    Hct::new(Rgb::new(red, green, blue))
}

fn is_part_of_a_name(sign: u8) -> bool {
    sign.is_ascii_alphanumeric() || matches!(sign, b'-' | b'_' | b'\\') || !sign.is_ascii()
}

fn starts_a_word(sheet: &[u8], place: usize) -> bool {
    place > 0 && !is_part_of_a_name(sheet[place - 1])
}

fn word(rest: &[u8]) -> &[u8] {
    let name = 1 + rest[1..].iter().take_while(|sign| is_part_of_a_name(**sign)).count();

    let is_function = matches!(&rest[..name], b"rgb" | b"rgba" | b"hsl" | b"hsla") && rest.get(name) == Some(&b'(');

    if !is_function {
        return &rest[..name];
    }

    match rest[name + 1..].iter().position(|sign| matches!(sign, b'(' | b')')) {
        Some(end) if rest[name + 1 + end] == b')' => &rest[..name + end + 2],
        _ => &rest[..name],
    }
}

fn is_value(rest: &[u8]) -> bool {
    rest.iter().find(|sign| matches!(sign, b'{' | b'}' | b';')).is_some_and(|sign| *sign != b'{')
}

fn quoted(rest: &[u8]) -> usize {
    let mut escaped = false;

    let end = rest[1..].iter().position(|sign| {
        let is_end = *sign == rest[0] && !escaped;

        escaped = *sign == b'\\' && !escaped;

        is_end
    });

    end.map_or(rest.len(), |end| end + 2)
}

fn until(rest: &[u8], end: &[u8]) -> usize {
    rest.windows(end.len()).position(|part| part == end).map_or(rest.len(), |place| place + end.len())
}

fn address(rest: &[u8]) -> usize {
    const HEAD: usize = 4;

    match rest.get(HEAD) {
        Some(b'"' | b'\'') => HEAD + quoted(&rest[HEAD..]),
        _ => until(rest, b")"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scheme() -> Scheme {
        crate::theme::ready_made("nord", crate::config::Mode::Dark).unwrap_or_else(|| crate::theme::of_picture(Path::new("/nowhere")).0)
    }

    #[test]
    fn only_colors_change_and_the_length_stays() {
        let sheet = "#abc .x{color:#fff;background:#0e141b}/* #fff */.y{--z:#3d4450;content:\"#fff\";fill:url(#fff);box-shadow:0 0 1px rgba(0,0,0,.3)}\
                     .add #bad:hover{border:1px solid rgba(255, 255, 255, .1);color:rgb(from var(--a) r g b / 50%)}.r{color:#ff0000;fill:hsla(0,0%,100%,.4)}";

        let mut brush = Brush::new(&scheme());
        let painted = String::from_utf8(brush.paint(sheet.as_bytes())).unwrap();

        assert_eq!(painted.len(), sheet.len());

        for same in ["#abc .x{", "/* #fff */", "\"#fff\"", "url(#fff)", "rgba(0,0,0,.3)", "#bad:hover{", "rgb(from var(--a) r g b / 50%)", "color:#ff0000"] {
            assert!(painted.contains(same), "{same} is gone from {painted}");
        }

        for gone in ["#0e141b", "#3d4450"] {
            assert!(!painted.contains(gone), "{gone} is still in {painted}");
        }

        let surface = scheme().surface_container_low.hex();
        let tones = [[0x0e, 0x14, 0x1b], [0x23, 0x26, 0x2e], [0xff; 3]].map(|from| seen(brush.color(from)).get_tone());

        assert!(tones[0] <= tones[1] && tones[1] + 40.0 < tones[2], "{surface}: {tones:?}");
    }

    #[test]
    fn an_accent_keeps_its_brightness() {
        let mut brush = Brush::new(&scheme());

        for from in [[0x1a, 0x9f, 0xff], [0x00, 0x99, 0xd1], [0x67, 0xc1, 0xf5]] {
            let to = brush.color(from);

            assert!((seen(from).get_tone() - seen(to).get_tone()).abs() < 1.5, "{from:?} became {to:?}");
        }

        assert_eq!(brush.color([0x59, 0xbf, 0x40]), [0x59, 0xbf, 0x40]);
    }

    #[test]
    fn text_stays_as_readable_as_it_was() {
        let light = |color: [u8; 3]| {
            let part = |part: u8| {
                let part = f64::from(part) / 255.0;

                if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
            };

            0.2126 * part(color[0]) + 0.7152 * part(color[1]) + 0.0722 * part(color[2]) + 0.05
        };

        let contrast = |a: [u8; 3], b: [u8; 3]| (light(a) / light(b)).max(light(b) / light(a));

        let pairs = [
            ([0xff; 3], [0x67, 0x70, 0x7b]),
            ([0xff; 3], [0x3d, 0x44, 0x50]),
            ([0xff; 3], [0x1a, 0x9f, 0xff]),
            ([0x8b, 0x92, 0x9a], [0x17, 0x1d, 0x25]),
            ([0x8b, 0x92, 0x9a], [0x23, 0x26, 0x2e]),
            ([0xdc, 0xde, 0xdf], [0x3d, 0x44, 0x50]),
            ([0x0e, 0x14, 0x1b], [0xff; 3]),
        ];

        let ready = ["catppuccin", "dracula", "everforest", "gruvbox", "nord", "onedark", "rosepine", "tokyonight"];
        let ready = ready.map(|name| crate::theme::ready_made(name, crate::config::Mode::Dark).unwrap());

        for scheme in ready.into_iter().chain([crate::theme::of_picture(Path::new("/nowhere")).0]) {
            let mut brush = Brush::new(&scheme);

            for (text, ground) in pairs {
                let (before, after) = (contrast(text, ground), contrast(brush.color(text), brush.color(ground)));

                assert!(after >= before.min(4.5) * 0.95, "{text:?} on {ground:?}: {before:.1} became {after:.1}");
            }
        }
    }

    #[test]
    fn colors_are_read_in_every_form() {
        assert_eq!(hex("fff6"), Some(([255; 3], Some(0x66), true)));
        assert_eq!(hex("1a9fff80"), Some(([0x1a, 0x9f, 0xff], Some(0x80), false)));
        assert_eq!(hex("12345"), None);
        assert_eq!(function("rgba(1,2,3,.5)"), Some(([1, 2, 3], Some(128), false)));
        assert_eq!(function("rgb(54 143 167 / 50%)"), Some(([54, 143, 167], Some(128), false)));
        assert_eq!(function("hsl(120,100%,50%)"), Some(([0, 255, 0], None, false)));
        assert_eq!(function("hsla(222,9.0909090909%,24.568627451%,1)"), Some(([57, 60, 68], Some(255), false)));
    }

    #[test]
    fn everything_comes_back() {
        let home = std::env::temp_dir().join(format!("amend4-steam-{}", std::process::id()));
        let (folder, copies) = (home.join("Steam/steamui/css"), home.join("copies"));
        let homes = [home.join("Steam")];

        let _ = fs::remove_dir_all(&home);

        fs::create_dir_all(&folder).unwrap();

        let (one, two) = (folder.join("one.css"), folder.join("two.css"));

        fs::write(&one, ".a{color:#0e141b}").unwrap();
        fs::write(&two, ".b{color:#23262e}").unwrap();
        fs::set_permissions(&one, fs::Permissions::from_mode(0o755)).unwrap();

        let read = |file: &Path| fs::read_to_string(file).unwrap();
        let (free, busy) = (|| false, || true);
        let waits = Standing { waits: true, changed: false };

        assert_eq!(put_on(&homes, &copies, &scheme(), &busy).unwrap(), waits);
        assert_eq!(read(&one), ".a{color:#0e141b}");

        assert!(put_on(&homes, &copies, &scheme(), &free).unwrap().changed);
        assert_eq!(put_on(&homes, &copies, &scheme(), &busy).unwrap(), Standing::default());

        let first = read(&two);
        let other = crate::theme::of_picture(Path::new("/nowhere")).0;

        assert_ne!(first, ".b{color:#23262e}");
        assert_eq!(fs::metadata(&one).unwrap().permissions().mode() & 0o777, 0o755);

        put_on(&homes, &copies, &other, &free).unwrap();
        fs::write(&one, ".new{color:#3d4450}").unwrap();
        put_on(&homes, &copies, &scheme(), &free).unwrap();

        assert_eq!(read(&two), first);
        assert_ne!(read(&one), ".new{color:#3d4450}");

        fs::write(&two, ".newer{color:#3d4450}").unwrap();

        assert_eq!(take_off(&copies, &busy).unwrap(), waits);
        assert!(take_off(&copies, &free).unwrap().changed);
        assert_eq!((read(&one).as_str(), read(&two).as_str()), (".new{color:#3d4450}", ".newer{color:#3d4450}"));
        assert_eq!(take_off(&copies, &busy).unwrap(), Standing::default());
        assert!(!copies.exists());

        fs::remove_dir_all(&home).unwrap();
    }
}
