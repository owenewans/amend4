use std::any::TypeId;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use amane::{Color, Service, Watch};
use serde::Deserialize;
use serde_json::Value;

use super::held::shared;
use super::{find, greet, ini, qt, steam, telegram, zip};
use crate::config::{Mode, Settings, write_as, write_atomically};
use crate::i18n::{self, t};
use crate::paths;
use crate::theme::{Scheme, mix, parse_hex, terminal_colors};

pub const GTK: &str = "gtk";

const KEPT: &str = "looks.json";
const OWN: &str = "looks";
const ABOUT: &str = "look.json";

macro_rules! ready {
    ($($id:literal: $($file:literal),*;)+) => {
        &[$(($id, include_str!(concat!("../../assets/looks/", $id, "/look.json")), &[$(($file, include_str!(concat!("../../assets/looks/", $id, "/", $file)))),*])),+]
    };
}

type Ready = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

const READY: &[Ready] = ready! {
    "blender": "amend4.py";
    "btop": "btop.theme";
    "donut": ;
    "firefox": "firefox.css";
    "foot": ;
    "gtk": "gtk3.css", "gtk4.css";
    "keepassxc": ;
    "krita": "krita.colors";
    "localsend": ;
    "mpv": "mpv.conf";
    "nano": "nanorc";
    "obs": "obs.ovt";
    "qbittorrent": "config.json", "../qt/qt.qss";
    "qt": "qt.qss";
    "steam": ;
    "telegram": "telegram.tdesktop-theme";
    "vim": "colors.vim", "plugin.vim";
    "wezterm": "wezterm.toml", "wezterm.lua";
    "wofi": "wofi.css";
    "zed": "zed.json";
};

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    #[serde(skip)]
    pub id: String,
    #[serde(skip)]
    pub own: bool,
    #[serde(skip)]
    templates: BTreeMap<String, String>,

    pub name: String,
    pub icon: String,
    pub about: Words,
    pub hidden: bool,
    pub warns: Warning,
    programs: Vec<String>,
    homes: Vec<String>,
    has: String,
    files: BTreeMap<String, String>,
    packs: BTreeMap<String, BTreeMap<String, String>>,
    new: BTreeMap<String, String>,
    lines: Vec<Line>,
    blocks: Vec<Block>,
    values: Vec<Entry>,
    json: Vec<Entry>,
    busy: Vec<String>,
    after: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Words {
    en: String,
    ru: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Warning {
    pub title: Words,
    pub text: Words,
    pub change: Words,
}

impl Words {
    pub fn text(&self) -> &str {
        if i18n::russian() && !self.ru.is_empty() { &self.ru } else { &self.en }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Line {
    file: String,
    line: String,
    first: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Block {
    file: String,
    from: String,
    sign: String,
    first: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Entry {
    file: String,
    section: String,
    key: String,
    value: Value,
}

#[derive(Default)]
pub struct Looks {
    pub list: Vec<Look>,
    pub waiting: HashSet<String>,
    pub broken: Vec<(String, String)>,
}

shared!(Looks);

impl Service for Looks {
    fn new() -> Self {
        let (list, broken) = all();

        Self { list: list.into_iter().filter(Look::is_here).collect(), waiting: HashSet::new(), broken }
    }

    fn listen() {}
}

struct Done {
    waits: bool,
    changed: bool,
}

type Kept = BTreeMap<String, Option<Value>>;

static WORK: Mutex<Option<(Scheme, Mode, Scheme)>> = Mutex::new(None);

fn all() -> (Vec<Look>, Vec<(String, String)>) {
    let ready = READY.iter().map(|(id, about, files)| {
        let templates = files.iter().map(|(name, text)| (String::from(*name), String::from(*text))).collect();

        read(id, about, templates, false)
    });

    let folder = paths::settings("amend4").join(OWN);

    let own = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| {
        let id = entry.file_name().into_string().ok()?;
        let about = fs::read_to_string(entry.path().join(ABOUT)).ok()?;

        let templates = fs::read_dir(entry.path())
            .ok()?
            .flatten()
            .filter_map(|file| Some((file.file_name().into_string().ok()?, fs::read_to_string(file.path()).ok()?)))
            .collect();

        Some(read(&id, &about, templates, true))
    });

    let mut looks: BTreeMap<String, Look> = BTreeMap::new();
    let mut broken = Vec::new();

    for look in ready.chain(own) {
        match look {
            Ok(look) => drop(looks.insert(look.id.clone(), look)),
            Err(trouble) => broken.push(trouble),
        }
    }

    let mut list: Vec<Look> = looks.into_values().collect();

    list.sort_by_key(|look| look.name.to_lowercase());

    (list, broken)
}

fn read(id: &str, about: &str, templates: BTreeMap<String, String>, own: bool) -> Result<Look, (String, String)> {
    let look: Look = serde_json::from_str(about).map_err(|error| (String::from(id), error.to_string()))?;

    let packed = look.packs.values().flatten().filter(|(name, _)| !is_picture(name)).map(|(_, from)| from);
    let wanted = look.files.values().chain(packed).chain(look.new.values()).chain(look.blocks.iter().map(|block| &block.from));

    if let Some(missing) = wanted.into_iter().find(|name| !templates.contains_key(*name)) {
        return Err((String::from(id), format!("there is no {missing}")));
    }

    let name = if look.name.is_empty() { String::from(id) } else { look.name.clone() };

    let icon = if look.icon.is_empty() { String::from(id) } else { look.icon.clone() };

    Ok(Look { id: String::from(id), own, templates, name, icon, ..look })
}

impl Look {
    pub fn asks_first(&self) -> bool {
        self.hidden || self.warns != Warning::default()
    }

    fn is_here(&self) -> bool {
        let flatpak = |id: &str| paths::flatpaks().iter().any(|folder| folder.join(format!("applications/{id}.desktop")).is_file());

        self.programs.is_empty() || self.programs.iter().any(|program| find(program).is_some() || paths::expand(program).is_file() || flatpak(program))
    }

    fn places(&self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> =
            self.homes.iter().flat_map(|home| spread(&place(home))).filter(|home| self.has.is_empty() || home.join(&self.has).is_file()).collect();

        found.sort();
        found.dedup();

        found
    }

    fn is_worn(&self) -> bool {
        self.places().iter().any(|home| self.files.keys().chain(self.packs.keys()).any(|to| home.join(to).is_file()))
    }

    fn is_busy(&self) -> bool {
        !self.busy.is_empty() && running().iter().any(|name| self.busy.contains(name))
    }

    fn put_on(&self, paint: &Paint, kept: &mut Kept) -> io::Result<Done> {
        let mut waits = false;
        let mut changed = false;

        for home in self.places() {
            let paint = Paint { home: &home, ..*paint };

            for (to, from) in &self.files {
                changed |= save(&home.join(to), paint.fill(&self.templates[from]))?;
            }

            for (to, inside) in &self.packs {
                changed |= save(&home.join(to), self.pack(inside, &paint)?)?;
            }

            for (to, from) in &self.new {
                let file = choice(&home, to);

                if !file.exists() || kept.contains_key(&key(&file, "", "")) {
                    changed |= save(&file, paint.fill(&self.templates[from]))?;

                    kept.insert(key(&file, "", ""), None);
                }
            }

            for line in &self.lines {
                let file = choice(&home, &line.file);

                changed |= save(&file, with_line(&load(&file)?, &paint.fill(&line.line), line.first))?;
            }

            for block in &self.blocks {
                let file = choice(&home, &block.file);

                changed |= save(&file, with_block(&load(&file)?, &block.sign, Some(&paint.fill(&self.templates[&block.from])), block.first))?;
            }

            let changes = self.values.iter().map(|entry| (entry, false)).chain(self.json.iter().map(|entry| (entry, true)));

            for (entry, json) in changes {
                let file = choice(&home, &entry.file);
                let known = load(&file)?;
                let value = paint.value(&entry.value);

                let old = if json { json_get(&known, &entry.key) } else { ini::get(&known, &entry.section, &entry.key).map(Value::String) };

                if old.as_ref() == Some(&value) {
                    continue;
                }

                if self.is_busy() {
                    waits = true;

                    continue;
                }

                let text = if json {
                    json_with(&known, &entry.key, Some(&value)).ok_or_else(|| io::Error::other(format!("{} could not be read", file.display())))?
                } else {
                    ini::with(&known, &entry.section, &entry.key, Some(&plain(&value)))
                };

                if !file.exists() {
                    kept.insert(key(&file, "", ""), None);
                }

                kept.entry(key(&file, &entry.section, &entry.key)).or_insert(old);

                changed |= save(&file, &text)?;
            }
        }

        if self.id == telegram::LOOK {
            waits |= self.choose_in_telegram(paint.mode == Mode::Dark, kept)?;
        }

        if self.id == steam::LOOK {
            let standing = steam::put_on(&self.places(), &steam_copies(), paint.night, &|| self.is_busy())?;

            (waits, changed) = (waits | standing.waits, changed | standing.changed);
        }

        Ok(Done { waits, changed })
    }

    fn choose_in_telegram(&self, dark: bool, kept: &mut Kept) -> io::Result<bool> {
        let (folder, theme, copies) = telegram_places();

        if !folder.is_dir() && paths::home().join(".var/app/org.telegram.desktop").is_dir() {
            return Err(io::Error::other(telegram::by_hand()));
        }

        let mut before = kept.get(telegram::LOOK).cloned().flatten().and_then(|value| serde_json::from_value(value).ok());

        let standing = telegram::choose(&folder, &theme, dark, &copies, &mut before, &|| self.is_busy())?;

        if standing == telegram::Standing::Left && before.is_some() {
            return Err(io::Error::other(t("Another theme was chosen in Telegram, turn this off and on to take ours", "В Telegram выбрана другая тема, выключите и включите этот пункт, чтобы вернуть нашу")));
        }

        if let Some(before) = before {
            kept.insert(String::from(telegram::LOOK), serde_json::to_value(before).ok());
        }

        Ok(standing == telegram::Standing::Waits)
    }

    fn put_telegram_back(&self, kept: &mut Kept) -> io::Result<bool> {
        let (folder, theme, copies) = telegram_places();

        let mut before = kept.get(telegram::LOOK).cloned().flatten().and_then(|value| serde_json::from_value(value).ok());

        let is_ours = before.is_some();

        let waits = match telegram::put_back(&folder, &theme, &copies, &mut before, &|| self.is_busy()) {
            Err(_) if !is_ours => false,
            standing => standing? == telegram::Standing::Waits,
        };

        if !waits {
            kept.remove(telegram::LOOK);

            let _ = fs::remove_dir_all(copies);
        }

        Ok(waits)
    }

    fn pack(&self, inside: &BTreeMap<String, String>, paint: &Paint) -> io::Result<Vec<u8>> {
        let mut files = Vec::new();

        for (name, from) in inside {
            let bytes = if is_picture(name) {
                let color = parse_hex(&paint.fill(from)).ok_or_else(|| io::Error::other(format!("{from} is not a color")))?;

                plain_picture(color)?
            } else {
                paint.fill(&self.templates[from]).into_bytes()
            };

            files.push((name.as_str(), bytes));
        }

        Ok(zip::pack(&files))
    }

    fn take_off(&self, paint: &Paint, kept: &mut Kept) -> io::Result<Done> {
        let mut changed = false;

        let is_kept = |home: &Path| self.values.iter().chain(&self.json).any(|entry| kept.contains_key(&key(&choice(home, &entry.file), &entry.section, &entry.key)));

        if self.places().iter().any(|home| is_kept(home)) && self.is_busy() {
            return Ok(Done { waits: true, changed });
        }

        for home in self.places() {
            let paint = Paint { home: &home, ..*paint };

            for block in &self.blocks {
                let file = choice(&home, &block.file);
                let known = load(&file)?;
                let rest = with_block(&known, &block.sign, None, block.first);

                if rest != known {
                    changed |= leave(&file, &rest)?;
                }
            }

            for line in &self.lines {
                let file = choice(&home, &line.file);
                let wanted = paint.fill(&line.line);
                let known = load(&file)?;

                let rest: String = known.split_inclusive('\n').filter(|known| known.trim() != wanted).collect();

                if rest != known {
                    changed |= leave(&file, &rest)?;
                }
            }

            for (entry, json) in self.values.iter().map(|entry| (entry, false)).chain(self.json.iter().map(|entry| (entry, true))) {
                let file = choice(&home, &entry.file);

                let Some(old) = kept.remove(&key(&file, &entry.section, &entry.key)) else {
                    continue;
                };

                let known = load(&file)?;

                let text = if json {
                    json_with(&known, &entry.key, old.as_ref())
                } else {
                    Some(ini::with(&known, &entry.section, &entry.key, old.as_ref().map(plain).as_deref()))
                };

                if let Some(text) = text {
                    changed |= leave(&file, &text)?;
                }
            }

            for file in self.values.iter().chain(&self.json).map(|entry| choice(&home, &entry.file)) {
                if kept.remove(&key(&file, "", "")).is_some() && is_hollow(&load(&file)?) {
                    changed |= leave(&file, "")?;
                }
            }

            let made = self.new.keys().map(|to| choice(&home, to)).filter(|file| kept.remove(&key(file, "", "")).is_some());

            for file in self.files.keys().chain(self.packs.keys()).map(|to| home.join(to)).chain(made).filter(|file| file.is_file()) {
                fs::remove_file(file)?;

                changed = true;
            }
        }

        let mut waits = self.id == telegram::LOOK && self.put_telegram_back(kept)?;

        if self.id == steam::LOOK {
            let standing = steam::take_off(&steam_copies(), &|| self.is_busy())?;

            (waits, changed) = (waits | standing.waits, changed | standing.changed);
        }

        Ok(Done { waits, changed })
    }
}

pub fn export(scheme: &Scheme, mode: Mode, night: &Scheme) {
    if greet::active() {
        return;
    }

    let colors = (*scheme, mode, *night);

    thread::spawn(move || apply(Some(colors)));
}

pub fn serve() {
    const STEP: Duration = Duration::from_secs(15);
    const GLANCE: Duration = Duration::from_secs(2);

    thread::spawn(|| {
        let news = Watch::new([TypeId::of::<Settings>(), TypeId::of::<Looks>()]);

        let mut known = wanted();
        let mut last = Instant::now();
        let mut was_busy = false;

        loop {
            let waits = !Looks::read().waiting.is_empty();

            news.wait(waits.then_some(GLANCE));

            let now = wanted();
            let is_busy = waits && waits_for_a_program();

            if now != known || (waits && (last.elapsed() >= STEP || (was_busy && !is_busy))) {
                apply(None);

                known = now;
                last = Instant::now();
            }

            was_busy = is_busy;
        }
    });
}

fn waits_for_a_program() -> bool {
    let waiting: Vec<Look> = {
        let looks = Looks::read();

        looks.list.iter().filter(|look| looks.waiting.contains(&look.id)).cloned().collect()
    };

    waiting.iter().any(Look::is_busy)
}

fn wanted() -> (bool, bool, Vec<String>, Vec<String>) {
    let settings = Settings::read();
    let theme = &settings.config.theme;

    (theme.gtk, theme.programs, theme.without.clone(), theme.opened.clone())
}

pub fn dressed(name: &str, program: &str, rest: &str) -> Option<String> {
    match name {
        "keepassxc" | "throne" => {
            let is_on = !qt::is_on() && paths::settings("gtk-3.0/amend4.css").is_file();

            is_on.then(|| format!("QT_QPA_PLATFORMTHEME=gtk3 exec {program} {rest}"))
        }
        "qv4l2" | "qvidcap" => {
            let sheet = paths::state("theme").join("qt/qt.qss");

            sheet.is_file().then(|| format!("exec {program} -stylesheet {} {rest}", super::quote(&sheet.to_string_lossy())))
        }
        _ => None,
    }
}

pub fn switch(id: &str, on: bool) {
    let id = String::from(id);

    Settings::change(move |config| {
        config.theme.without.retain(|other| *other != id);

        if !on {
            config.theme.without.push(id);
        }
    });
}

pub fn open(id: &str) {
    let id = String::from(id);

    Settings::change(move |config| {
        config.theme.without.retain(|other| *other != id);

        if !config.theme.opened.contains(&id) {
            config.theme.opened.push(id);
        }
    });
}

pub fn switch_all(on: bool) {
    Settings::change(move |config| config.theme.programs = on);
}

fn apply(colors: Option<(Scheme, Mode, Scheme)>) {
    let mut known = WORK.lock().unwrap_or_else(PoisonError::into_inner);

    if colors.is_some() {
        *known = colors;
    }

    let Some((scheme, mode, night)) = known.as_ref() else {
        return;
    };

    let (gtk, programs, without, opened) = wanted();

    let paint = Paint { scheme, night, mode: *mode, home: Path::new("") };

    let (list, mut broken) = all();

    let file = paths::state("theme").join(KEPT);

    let mut kept: Kept = fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();

    let before = kept.clone();

    let mut waiting = HashSet::new();
    let mut here = Vec::new();

    for look in list {
        let is_opened = !look.asks_first() || opened.contains(&look.id);

        if !is_opened && look.is_worn() {
            open(&look.id);

            continue;
        }

        let on = if look.id == GTK { gtk } else { programs && is_opened && !without.contains(&look.id) };

        if on && !look.is_here() {
            continue;
        }

        let done = if on { look.put_on(&paint, &mut kept) } else { look.take_off(&paint, &mut kept) };

        match done {
            Ok(done) => {
                if done.waits {
                    waiting.insert(look.id.clone());
                }

                if done.changed && !look.after.is_empty() {
                    super::start(&look.after);
                }
            }
            Err(error) => {
                eprintln!("amend4: the theme for {} could not be changed: {error}", look.name);

                broken.push((look.id.clone(), error.to_string()));
            }
        }

        if look.is_here() {
            here.push(look);
        }
    }

    if kept != before
        && let Err(error) = write_atomically(&file, &serde_json::to_string_pretty(&kept).unwrap_or_default())
    {
        eprintln!("amend4: could not write {}: {error}", file.display());
    }

    let mut looks = Looks::write();

    (looks.list, looks.waiting, looks.broken) = (here, waiting, broken);
}

fn is_hollow(text: &str) -> bool {
    let is_header = |line: &str| line.is_empty() || (line.starts_with('[') && line.ends_with(']'));

    text.lines().all(|line| is_header(line.trim())) || text.split_whitespace().collect::<String>() == "{}"
}

#[derive(Clone, Copy)]
struct Paint<'a> {
    scheme: &'a Scheme,
    night: &'a Scheme,
    mode: Mode,
    home: &'a Path,
}

impl Paint<'_> {
    fn fill(&self, template: &str) -> String {
        let mut text = String::with_capacity(template.len());
        let mut rest = template;

        while let Some(start) = rest.find('@') {
            let (before, from) = rest.split_at(start);

            text.push_str(before);

            let word = from[1..].find('@').map(|end| &from[1..=end]);

            match word.and_then(|word| Some((word, self.word(word)?))) {
                Some((word, value)) => {
                    text.push_str(&value);

                    rest = &from[word.len() + 2..];
                }
                None => {
                    text.push('@');

                    rest = &from[1..];
                }
            }
        }

        text + rest
    }

    fn value(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.fill(text)),
            Value::Object(entries) => Value::Object(entries.iter().map(|(name, value)| (name.clone(), self.value(value))).collect()),
            Value::Array(values) => Value::Array(values.iter().map(|value| self.value(value)).collect()),
            other => other.clone(),
        }
    }

    fn word(&self, word: &str) -> Option<String> {
        let is_dark = self.mode == Mode::Dark;

        if let Some((dark, light)) = word.split_once('|') {
            return self.word(if is_dark { dark } else { light });
        }

        match word {
            "mode" => return Some(String::from(if is_dark { "dark" } else { "light" })),
            "is_dark" => return Some(is_dark.to_string()),
            "home" => return Some(self.home.to_string_lossy().into_owned()),
            "state" => return Some(paths::state("theme").to_string_lossy().into_owned()),
            _ => {}
        }

        let (color, form) = word.split_once(':').unwrap_or((word, ""));

        let color = self.color(color)?;
        let hex = color.hex();

        Some(match form {
            "" => hex,
            "bare" => String::from(hex.trim_start_matches('#')),
            "rgb" => format!("{}, {}, {}", color.red(), color.green(), color.blue()),
            "short" => format!("#{:x}{:x}{:x}", color.red() / 17, color.green() / 17, color.blue() / 17),
            _ => return None,
        })
    }

    fn color(&self, word: &str) -> Option<Color> {
        if let Some((from, to)) = word.split_once('+') {
            let (to, part) = to.split_once('*')?;

            return Some(mix(self.color(from)?, self.color(to)?, part.parse::<f32>().ok()?.clamp(0.0, 100.0) / 100.0));
        }

        if let Some(index) = word.strip_prefix("term") {
            return terminal_colors(self.scheme, self.mode).get(index.parse::<usize>().ok()?).copied();
        }

        self.scheme.named().into_iter().find(|(role, _)| *role == word).map(|(_, color)| color)
    }
}

