//! The fonts the shell brings along, and the fonts of the system it has to stay away from.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use fontconfig_sys::constants::{FC_CHARSET, FC_COLOR, FC_FAMILY, FC_FILE, FC_INDEX};
use fontconfig_sys::{
    FcCharSetHasChar, FcConfigBuildFonts, FcConfigDestroy, FcConfigGetFonts, FcConfigParseAndLoad, FcConfigSetCurrent,
    FcConfigSubstitute, FcDefaultSubstitute, FcFontMatch, FcInit, FcInitLoadConfig, FcMatchPattern, FcNameParse, FcPattern,
    FcPatternDestroy, FcPatternGetBool, FcPatternGetCharSet, FcPatternGetInteger, FcPatternGetString, FcResultMatch, FcSetSystem,
};

use crate::paths;

const FONTS: [(&str, &[u8]); 4] = [
    ("Amend4Sans.ttf", include_bytes!("../assets/fonts/Amend4Sans.ttf")),
    ("Amend4Clock.ttf", include_bytes!("../assets/fonts/Amend4Clock.ttf")),
    ("Amend4Symbols-Outline.ttf", include_bytes!("../assets/fonts/Amend4Symbols-Outline.ttf")),
    ("Amend4Symbols-Fill.ttf", include_bytes!("../assets/fonts/Amend4Symbols-Fill.ttf")),
];

pub fn symbols() -> &'static [u8] {
    FONTS[3].1
}

/// Fontconfig only finds fonts in font folders, so ours are put into one.
pub fn install() {
    let folder = paths::fonts();

    for (name, bytes) in FONTS {
        let path = folder.join(name);

        if fs::read(&path).is_ok_and(|kept| kept == bytes) {
            continue;
        }

        if let Err(error) = fs::create_dir_all(&folder).and_then(|()| fs::write(&path, bytes)) {
            eprintln!("amend4: could not install {name}: {error}");
        }
    }
}

/// Whether amane can draw with this file: it is there, and it is no bitmap font.
fn usable(path: &Path) -> bool {
    let mut start = [0; 4];

    File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok()
        && matches!(&start, b"OTTO" | b"true" | b"ttcf" | [0, 1, 0, 0])
}

/*
 * for a letter our own font lacks, amane takes whatever font fontconfig names and ends the
 * program when it cannot open the file. fontconfig does name files that are gone, for as long as
 * its cache is older than the folder, so those are taken out of the list before anything is drawn
 */
pub fn leave_out_broken() {
    let broken: Vec<String> = known().into_iter().filter(|path| !usable(Path::new(path))).collect();

    if broken.is_empty() {
        return;
    }

    for path in broken.iter().filter(|path| !Path::new(path).exists()) {
        eprintln!("amend4: fontconfig lists {path}, which is not there; \"fc-cache -f\" may help");
    }

    let rules = paths::runtime("fonts.conf");

    let written = rules.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&rules, rejecting(&broken)));

    if let Err(error) = written {
        eprintln!("amend4: could not leave out broken fonts: {error}");

        return;
    }

    let Ok(rules) = CString::new(rules.to_string_lossy().as_bytes()) else {
        return;
    };

    // the settings of the system, our rules on top, and only then the fonts themselves
    unsafe {
        let config = FcInitLoadConfig();

        if config.is_null() {
            return;
        }

        let ready = FcConfigParseAndLoad(config, rules.as_ptr().cast(), 1) != 0
            && FcConfigBuildFonts(config) != 0
            && FcConfigSetCurrent(config) != 0;

        if !ready {
            FcConfigDestroy(config);
        }
    }
}

/// What `ask` says about every font fontconfig knows, sorted and without repetitions.
fn of_each<T: Ord>(ask: impl Fn(*mut FcPattern) -> Option<T>) -> Vec<T> {
    let mut found = Vec::new();

    unsafe {
        if FcInit() == 0 {
            return found;
        }

        let set = FcConfigGetFonts(std::ptr::null_mut(), FcSetSystem);

        if set.is_null() {
            return found;
        }

        for index in 0..usize::try_from((*set).nfont).unwrap_or(0) {
            found.extend(ask(*(*set).fonts.add(index)));
        }
    }

    found.sort();
    found.dedup();

    found
}

fn word(font: *mut FcPattern, name: &CStr) -> Option<String> {
    let mut word = std::ptr::null_mut();

    // SAFETY: the font is one of fontconfig's own, and the word is copied before anything else
    unsafe {
        (FcPatternGetString(font, name.as_ptr(), 0, &mut word) == FcResultMatch)
            .then(|| CStr::from_ptr(word.cast()).to_string_lossy().into_owned())
    }
}

/// Every font file fontconfig knows.
fn known() -> Vec<String> {
    of_each(|font| word(font, FC_FILE))
}

fn is_colored(font: *mut FcPattern) -> bool {
    let mut color = 0;

    // SAFETY: as above
    unsafe { FcPatternGetBool(font, FC_COLOR.as_ptr(), 0, &mut color) == FcResultMatch && color != 0 }
}

fn has_letters(font: *mut FcPattern, wanted: &str) -> bool {
    let mut letters = std::ptr::null_mut();

    // SAFETY: as above
    unsafe {
        FcPatternGetCharSet(font, FC_CHARSET.as_ptr(), 0, &mut letters) == FcResultMatch
            && wanted.chars().all(|letter| FcCharSetHasChar(letters, letter.into()) != 0)
    }
}

