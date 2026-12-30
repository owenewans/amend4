use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;

use amane::{Apps, Color, Watch};
use ttf_parser::{Face, OutlineBuilder};

use super::held::held;
use super::{dolphin, greet, qt};
use crate::config::{Settings, write_atomically};
use crate::fonts;
use crate::paths;
use crate::theme::{Scheme, luminance, mix};
use crate::ui::tint;

const TABLE: &str = include_str!("../../assets/icons.txt");

const START: &str = "amend4-";
const KIND: u32 = 1;

const FOLDERS: [(&str, u32, u32, u32); 7] =
    [("any", 1, 8, 1024), ("small", 1, 8, 28), ("small@2", 2, 8, 28), ("large", 1, 29, 1024), ("large@2", 2, 29, 1024), ("apps", 1, 8, 1024), ("symbolic", 1, 8, 1024)];

const GENERIC: [&str; 22] = [
    "application-octet-stream",
    "application-x-executable",
    "application-x-generic",
    "application-x-sharedlib",
    "audio-x-generic",
    "font-x-generic",
    "image-x-generic",
    "package-x-generic",
    "text-html",
    "text-plain",
    "text-x-generic",
    "text-x-generic-template",
    "text-x-script",
    "unknown",
    "video-x-generic",
    "x-office-address-book",
    "x-office-calendar",
    "x-office-document",
    "x-office-document-template",
    "x-office-drawing",
    "x-office-presentation",
    "x-office-spreadsheet",
];

static LATEST: Mutex<Option<Scheme>> = Mutex::new(None);
static WORK: Mutex<()> = Mutex::new(());

pub fn export(scheme: &Scheme) {
    *LATEST.lock().unwrap_or_else(PoisonError::into_inner) = Some(*scheme);

    thread::spawn(work);
}

pub fn serve() {
    thread::spawn(|| {
        let news = Watch::new([TypeId::of::<Settings>(), TypeId::of::<Apps>()]);

        let mut known = wanted();

        loop {
            news.wait(None);

            let now = wanted();

            if now == known {
                continue;
            }

            known = now;

            work();
        }
    });
}

fn wanted() -> (bool, bool, usize) {
    let settings = Settings::read();

    let (on, tiles) = (settings.config.theme.icons, settings.config.tint_icons);

    drop(settings);

    (on, tiles, if on && tiles { held::<Apps>().list().len() } else { 0 })
}

fn work() {
    let _alone = WORK.lock().unwrap_or_else(PoisonError::into_inner);

    let latest = *LATEST.lock().unwrap_or_else(PoisonError::into_inner);

    let Some(scheme) = &latest else {
        return;
    };

    let (on, tiles, _) = wanted();

    let on = on && !greet::active();

    let name = on.then(|| name(scheme, tiles)).filter(|name| {
        let made = make(&place().join(name), scheme, tiles);

        if let Err(error) = &made {
            eprintln!("amend4: the icons could not be written: {error}");
        }

        made.is_ok()
    });

    dolphin::export(scheme, name.as_deref());
    qt::export(scheme, name.as_deref());

    if !greet::active() {
        choose(name.as_deref());
        sweep(name.as_deref());
    }
}

fn place() -> PathBuf {
    paths::data("icons")
}

fn name(scheme: &Scheme, tiles: bool) -> String {
    let mut hasher = DefaultHasher::new();

    (KIND, tiles, TABLE).hash(&mut hasher);

    for (_, color) in scheme.named() {
        color.hex().hash(&mut hasher);
    }

    format!("{START}{:08x}", hasher.finish() as u32)
}

pub fn usual(scheme: &Scheme) -> &'static str {
    if luminance(scheme.surface) > 0.5 { "breeze" } else { "breeze-dark" }
}

fn asked() -> Option<String> {
    let output = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "icon-theme"]).stderr(Stdio::null()).output().ok()?;

    let name = String::from_utf8(output.stdout).ok()?;
    let name = name.trim().trim_matches('\'');

    (!name.is_empty()).then(|| String::from(name))
}

fn before() -> PathBuf {
    paths::state("theme").join("icons-before")
}