fn place(text: &str) -> PathBuf {
    let (base, rest) = text.split_once('/').unwrap_or((text, ""));

    match base {
        "$CONFIG" => paths::settings(rest),
        "$DATA" => paths::data(rest),
        "$THEME" => paths::state("theme").join(rest),
        "$DOCUMENTS" => documents().join(rest),
        _ => paths::expand(text),
    }
}

fn documents() -> PathBuf {
    let known = fs::read_to_string(paths::settings("user-dirs.dirs")).unwrap_or_default();

    let folder = ini::get(&known, "", "XDG_DOCUMENTS_DIR").map(|path| path.trim_matches('"').replace("$HOME", &paths::home().to_string_lossy()));

    folder.map_or_else(|| paths::home().join("Documents"), PathBuf::from)
}

fn choice(home: &Path, names: &str) -> PathBuf {
    let mut files = names.split('|').map(|name| home.join(name));

    files.clone().find(|file| file.exists()).or_else(|| files.next_back()).unwrap_or_default()
}

fn spread(pattern: &Path) -> Vec<PathBuf> {
    let mut found = vec![PathBuf::new()];

    for part in pattern.components() {
        if part != Component::Normal("*".as_ref()) {
            found.iter_mut().for_each(|path| path.push(part));

            continue;
        }

        found = found.iter().filter_map(|path| fs::read_dir(path).ok()).flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    }

    found
}

