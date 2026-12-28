//! The fonts the shell brings along, and the fonts of the system it has to stay away from.

use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

use fontconfig_sys::constants::{FC_CHARSET, FC_COLOR, FC_FAMILY, FC_FILE};
use fontconfig_sys::{
    FcCharSetHasChar, FcConfigBuildFonts, FcConfigDestroy, FcConfigGetFonts, FcConfigParseAndLoad, FcConfigSetCurrent, FcInit,
    FcInitLoadConfig, FcPattern, FcPatternGetBool, FcPatternGetCharSet, FcPatternGetString, FcResultMatch, FcSetSystem,
};

use crate::paths;

const FONTS: [(&str, &[u8]); 4] = [
    ("Amend4Sans.ttf", include_bytes!("../assets/fonts/Amend4Sans.ttf")),
    ("Amend4Clock.ttf", include_bytes!("../assets/fonts/Amend4Clock.ttf")),
    ("Amend4Symbols-Outline.ttf", include_bytes!("../assets/fonts/Amend4Symbols-Outline.ttf")),
    ("Amend4Symbols-Fill.ttf", include_bytes!("../assets/fonts/Amend4Symbols-Fill.ttf")),
];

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
fn of_each(ask: impl Fn(*mut FcPattern) -> Option<String>) -> Vec<String> {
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

/// Whether a time can be written with it, in one colour.
fn has_digits(font: *mut FcPattern) -> bool {
    let (mut color, mut letters) = (0, std::ptr::null_mut());

    // SAFETY: as above
    unsafe {
        let colored = FcPatternGetBool(font, FC_COLOR.as_ptr(), 0, &mut color) == FcResultMatch && color != 0;

        !colored
            && FcPatternGetCharSet(font, FC_CHARSET.as_ptr(), 0, &mut letters) == FcResultMatch
            && "0123456789:".chars().all(|letter| FcCharSetHasChar(letters, letter.into()) != 0)
    }
}

/// The fonts to choose from, ours first.
pub fn families() -> &'static [String] {
    static FAMILIES: LazyLock<Vec<String>> = LazyLock::new(|| {
        let mut families = of_each(|font| word(font, FC_FAMILY).filter(|_| has_digits(font)));

        // a hidden one has a point before its name
        families.retain(|name| !name.starts_with('.') && !name.starts_with("Amend4 Symbols"));
        families.sort_by_key(|name| (!name.starts_with("Amend4"), name.to_lowercase()));

        families
    });

    &FAMILIES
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
    fn names_of_files_do_not_break_the_rules() {
        let text = rejecting(&[String::from("/fonts/A & <B>.ttf")]);

        assert!(text.contains("<glob>/fonts/A &amp; &lt;B&gt;.ttf</glob>"));
    }
}