fn choose(name: Option<&str>) {
    let Some(now) = asked() else {
        return;
    };

    let set = |name: &str| {
        let done = Command::new("gsettings").args(["set", "org.gnome.desktop.interface", "icon-theme", name]).stderr(Stdio::null()).status();

        if !done.is_ok_and(|status| status.success()) {
            eprintln!("amend4: gsettings did not take the icons {name}");
        }
    };

    match name {
        Some(name) if now != name => {
            if !now.starts_with(START)
                && let Err(error) = write_atomically(&before(), &now)
            {
                eprintln!("amend4: could not write {}: {error}", before().display());

                return;
            }

            set(name);
        }
        None if now.starts_with(START) => {
            let old = fs::read_to_string(before()).unwrap_or_default();

            set(if old.is_empty() { "Adwaita" } else { &old });
        }
        _ => {}
    }
}

fn is_ours(folder: &Path) -> bool {
    let name = folder.file_name().and_then(|name| name.to_str()).unwrap_or("");

    name.strip_prefix(START).is_some_and(|rest| rest.len() == 8 && rest.chars().all(|sign| sign.is_ascii_hexdigit()))
        && fs::read_to_string(folder.join("index.theme")).is_ok_and(|text| text.contains("\nName=Amend4\n"))
}

fn sweep(name: Option<&str>) {
    let mut old: Vec<_> = fs::read_dir(place())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_ours(path) && path.file_name().and_then(|own| own.to_str()) != name)
        .collect();

    old.sort_by_key(|path| fs::metadata(path).and_then(|data| data.modified()).ok());

    let kept = usize::from(name.is_some());

    for path in old.iter().take(old.len().saturating_sub(kept)) {
        if let Err(error) = fs::remove_dir_all(path) {
            eprintln!("amend4: could not remove {}: {error}", path.display());
        }
    }
}