fn running() -> HashSet<String> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(|sign: char| sign.is_ascii_digit()))
        .filter_map(|entry| Some(String::from(fs::read_to_string(entry.path().join("comm")).ok()?.trim())))
        .collect()
}

fn key(file: &Path, section: &str, key: &str) -> String {
    format!("{}|{section}|{key}", file.display())
}

fn plain(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), String::from)
}

fn load(file: &Path) -> io::Result<String> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

fn telegram_places() -> (PathBuf, PathBuf, PathBuf) {
    (paths::data("TelegramDesktop/tdata"), documents().join("amend4.tdesktop-theme"), paths::state("theme").join(telegram::LOOK))
}

fn steam_copies() -> PathBuf {
    paths::state("theme").join(steam::LOOK)
}

fn is_picture(name: &str) -> bool {
    name.ends_with(".png")
}

fn plain_picture(color: Color) -> io::Result<Vec<u8>> {
    const SIDE: u32 = 64;

    let mut bytes = Vec::new();

    let mut encoder = png::Encoder::new(&mut bytes, SIDE, SIDE);

    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);

    let mut writer = encoder.write_header()?;

    writer.write_image_data(&[color.red(), color.green(), color.blue()].repeat((SIDE * SIDE) as usize))?;
    writer.finish()?;

    Ok(bytes)
}