/// The fonts a time can be written with, ours first.
pub fn families() -> &'static [String] {
    static FAMILIES: LazyLock<Vec<String>> = LazyLock::new(|| {
        let mut families = of_each(|font| word(font, FC_FAMILY).filter(|_| !is_colored(font) && has_letters(font, "0123456789:")));

        // a hidden one has a point before its name
        families.retain(|name| !name.starts_with('.') && !name.starts_with("Amend4 Symbols"));
        families.sort_by_key(|name| (!name.starts_with("Amend4"), name.to_lowercase()));

        families
    });

    &FAMILIES
}

/// A font with emoji in colour.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EmojiFont {
    pub name: String,
    pub file: PathBuf,
    /// Which one it is, in a file that holds several.
    pub index: u32,
}

fn emoji_font(font: *mut FcPattern) -> Option<EmojiFont> {
    let mut index = 0;

    // SAFETY: as above
    let known = unsafe { FcPatternGetInteger(font, FC_INDEX.as_ptr(), 0, &mut index) == FcResultMatch };

    Some(EmojiFont {
        name: word(font, FC_FAMILY)?,
        file: PathBuf::from(word(font, FC_FILE)?),
        // the upper half names a style of a variable font
        index: if known { index as u32 & 0xffff } else { 0 },
    })
}

/// The file fontconfig itself takes for emoji.
fn preferred_emoji() -> Option<PathBuf> {
    // SAFETY: both patterns are ours, and are given back
    unsafe {
        if FcInit() == 0 {
            return None;
        }

        let wanted = FcNameParse(c"emoji".as_ptr().cast());

        if wanted.is_null() {
            return None;
        }

        FcConfigSubstitute(std::ptr::null_mut(), wanted, FcMatchPattern);
        FcDefaultSubstitute(wanted);

        let mut result = FcResultMatch;

        let found = FcFontMatch(std::ptr::null_mut(), wanted, &mut result);

        FcPatternDestroy(wanted);

        if found.is_null() {
            return None;
        }

        let file = word(found, FC_FILE);

        FcPatternDestroy(found);

        file.map(PathBuf::from)
    }
}

/// The fonts with emoji in colour, the one the system prefers first.
pub fn emoji() -> &'static [EmojiFont] {
    static EMOJI: LazyLock<Vec<EmojiFont>> = LazyLock::new(|| {
        let fonts = of_each(|font| emoji_font(font).filter(|_| is_colored(font) && has_letters(font, "😀")));

        in_order(fonts, preferred_emoji().as_deref())
    });

    &EMOJI
}

/// One for every name, since a font may be there in several formats.
fn in_order(mut fonts: Vec<EmojiFont>, preferred: Option<&Path>) -> Vec<EmojiFont> {
    fonts.sort_by_key(|font| (Some(font.file.as_path()) != preferred, font.name.to_lowercase()));

    let mut names = HashSet::new();

    fonts.retain(|font| names.insert(font.name.clone()));

    fonts
}

fn rejecting(files: &[String]) -> String {
    let globs: String = files
        .iter()
        .map(|file| {
            let file = file.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");

            format!("      <glob>{file}</glob>\n")
        })
        .collect();

    format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n  \
         <selectfont>\n    <rejectfont>\n{globs}    </rejectfont>\n  </selectfont>\n</fontconfig>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_outlines_are_usable() {
        let folder = std::env::temp_dir().join(format!("amend4-fonts-{}", std::process::id()));

        fs::create_dir_all(&folder).unwrap();

        let (ours, bitmap) = (folder.join("ours.ttf"), folder.join("bitmap.pcf"));

        fs::write(&ours, FONTS[0].1).unwrap();
        fs::write(&bitmap, b"\x01fcp and more").unwrap();

        assert!(usable(&ours));
        assert!(!usable(&bitmap));
        assert!(!usable(&folder.join("gone.ttf")));

        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn every_icon_is_in_both_fonts() {
        let names = include_str!("ui/icons.rs").lines().filter_map(|line| line.strip_prefix("pub const ")?.split_once(": &str = \"\\u{"));

        let icons: Vec<(&str, char)> = names
            .map(|(name, rest)| (name, u32::from_str_radix(rest.split('}').next().unwrap(), 16).ok().and_then(char::from_u32).unwrap()))
            .collect();

        assert!(icons.len() > 100);

        // tools/build-fonts.sh puts a new one into the outlined font
        for (file, bytes) in &FONTS[2..] {
            let font = ttf_parser::Face::parse(bytes, 0).unwrap();

            let missing: Vec<&str> = icons.iter().filter(|(_, icon)| font.glyph_index(*icon).is_none()).map(|(name, _)| *name).collect();

            assert!(missing.is_empty(), "{file} has no {missing:?}");
        }
    }

    #[test]
    fn the_preferred_emoji_font_comes_first() {
        let font = |name: &str, file: &str| EmojiFont { name: String::from(name), file: PathBuf::from(file), index: 0 };

        let fonts = vec![font("Noto Color Emoji", "/a.ttf"), font("Twemoji", "/b.ttf"), font("Twemoji", "/c.ttf")];

        let names = |preferred: Option<&str>| {
            in_order(fonts.clone(), preferred.map(Path::new)).into_iter().map(|font| font.file).collect::<Vec<_>>()
        };

        assert_eq!(names(Some("/c.ttf")), [PathBuf::from("/c.ttf"), PathBuf::from("/a.ttf")]);
        assert_eq!(names(None), [PathBuf::from("/a.ttf"), PathBuf::from("/b.ttf")]);
    }

    #[test]
    fn names_of_files_do_not_break_the_rules() {
        let text = rejecting(&[String::from("/fonts/A & <B>.ttf")]);

        assert!(text.contains("<glob>/fonts/A &amp; &lt;B&gt;.ttf</glob>"));
    }
}