fn index(scheme: &Scheme) -> String {
    let before = fs::read_to_string(before()).ok().filter(|name| !name.is_empty()).or_else(asked).filter(|name| !name.starts_with(START)).unwrap_or_else(|| String::from("Adwaita"));

    let mut parents: Vec<&str> = Vec::new();

    if before != "Adwaita" {
        parents.push(&before);
    }

    for name in [usual(scheme), "breeze", "Adwaita", "hicolor"] {
        if !parents.contains(&name) {
            parents.push(name);
        }
    }

    let list = |scale: u32| FOLDERS.iter().filter(|(_, own, _, _)| *own == scale).map(|(name, ..)| *name).collect::<Vec<_>>().join(",");

    let mut text = format!(
        "[Icon Theme]\nName=Amend4\nComment=Material symbols in the colors of the shell\nInherits={}\nBefore={before}\nFollowsColorScheme=true\nExample=folder\nDirectories={}\nScaledDirectories={}\n",
        parents.join(","),
        list(1),
        list(2),
    );

    for (name, scale, least, most) in FOLDERS {
        let size = if name.starts_with("small") { 22 } else { 48 };

        text.push_str(&format!("\n[{name}]\nSize={size}\nScale={scale}\nMinSize={least}\nMaxSize={most}\nType=Scalable\n"));
    }

    text
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Line,
    Folder,
    Tile,
    Page(Paint),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Paint {
    Text,
    Primary,
    Secondary,
    Tertiary,
    Neutral,
    Error,
    Warning,
}

type Icons = BTreeMap<String, (&'static str, Kind, Paint)>;

fn rules() -> Vec<(&'static str, Paint, Vec<&'static str>)> {
    let pages = TABLE.split_once("[page]").map_or("", |(_, pages)| pages);

    let rule = |line: &'static str| {
        let mut words = line.split_whitespace();

        let symbol = words.next()?;

        let paint = match words.next()? {
            "primary" => Paint::Primary,
            "secondary" => Paint::Secondary,
            "tertiary" => Paint::Tertiary,
            "error" => Paint::Error,
            _ => Paint::Neutral,
        };

        Some((symbol, paint, words.collect()))
    };

    pages.lines().filter_map(rule).collect()
}

fn icons(types: &BTreeSet<String>) -> Icons {
    let mut icons = Icons::new();

    let rules = rules();

    for name in types {
        let found = rules.iter().find(|(_, _, words)| words.iter().any(|word| *word == "*" || name.contains(word)));

        if let Some((symbol, paint, _)) = found {
            icons.insert(name.clone(), (symbol, Kind::Page(*paint), Paint::Text));
        }
    }

    let mut part = "";

    for line in TABLE.lines().take_while(|line| *line != "[page]").filter(|line| !line.is_empty()) {
        if line.starts_with('[') {
            part = line;

            continue;
        }

        let mut words = line.split(' ');

        let symbol = words.next().unwrap_or_default();

        let (kind, paint) = match part {
            "[folder]" => (Kind::Folder, Paint::Text),
            "[tile]" => (Kind::Tile, Paint::Text),
            "[error]" => (Kind::Line, Paint::Error),
            "[warning]" => (Kind::Line, Paint::Warning),
            "[accent]" => (Kind::Line, Paint::Primary),
            _ => (Kind::Line, Paint::Text),
        };

        icons.extend(words.map(|name| (String::from(name), (symbol, kind, paint))));
    }

    icons
}

fn types() -> BTreeSet<String> {
    let mut folders = vec![paths::data("mime")];

    folders.extend(paths::folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share").into_iter().map(|folder| folder.join("mime")));

    let known = folders.iter().filter_map(|folder| fs::read_to_string(folder.join("types")).ok());

    let known: BTreeSet<String> = known.flat_map(|text| text.lines().filter(|line| !line.starts_with("inode/")).map(|line| line.replace('/', "-")).collect::<Vec<_>>()).collect();

    known.into_iter().filter(|name| !name.is_empty() && !name.contains(['/', '\0'])).chain(GENERIC.map(String::from)).collect()
}

fn make(folder: &Path, scheme: &Scheme, tiles: bool) -> io::Result<()> {
    if !folder.join("index.theme").is_file() {
        let half = folder.with_extension("part");

        if half.exists() {
            fs::remove_dir_all(&half)?;
        }

        draw(&half, scheme)?;

        fs::write(half.join("index.theme"), index(scheme))?;
        fs::rename(&half, folder)?;
    }

    if tiles {
        programs(&folder.join("apps"), scheme)?;
    }

    Ok(())
}

fn draw(folder: &Path, scheme: &Scheme) -> io::Result<()> {
    let art = folder.join("art");

    fs::create_dir_all(&art)?;

    for name in ["any", "small", "large", "apps", "symbolic"] {
        fs::create_dir_all(folder.join(name))?;
    }

    symlink("small", folder.join("small@2"))?;
    symlink("large", folder.join("large@2"))?;

    let shapes = Shapes::new();

    let mut done: HashMap<(&str, Kind, Paint), String> = HashMap::new();

    let mut file = |symbol: &'static str, kind: Kind, paint: Paint| -> io::Result<String> {
        if let Some(name) = done.get(&(symbol, kind, paint)) {
            return Ok(name.clone());
        }

        let name = format!("{}.svg", done.len());

        fs::write(art.join(&name), picture(&shapes, scheme, symbol, kind, paint))?;

        done.insert((symbol, kind, paint), name.clone());

        Ok(name)
    };

    for (name, (symbol, kind, paint)) in icons(&types()) {
        let line = file(symbol, Kind::Line, paint)?;

        let link = |place: &str, art: &str, name: &str| symlink(format!("../art/{art}"), folder.join(place).join(format!("{name}.svg")));

        if kind == Kind::Line {
            link("any", &line, &name)?;
        } else {
            link("small", &line, &name)?;
            link("large", &file(symbol, kind, paint)?, &name)?;
        }

        link("symbolic", &line, &format!("{name}-symbolic"))?;
    }

    Ok(())
}

struct Shapes(HashMap<&'static str, String>);

struct Outline(String);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push_str(&format!("M{x} {}", SIDE - y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push_str(&format!("L{x} {}", SIDE - y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.push_str(&format!("Q{x1} {} {x} {}", SIDE - y1, SIDE - y));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.push_str(&format!("C{x1} {} {x2} {} {x} {}", SIDE - y1, SIDE - y2, SIDE - y));
    }

    fn close(&mut self) {
        self.0.push('Z');
    }
}

const SIDE: f32 = 960.0;

impl Shapes {
    fn new() -> Self {
        let mut shapes = HashMap::new();

        let points: HashMap<&str, char> = include_str!("../../assets/symbols.txt")
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter_map(|(name, point)| Some((name, char::from_u32(u32::from_str_radix(point, 16).ok()?)?)))
            .collect();

        let Ok(font) = Face::parse(fonts::symbols(), 0) else {
            return Self(shapes);
        };

        for line in TABLE.lines().filter(|line| !line.is_empty() && !line.starts_with('[')) {
            let symbol = line.split(' ').next().unwrap_or_default();

            let named = if symbol == "-" { "folder" } else { symbol };

            let mut outline = Outline(String::new());

            if let Some(glyph) = points.get(named).and_then(|point| font.glyph_index(*point))
                && font.outline_glyph(glyph, &mut outline).is_some()
            {
                shapes.insert(symbol, outline.0);
            }
        }

        Self(shapes)
    }

    fn of(&self, symbol: &str) -> &str {
        self.0.get(symbol).map_or("", String::as_str)
    }
}

fn picture(shapes: &Shapes, c: &Scheme, symbol: &str, kind: Kind, paint: Paint) -> String {
    let shape = shapes.of(symbol);

    let sign = |ink: Color, size: f32, middle: (f32, f32)| {
        let (x, y, scale) = (middle.0 - size / 2.0, middle.1 - size / 2.0, size / SIDE);

        format!("<path transform=\"translate({x} {y}) scale({scale})\" fill=\"{}\" d=\"{shape}\"/>", ink.hex())
    };

    let sized = |inside: String| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\" viewBox=\"0 0 64 64\">{inside}</svg>\n");

    match kind {
        Kind::Line => {
            let (class, color) = match paint {
                Paint::Error => ("ColorScheme-NegativeText", c.error),
                Paint::Warning => ("ColorScheme-NeutralText", c.tertiary),
                Paint::Primary => ("ColorScheme-Highlight", c.primary),
                _ => ("ColorScheme-Text", c.on_surface),
            };

            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 960 960\"><defs><style type=\"text/css\" id=\"current-color-scheme\">.{class} {{ color:{}; }}</style></defs><path class=\"{class}\" style=\"fill:currentColor;stroke:none\" d=\"{shape}\"/></svg>\n",
                color.hex()
            )
        }
        Kind::Folder => {
            let sign = if symbol == "-" { String::new() } else { sign(mix(c.primary, c.on_primary, 0.8), 25.0, (32.0, 38.0)) };

            sized(format!(
                "<path fill=\"{}\" d=\"M5 17a8 8 0 0 1 8-8h11.7a8 8 0 0 1 5.7 2.3L34 15h17a8 8 0 0 1 8 8v20H5z\"/><rect x=\"5\" y=\"20\" width=\"54\" height=\"36\" rx=\"9\" fill=\"{}\"/>{sign}",
                mix(c.primary, c.surface, 0.42).hex(),
                c.primary.hex(),
            ))
        }
        Kind::Tile => sized(format!(
            "<rect x=\"5\" y=\"5\" width=\"54\" height=\"54\" rx=\"16\" fill=\"{}\"/>{}",
            c.primary_container.hex(),
            sign(c.on_primary_container, 34.0, (32.0, 32.0)),
        )),
        Kind::Page(paint) => {
            let (plate, ink) = match paint {
                Paint::Primary => (c.primary_container, c.on_primary_container),
                Paint::Secondary => (c.secondary_container, c.on_secondary_container),
                Paint::Tertiary => (c.tertiary_container, c.on_tertiary_container),
                Paint::Error => (c.error_container, c.on_error_container),
                _ => (mix(c.surface_container_highest, c.on_surface, 0.1), c.on_surface),
            };

            sized(format!(
                "<path fill=\"{}\" d=\"M18 4h21l15 15v32a9 9 0 0 1-9 9H18a9 9 0 0 1-9-9V13a9 9 0 0 1 9-9z\"/><path fill=\"{}\" d=\"M39 4v8a7 7 0 0 0 7 7h8z\"/>{}",
                plate.hex(),
                mix(plate, ink, 0.45).hex(),
                sign(ink, 29.0, (31.5, 38.0)),
            ))
        }
    }
}

fn programs(folder: &Path, c: &Scheme) -> io::Result<()> {
    let apps = held::<Apps>();

    let known: BTreeMap<String, PathBuf> = apps
        .list()
        .iter()
        .filter_map(|app| Some((String::from(app.icon()?), app.icon_path()?.to_path_buf())))
        .filter(|(name, _)| !name.contains('/'))
        .collect();

    drop(apps);

    for (name, path) in known {
        let file = folder.join(format!("{name}.png"));

        if !file.exists()
            && let Some(picture) = tint::whole_tile(&path, c)
        {
            fs::write(file, picture)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Mode;
    use crate::theme::{SCHEMES, ready_made};

    #[test]
    fn every_icon_has_a_shape_and_one_place() {
        let shapes = Shapes::new();

        let mut names = BTreeSet::new();

        for line in TABLE.lines().take_while(|line| *line != "[page]").filter(|line| !line.is_empty() && !line.starts_with('[')) {
            for name in line.split(' ').skip(1) {
                assert!(names.insert(name), "{name} is there twice");
            }
        }

        for line in TABLE.lines().filter(|line| !line.is_empty() && !line.starts_with('[')) {
            let symbol = line.split(' ').next().unwrap();

            assert!(shapes.of(symbol).starts_with('M'), "{symbol} has no shape");
        }
    }

    #[test]
    fn files_get_the_page_of_their_sort() {
        let names = [
            ("application-pdf", "picture_as_pdf"),
            ("application-vnd.openxmlformats-officedocument.spreadsheetml.sheet", "table"),
            ("application-vnd.openxmlformats-officedocument.wordprocessingml.document", "description"),
            ("application-vnd.stardivision.writer", "description"),
            ("application-x-raw-disk-image", "album"),
            ("application-x-cd-image", "album"),
            ("application-vnd.efi.iso", "album"),
            ("application-vnd.appimage", "terminal"),
            ("application-vnd.debian.binary-package", "package_2"),
            ("text-rust", "code"),
            ("text-x-vhdl", "code"),
            ("application-zip", "folder_zip"),
            ("application-x-compressed-tar", "folder_zip"),
            ("application-x-sharedlib", "terminal"),
            ("audio-x-mpegurl", "music_note"),
            ("audio-x-matroska", "music_note"),
            ("video-x-matroska", "movie"),
            ("image-svg+xml", "image"),
            ("text-x-python", "code"),
            ("text-x-csrc", "code"),
            ("text-plain", "description"),
            ("text-x-generic", "description"),
            ("text-x-script", "code"),
            ("x-office-calendar", "calendar_month"),
            ("application-octet-stream", "draft"),
        ];

        let icons = icons(&names.iter().map(|(name, _)| String::from(*name)).collect());

        for (name, symbol) in names {
            assert_eq!(icons[name].0, symbol, "{name}");
        }
    }

    #[test]
    fn a_theme_is_whole_and_found_again() {
        let folder = std::env::temp_dir().join(format!("amend4-iconset-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);

        let scheme = ready_made(SCHEMES[0].0, Mode::Dark).unwrap();

        let theme = folder.join(name(&scheme, false));

        make(&theme, &scheme, false).unwrap();

        for file in ["any/edit-copy.svg", "symbolic/edit-copy-symbolic.svg", "small/folder.svg", "large/folder-music.svg", "small@2/user-home.svg", "large/text-x-script.svg"] {
            let text = fs::read_to_string(theme.join(file)).unwrap();

            assert!(resvg::usvg::Tree::from_str(&text, &resvg::usvg::Options::default()).is_ok(), "{file}");
        }

        assert!(is_ours(&theme) && !is_ours(&folder));

        fs::remove_dir_all(folder).unwrap();
    }
}