fn save(file: &Path, text: impl AsRef<[u8]>) -> io::Result<bool> {
    let text = text.as_ref();

    match fs::read(file) {
        Ok(known) if known == text => return Ok(false),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }

    let target = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());

    let is_private = target.metadata().is_ok_and(|data| data.permissions().mode().trailing_zeros() >= 6);

    write_as(&target, text, if is_private { 0o600 } else { 0o666 })?;

    Ok(true)
}

fn leave(file: &Path, text: &str) -> io::Result<bool> {
    if !text.trim().is_empty() || !file.is_file() || file.is_symlink() {
        return save(file, text);
    }

    fs::remove_file(file).map(|()| true)
}

fn with_block(text: &str, sign: &str, block: Option<&str>, first: bool) -> String {
    let (begin, end) = (format!("{sign} >>> amend4"), format!("{sign} <<< amend4"));

    let mut inside = false;

    let rest: String = text
        .split_inclusive('\n')
        .filter(|line| {
            let was_inside = inside;

            match line.trim() {
                line if line == begin => inside = true,
                line if line == end => inside = false,
                _ => {}
            }

            !inside && !was_inside
        })
        .collect();

    let Some(block) = block else {
        return rest;
    };

    let block = format!("{begin}\n{}\n{end}\n", block.trim_end());

    if first {
        return block + &rest;
    }

    let gap = if rest.is_empty() || rest.ends_with('\n') { "" } else { "\n" };

    rest + gap + &block
}

fn with_line(text: &str, line: &str, first: bool) -> String {
    if text.lines().any(|known| known.trim() == line) {
        return String::from(text);
    }

    if first {
        return format!("{line}\n{text}");
    }

    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };

    format!("{text}{gap}{line}\n")
}

fn json_get(text: &str, key: &str) -> Option<Value> {
    let (start, end) = json_place(text, key)?;

    serde_json::from_str(text[start..end].trim()).ok()
}

fn json_with(text: &str, key: &str, value: Option<&Value>) -> Option<String> {
    let known = json_place(text, key);

    match (known, value) {
        (Some((start, end)), Some(value)) => Some(format!("{}{value}{}", &text[..start], &text[end..])),
        (Some((start, end)), None) => {
            let from = text[..start].rfind(&format!("\"{key}\""))?;
            let rest = &text[end..];
            let after = rest.trim_start();

            let (from, rest) = match after.strip_prefix(',') {
                Some(after) => (from, after.trim_start_matches([' ', '\t']).trim_start_matches('\n').trim_start()),
                None => (text[..from].trim_end().trim_end_matches(',').len(), rest),
            };

            Some(format!("{}{rest}", &text[..from]))
        }
        (None, Some(value)) => {
            if text.trim().is_empty() {
                return Some(format!("{{\n  \"{key}\": {value}\n}}\n"));
            }

            let open = signs(text).find(|(_, sign, _)| *sign == '{').map(|(place, ..)| place + 1)?;
            let is_empty = signs(&text[open..]).find(|(_, sign, _)| !sign.is_whitespace()).is_none_or(|(_, sign, _)| sign == '}');

            Some(format!("{}\n  \"{key}\": {value}{}{}", &text[..open], if is_empty { "\n" } else { "," }, &text[open..]))
        }
        (None, None) => Some(String::from(text)),
    }
}

fn signs(text: &str) -> impl Iterator<Item = (usize, char, bool)> + '_ {
    let mut quoted = false;
    let mut escaped = false;
    let mut comment = "";

    text.char_indices().filter_map(move |(place, sign)| {
        let rest = &text[place..];

        if !comment.is_empty() {
            if comment == "//" && sign == '\n' || comment == "/*" && text[..place].ends_with("*/") {
                comment = "";
            } else {
                return None;
            }
        }

        if quoted {
            quoted = escaped || sign != '"';
            escaped = sign == '\\' && !escaped;

            return Some((place, sign, true));
        }

        if rest.starts_with("//") {
            comment = "//";

            return None;
        }

        if rest.starts_with("/*") {
            comment = "/*";

            return None;
        }

        quoted = sign == '"';

        Some((place, sign, quoted))
    })
}

fn json_place(text: &str, key: &str) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut start = None;

    let wanted = format!("\"{key}\"");

    let mut skip = 0;

    for (place, sign, quoted) in signs(text) {
        if place < skip {
            continue;
        }

        if quoted {
            if depth == 1 && start.is_none() && sign == '"' && text[place..].starts_with(&wanted) {
                let after = &text[place + wanted.len()..];

                if let Some(value) = after.trim_start().strip_prefix(':') {
                    let from = text.len() - value.trim_start().len();

                    start = Some(from);
                    skip = from;
                }
            }

            continue;
        }

        match sign {
            '{' | '[' => depth += 1,
            '}' | ']' if depth == 1 && start.is_some() => return start.map(|start| (start, start + text[start..place].trim_end().len())),
            '}' | ']' => depth -= 1,
            ',' if depth == 1 && start.is_some() => return start.map(|start| (start, start + text[start..place].trim_end().len())),
            _ => {}
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn json_with_comments_keeps_them() {
        let text = "// mine\n{\n  // \"theme\": 1,\n  \"font\": {\"theme\": 2}, /* { */\n  \"size\": 3\n}\n";

        assert_eq!(json_get(text, "theme"), None);
        assert_eq!(json_get(text, "size"), Some(json!(3)));
        assert_eq!(json_get(text, "font"), Some(json!({ "theme": 2 })));

        let on = json_with(text, "theme", Some(&json!({ "mode": "a, }" }))).unwrap();

        assert_eq!(json_get(&on, "theme"), Some(json!({ "mode": "a, }" })));
        assert!(on.contains("// mine") && on.contains("\"size\": 3"));

        let off = json_with(&on, "theme", None).unwrap();

        assert_eq!((json_get(&off, "theme"), json_get(&off, "size")), (None, Some(json!(3))));

        let last = json_with("{\"a\": 1, \"b\": 2}", "b", None).unwrap();

        assert_eq!(last, "{\"a\": 1}");
        assert_eq!(json_with("", "a", Some(&json!("x"))).unwrap(), "{\n  \"a\": \"x\"\n}\n");
        assert_eq!(serde_json::from_str::<Value>(&json_with("{}", "a", Some(&json!(1))).unwrap()).unwrap(), json!({ "a": 1 }));
        assert_eq!(json_with("{\"a\": 1}", "a", Some(&json!(2))).unwrap(), "{\"a\": 2}");
    }

    #[test]
    fn colors_are_filled_in() {
        let (scheme, _) = crate::theme::of_picture(Path::new("/nowhere"));

        let paint = Paint { scheme: &scheme, night: &scheme, mode: Mode::Dark, home: Path::new("/h") };

        let primary = scheme.primary.hex();

        assert_eq!(paint.fill("@import a; x@primary@y @primary:bare@ @mode@ @home@"), format!("@import a; x{primary}y {} dark /h", &primary[1..]));
        assert_eq!(paint.fill("@surface+primary*100@ @surface+primary*0@"), format!("{primary} {}", scheme.surface.hex()));
        assert_eq!(paint.fill("me@here.org @nothing@ @"), "me@here.org @nothing@ @");
        assert!(paint.fill("@term3@ @primary:short@").len() == 12);

        let light = Paint { mode: Mode::Light, ..paint };

        assert_eq!(paint.fill("@primary|surface@ a|b"), format!("{primary} a|b"));
        assert_eq!(light.fill("@primary|surface@ a|b"), format!("{} a|b", scheme.surface.hex()));
    }

    #[test]
    fn active_parts_of_telegram_are_light_on_dark() {
        let (_, _, files) = READY.iter().find(|(id, _, _)| *id == "telegram").unwrap();
        let (_, template) = files[0];

        for (name, mode, scheme) in crate::theme::every_palette() {
            let filled = Paint { scheme: &scheme, night: &scheme, mode, home: Path::new("/h") }.fill(template);

            let color = |wanted: &str| {
                let line = filled.lines().find_map(|line| line.strip_prefix(wanted)?.strip_prefix(": ")).unwrap();

                crate::theme::parse_hex(line.trim_end_matches(';')).unwrap()
            };

            let pairs = [
                ("windowFgActive", "windowBgActive", 3.5),
                ("activeButtonFg", "activeButtonBg", 3.5),
                ("activeButtonFgOver", "activeButtonBgOver", 3.5),
                ("windowBgActive", "windowBg", 1.5),
                ("historyTextInFg", "msgInBg", 4.5),
                ("msgInDateFg", "msgInBg", 4.5),
                ("historyLinkInFg", "msgInBg", 3.5),
            ];

            for (front, back, least) in pairs {
                let found = crate::theme::contrast(color(front), color(back));

                assert!(found >= least, "{name} {mode:?} {front} on {back}: {found:.2}");
            }
        }
    }

    #[test]
    fn every_ready_look_can_be_read() {
        let (scheme, _) = crate::theme::of_picture(Path::new("/nowhere"));

        let paint = Paint { scheme: &scheme, night: &scheme, mode: Mode::Light, home: Path::new("/h") };

        for (id, about, files) in READY {
            let templates: BTreeMap<_, _> = files.iter().map(|(name, text)| (String::from(*name), String::from(*text))).collect();

            let look = read(id, about, templates, false).unwrap_or_else(|(id, error)| panic!("{id}: {error}"));

            for (name, text) in &look.templates {
                let filled = paint.fill(text);

                let left = filled.split('@').skip(1).find(|part| {
                    let word = part.split([' ', '\n', '"', ';', ')', '\'', '{', ',']).next().unwrap_or("");

                    scheme.named().iter().any(|(role, _)| word.starts_with(role))
                });

                assert_eq!(left, None, "{id}/{name}");
                assert_eq!(filled.matches('{').count(), filled.matches('}').count(), "{id}/{name}");
            }
        }
    }

    #[test]
    fn a_look_goes_on_and_off_again() {
        let home = std::env::temp_dir().join(format!("amend4-looks-{}", std::process::id()));

        fs::create_dir_all(home.join("a")).unwrap();
        fs::create_dir_all(home.join("b")).unwrap();
        fs::write(home.join("a/prefs"), "").unwrap();
        fs::write(home.join("a/set.ini"), "[Look]\nTheme=old\n").unwrap();
        fs::write(home.join("a/own.css"), "body {}\n").unwrap();
        fs::write(home.join("a/rc"), "set x\n").unwrap();

        let about = json!({
            "homes": [format!("{}/*", home.display())],
            "has": "prefs",
            "files": { "themes/x": "x" },
            "new": { "one|fresh": "x" },
            "blocks": [{ "file": ".rc|rc", "from": "x", "sign": "#" }],
            "lines": [{ "file": "own.css", "line": "@import \"x\";", "first": true }],
            "values": [
                { "file": "set.ini", "section": "Look", "key": "Theme", "value": "amend4" },
                { "file": "made.ini", "section": "Look", "key": "Theme", "value": "amend4" },
            ],
            "json": [{ "file": "set.json", "key": "theme", "value": { "a": "@primary@" } }],
            "packs": { "x.zip": { "x.txt": "x", "x.png": "@primary@" } },
            "hidden": true,
        });

        let look = read("x", &about.to_string(), BTreeMap::from([(String::from("x"), String::from("@primary@"))]), true).unwrap();

        let (scheme, _) = crate::theme::of_picture(Path::new("/nowhere"));
        let paint = Paint { scheme: &scheme, night: &scheme, mode: Mode::Dark, home: Path::new("") };

        let mut kept = Kept::new();

        assert!(look.hidden && !look.is_worn());
        assert!(look.put_on(&paint, &mut kept).unwrap().changed && look.is_worn());
        assert!(!look.put_on(&paint, &mut kept).unwrap().changed);

        let text = |name: &str| fs::read_to_string(home.join(name)).unwrap_or_default();

        assert_eq!((text("a/themes/x"), text("a/fresh")), (scheme.primary.hex(), scheme.primary.hex()));
        assert_eq!(text("a/rc"), format!("set x\n# >>> amend4\n{}\n# <<< amend4\n", scheme.primary.hex()));
        assert_eq!(text("a/own.css"), "@import \"x\";\nbody {}\n");
        assert_eq!(text("a/set.ini"), "[Look]\nTheme=amend4\n");
        assert_eq!(json_get(&text("a/set.json"), "theme"), Some(json!({ "a": scheme.primary.hex() })));
        assert_eq!(text("a/made.ini"), "[Look]\nTheme=amend4\n");
        assert!(!home.join("b/themes").exists());

        let packed = fs::read(home.join("a/x.zip")).unwrap();
        let holds = |part: &[u8]| packed.windows(part.len()).any(|found| found == part);

        assert!(holds(scheme.primary.hex().as_bytes()) && holds(&plain_picture(scheme.primary).unwrap()));

        assert!(look.take_off(&paint, &mut kept).unwrap().changed && !look.is_worn());
        assert!(!look.take_off(&paint, &mut kept).unwrap().changed);
        assert_eq!(text("a/rc"), "set x\n");
        assert!(!home.join("a/made.ini").exists() && !home.join("a/set.json").exists());

        assert_eq!((text("a/own.css"), text("a/set.ini")), (String::from("body {}\n"), String::from("[Look]\nTheme=old\n")));
        assert!(!home.join("a/themes/x").exists() && !home.join("a/x.zip").exists() && !home.join("a/fresh").exists() && kept.is_empty());

        fs::remove_dir_all(home).unwrap();
    }
}
