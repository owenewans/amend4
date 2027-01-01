//! The launcher: programs, sums, conversions, the clipboard, emoji, files, commands and the web.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use amane::{
    Apps, Center, Color, Column, DesktopApp, Image, Key, Parent, Rectangle, Row, Scroll, Service,
    Stack, TextInput, Widget, children,
};

use emojis::Emoji;

use crate::config::{LauncherLook, Settings, write_atomically};
use crate::i18n::t;
use crate::paths;
use crate::plugins;
use crate::services::capture::{self, Shot};
use crate::services::clipboard::Clips;
use crate::services::files::{self, Files};
use crate::services::held::{held, shared};
use crate::services::todo::Todo;
use crate::services::{calc, emoji, icon_of, quote, start, todo, wallpapers, web};
use crate::shell::desktop as widgets;
use crate::shell::typing::leave_overview;
use crate::state::{Panel, Panels, focused_output};
use crate::theme::Scheme;
use crate::ui::motion;
use crate::ui::{self, BODY, Items, SMALL, icon, icons, strong, text};
use crate::windows;

const INPUT: &str = "launcher";

/// Seven squares across: the row of programs and the row of modes stand on the same columns.
const ACROSS: usize = 7;
const CELL: f32 = 52.0;
const GAP: f32 = ui::ROW_GAP;

const EDGE: f32 = 12.0;
const FIELD: f32 = 48.0;
const ROW: f32 = 44.0;
const FOOTER: f32 = 40.0;

/// How many rows are in view, unless the launcher is as tall as the screen.
const SHOWN: usize = 6;

/// How many rows there was room for when it was drawn last.
static ROWS: AtomicUsize = AtomicUsize::new(SHOWN);

fn look() -> LauncherLook {
    Settings::read().config.launcher
}

/// The width of what is in it.
fn inside() -> f32 {
    match look() {
        LauncherLook::Card | LauncherLook::Drawer => CELL * 7.0 + GAP * 6.0,
        LauncherLook::Line => 580.0,
        LauncherLook::Sheet | LauncherLook::Merged => 500.0,
    }
}

/// The first characters that lead to a mode.
const MODES: [&str; 6] = ["/", "~", ";", ":", "?", "$"];

/// A way to search that has a name, as in `@files`.
struct Called {
    mode: &'static str,
    symbol: &'static str,
    names: &'static [&'static str],
    does: (&'static str, &'static str),
}

const CALLED: [Called; 9] = [
    Called { mode: "", symbol: icons::APPS, names: &["apps", "app", "programs", "программы", "приложения"], does: ("Programs", "Программы") },
    Called { mode: "$", symbol: icons::TERMINAL, names: &["shell", "command", "cmd", "terminal", "run", "команда", "терминал"], does: ("Run a command", "Выполнить команду") },
    Called { mode: ":", symbol: icons::MOOD, names: &["emoji", "эмодзи", "смайлы"], does: ("Emoji", "Эмодзи") },
    Called { mode: "~", symbol: icons::FOLDER, names: &["files", "file", "файлы", "файл"], does: ("Files", "Файлы") },
    Called { mode: "?", symbol: icons::PUBLIC, names: &["browser", "web", "search", "браузер", "интернет"], does: ("Search the web", "Искать в интернете") },
    Called { mode: ";", symbol: icons::CONTENT_PASTE, names: &["clipboard", "clip", "буфер"], does: ("Clipboard", "Буфер обмена") },
    Called { mode: "/", symbol: icons::BOLT, names: &["actions", "action", "действия"], does: ("Actions of the shell", "Действия оболочки") },
    Called { mode: "=", symbol: icons::CALCULATE, names: &["calc", "math", "калькулятор"], does: ("Calculate", "Посчитать") },
    Called { mode: "+", symbol: icons::ADD_TASK, names: &["todo", "task", "дело"], does: ("New to-do", "Новое дело") },
];

/// The word after the `@` in each layout of the keyboard, and what comes after it.
fn call(typed: &str) -> Option<(Vec<String>, &str)> {
    let typed = typed.trim_start();

    let rest = typed.strip_prefix('@');
    let turned = typed.strip_prefix('"');

    let rest = rest.or(turned)?;

    let (word, after) = rest.split_once(' ').map_or((rest, None), |(word, after)| (word, Some(after)));

    let word = word.to_lowercase();

    let mut words: Vec<String> = other_layout(&word).into_iter().collect();

    if turned.is_none() {
        words.insert(0, word);
    } else if words.is_empty() {
        return None;
    }

    Some((words, after.unwrap_or("")))
}

/// The ways whose name starts like what was typed.
fn suggested(typed: &str) -> Vec<&'static Called> {
    let Some((words, _)) = call(typed).filter(|_| !typed.trim_start().contains(' ')) else {
        return Vec::new();
    };

    let fits = |called: &&Called| words.iter().any(|word| called.names.iter().any(|name| name.starts_with(word.as_str())));

    CALLED.iter().filter(fits).collect()
}

/// What was typed with the sign of the way instead of its name.
fn led(typed: &str) -> Option<String> {
    let (words, after) = call(typed)?;

    let called = CALLED.iter().find(|called| words.iter().any(|word| called.names.contains(&word.as_str())))?;

    Some(format!("{}{}", called.mode, after.trim_start()))
}

pub struct Launcher {
    /// What was typed, with the first character of the mode before it. The field only shows what
    /// comes after, since the row below says which mode it is.
    query: String,
    selected: usize,
    /// The first entry in view.
    top: usize,
    launches: HashMap<String, u32>,
    /// The entries as they were when one of them was chosen. A program that is started moves up
    /// among the others, which must not be seen while the launcher goes.
    kept: Option<Vec<Entry>>,
}

shared!(Launcher);

impl Service for Launcher {
    fn new() -> Self {
        let launches = fs::read_to_string(paths::state("launches.json")).unwrap_or_default();

        Self {
            query: String::new(),
            selected: 0,
            top: 0,
            launches: serde_json::from_str(&launches).unwrap_or_default(),
            kept: None,
        }
    }

    fn listen() {}
}

#[derive(Clone)]
enum Picture {
    Symbol(String),
    /// A program without an icon, by its name.
    None(String),
    File(PathBuf),
    Emoji(&'static Emoji),
}

#[derive(Clone)]
enum Act {
    Launch(DesktopApp),
    Copy(String),
    /// Something that was copied before.
    Clip(u64),
    Todo(String),
    Open(String),
    Run(String),
    Do(fn()),
    Mode(&'static str),
    /// What a plugin found, by its name and the place in its answer.
    Plugin(String, usize),
}

#[derive(Clone)]
struct Entry {
    picture: Picture,
    title: String,
    detail: String,
    act: Act,
}

impl Entry {
    fn new(symbol: &str, title: impl Into<String>, detail: impl Into<String>, act: Act) -> Self {
        Self { picture: Picture::Symbol(String::from(symbol)), title: title.into(), detail: detail.into(), act }
    }
}

pub fn reset() {
    open_with("");
}

/// The mode a query is in, and what is left of it.
fn split(query: &str) -> (&'static str, &str) {
    let query = query.trim_start();

    MODES.into_iter().find_map(|mode| Some((mode, query.strip_prefix(mode)?.trim_start()))).unwrap_or(("", query))
}

/// Opens in one of the modes, by its prefix.
pub fn open_with(text: &str) {
    show(&led(text).unwrap_or_else(|| String::from(text)));
}

/// How well a name matches what was typed; None when it does not.
fn score(name: &str, query: &str) -> Option<i32> {
    let name = name.to_lowercase();

    if name == query {
        return Some(100);
    }

    if name.starts_with(query) {
        return Some(80);
    }

    if name.split([' ', '-', '_', '.']).any(|word| word.starts_with(query)) {
        return Some(60);
    }

    if name.contains(query) {
        return Some(40);
    }

    // the first letters of the words, like "vsc" for "Visual Studio Code"
    let initials: String = name.split([' ', '-']).filter_map(|word| word.chars().next()).collect();

    if query.chars().count() > 1 && initials.starts_with(query) {
        return Some(35);
    }

    // the first word with letters left out, like "frfx", but no fewer than half of them: less is chance
    let word = name.split(' ').next().unwrap_or("");

    let (typed, whole) = (query.chars().count(), word.chars().count());

    let mut letters = word.chars();

    let fits = word.chars().next() == query.chars().next() && query.chars().all(|wanted| letters.any(|letter| letter == wanted));

    (typed > 2 && typed * 2 >= whole && fits).then_some(15)
}

const LATIN: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const CYRILLIC: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";

/// What the same keys would have typed in the other layout.
fn other_layout(typed: &str) -> Option<String> {
    let is_cyrillic = typed.chars().any(|letter| CYRILLIC.contains(letter));

    let (from, to) = if is_cyrillic { (CYRILLIC, LATIN) } else { (LATIN, CYRILLIC) };

    let turned: String = typed
        .chars()
        .map(|letter| from.chars().position(|known| known == letter).and_then(|place| to.chars().nth(place)).unwrap_or(letter))
        .collect();

    (turned != typed).then_some(turned)
}

fn score_app(app: &DesktopApp, wanted: &str) -> Option<i32> {
    let program = app.exec().split_whitespace().next().unwrap_or("").rsplit('/').next().unwrap_or("");

    let other = [score(program, wanted), app.description().and_then(|text| score(text, wanted))].into_iter().flatten().max();

    let word = app.words().iter().filter_map(|word| score(word, wanted)).filter(|score| *score >= 40).max();

    score(app.name(), wanted).max(other.max(word).map(|score| score / 2))
}

fn commands() -> Vec<Entry> {
    fn panel(panel: Panel) {
        Panels::show(panel, &focused_output());
    }

    let entry = |symbol, english, russian, action: fn()| Entry::new(symbol, t(english, russian), "", Act::Do(action));

    vec![
        entry(icons::SETTINGS, "Settings", "Настройки", windows::settings::open),
        entry(icons::TIMER, "Tools", "Инструменты", windows::tools::open),
        entry(icons::MONITORING, "Task manager", "Диспетчер задач", windows::tasks::open),
        entry(icons::CHECKLIST, "To-do", "Дела", || panel(Panel::Todo)),
        entry(icons::CONTENT_PASTE, "Clipboard", "Буфер обмена", || panel(Panel::Clipboard)),
        entry(icons::IMAGE, "Choose a wallpaper", "Выбрать обои", || panel(Panel::Wallpapers)),
        entry(icons::SHUFFLE, "Random wallpaper", "Случайные обои", wallpapers::random),
        entry(icons::WIDGETS, "Arrange widgets", "Расставить виджеты", || widgets::set_editing(true)),
        entry(icons::DARK_MODE, "Switch light and dark", "Сменить тему", crate::commands::toggle_mode),
        entry(icons::PHOTO_CAMERA, "Screenshot of an area", "Снимок области", || capture::screenshot(Shot::Region)),
        entry(icons::FULLSCREEN, "Screenshot of the screen", "Снимок экрана", || capture::screenshot(Shot::Screen)),
        entry(icons::EDIT, "Screenshot with notes", "Снимок с пометками", || capture::screenshot(Shot::Edit)),
        entry(icons::QR_CODE_SCANNER, "Read a QR code", "Прочитать QR-код", || capture::screenshot(Shot::Code)),
        entry(icons::VIDEOCAM, "Record the screen", "Записать экран", || capture::toggle_recording(false)),
        entry(icons::COLORIZE, "Pick a color", "Взять цвет с экрана", capture::pick_color),
        entry(icons::LOCK, "Lock", "Заблокировать", crate::services::password::lock),
        entry(icons::REFRESH, "Restart shell", "Перезапустить оболочку", crate::restart::again),
        entry(icons::POWER_SETTINGS_NEW, "Power menu", "Меню питания", || panel(Panel::Power)),
    ]
}

fn entries(query: &str) -> Vec<Entry> {
    let query = query.trim_start();

    let called = suggested(split(query).1);

    if !called.is_empty() {
        return called
            .into_iter()
            .map(|called| Entry::new(called.symbol, format!("@{}", called.names[0]), t(called.does.0, called.does.1), Act::Mode(called.mode)))
            .collect();
    }

    let rest = |prefix: &str| query.strip_prefix(prefix).map(str::trim);

    if let Some(wanted) = rest(";") {
        return clipboard(wanted);
    }

    if let Some(wanted) = rest(":") {
        return emoji::find(wanted, 60)
            .into_iter()
            .map(|emoji| Entry {
                picture: Picture::Emoji(emoji),
                title: String::from(emoji.name()),
                detail: String::new(),
                act: Act::Copy(String::from(emoji.as_str())),
            })
            .collect();
    }

    if let Some(wanted) = rest("~") {
        return found_files(wanted);
    }

    if let Some(wanted) = rest("/") {
        let wanted = wanted.to_lowercase();

        let fitting = |wanted: &str| -> Vec<Entry> {
            commands().into_iter().filter(|entry| wanted.is_empty() || score(&entry.title, wanted).is_some()).collect()
        };

        let found = fitting(&wanted);

        return if found.is_empty() { other_layout(&wanted).map(|turned| fitting(&turned)).unwrap_or_default() } else { found };
    }

    if let Some(wanted) = rest("?") {
        return if wanted.is_empty() { Vec::new() } else { vec![search(wanted)] };
    }

    if let Some(command) = rest("$") {
        return if command.is_empty() { Vec::new() } else { vec![run(command)] };
    }

    if let Some(task) = rest("+") {
        return if task.is_empty() { Vec::new() } else { vec![new_task(task)] };
    }

    if let Some(sum) = rest("=") {
        return sums(sum);
    }

    let (alone, plugged) = plugged(query);

    // a query that starts with the word of a plugin is meant for it
    if alone { plugged } else { everything(query.trim(), plugged) }
}

/// What the plugins found, and whether one of them was asked for by its own word.
fn plugged(query: &str) -> (bool, Vec<Entry>) {
    let (alone, found) = plugins::found(query);

    let entries = found.into_iter().map(|(plugin, index, found)| Entry {
        picture: match found.icon {
            plugins::Icon::Symbol(symbol) => Picture::Symbol(symbol),
            plugins::Icon::File(path) => Picture::File(path),
            plugins::Icon::None => Picture::Symbol(String::from(icons::EXTENSION)),
        },
        title: found.title,
        detail: found.detail,
        act: Act::Plugin(plugin, index),
    });

    (alone, entries.collect())
}

fn sums(query: &str) -> Vec<Entry> {
    if let Some((value, from, result, to)) = calc::conversion(query) {
        let answer = calc::number_text(result);

        let detail = format!("{} {}", calc::shown_number(value), from.name());

        return vec![Entry::new(icons::SWAP_HORIZ, format!("{} {}", calc::shown_number(result), to.name()), detail, Act::Copy(answer))];
    }

    calc::evaluate(query)
        .map(|value| {
            let answer = calc::number_text(value);

            Entry::new(icons::CALCULATE, calc::shown_number(value), query, Act::Copy(answer))
        })
        .into_iter()
        .collect()
}

fn clipboard(wanted: &str) -> Vec<Entry> {
    let wanted = wanted.to_lowercase();

    Clips::read()
        .list
        .iter()
        .filter(|clip| wanted.is_empty() || clip.text.to_lowercase().contains(&wanted))
        // nobody walks further than this, the panel of its own has them all
        .take(300)
        .map(|clip| {
            if let Some(path) = clip.path() {
                let title = t("Picture", "Картинка");

                return Entry { picture: Picture::File(path), title: String::from(title), detail: String::new(), act: Act::Clip(clip.id) };
            }

            let entry = &clip.text;

            let lines = entry.trim().lines().count() as u64;

            let detail = if lines > 1 {
                let word = if crate::i18n::russian() {
                    crate::i18n::plural(lines, "строка", "строки", "строк")
                } else {
                    "lines"
                };

                format!("{lines} {word}")
            } else {
                String::new()
            };

            let title: String = entry.trim().lines().next().unwrap_or("").chars().take(120).collect();

            Entry::new(icons::CONTENT_COPY, title, detail, Act::Clip(clip.id))
        })
        .collect()
}

fn found_files(wanted: &str) -> Vec<Entry> {
    let files = Files::read();

    // while more is typed, the last answer stays until the next one is there
    let related = wanted.starts_with(&files.query) || files.query.starts_with(wanted);

    if wanted.len() < files::SHORTEST || !related {
        return Vec::new();
    }

    let home = paths::home();

    files
        .found
        .iter()
        .map(|path| {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();

            let folder = path.parent().map_or_else(String::new, |folder| match folder.strip_prefix(&home) {
                Ok(inside) if inside.as_os_str().is_empty() => String::from("~"),
                Ok(inside) => format!("~/{}", inside.display()),
                Err(_) => folder.display().to_string(),
            });

            let symbol = if path.is_dir() { icons::FOLDER } else { icons::DESCRIPTION };

            Entry::new(symbol, name, folder, Act::Open(path.to_string_lossy().into_owned()))
        })
        .collect()
}

fn search(wanted: &str) -> Entry {
    let address = format!("{}{}", Settings::read().config.search_url, web::encode(wanted));

    let title = match t("en", "ru") {
        "ru" => format!("Искать «{wanted}»"),
        _ => format!("Search for “{wanted}”"),
    };

    Entry::new(icons::TRAVEL_EXPLORE, title, "", Act::Open(address))
}

/// A new thing to do, with the time that was found in the text.
fn new_task(typed: &str) -> Entry {
    let now = chrono::Local::now().naive_local();

    let (text, due) = todo::parse(typed, now);

    Entry::new(icons::ADD_TASK, text, due.map(|due| due.text(now.date())).unwrap_or_default(), Act::Todo(String::from(typed)))
}

fn run(command: &str) -> Entry {
    Entry::new(icons::TERMINAL, command, "", Act::Run(String::from(command)))
}

fn app_entry(app: &DesktopApp) -> Entry {
    Entry {
        picture: icon_of(app).map_or_else(|| Picture::None(String::from(app.name())), Picture::File),
        title: String::from(app.name()),
        detail: String::new(),
        act: Act::Launch(app.clone()),
    }
}

fn everything(query: &str, plugged: Vec<Entry>) -> Vec<Entry> {
    let apps = held::<Apps>();
    let launcher = Launcher::read();

    let used = |app: &DesktopApp| launcher.launches.get(app.exec()).copied().unwrap_or(0);

    if query.is_empty() {
        let mut list: Vec<&DesktopApp> = apps.list().iter().collect();

        // the list is sorted by name already, so equals stay in that order
        list.sort_by_key(|app| std::cmp::Reverse(used(app)));

        return list.into_iter().map(app_entry).collect();
    }

    let wanted = query.to_lowercase();

    let mut found: Vec<Entry> = if calc::is_sum(query) || calc::conversion(query).is_some() { sums(query) } else { Vec::new() };

    let rank = |typed: &str, turned: Option<&str>| -> Vec<(i32, Entry)> {
        let best = |fits: &dyn Fn(&str) -> Option<i32>| fits(typed).max(turned.and_then(fits).map(|score| score - 10));

        apps.list()
            .iter()
            .filter_map(|app| Some((best(&|wanted| score_app(app, wanted))? + used(app).min(15) as i32, app_entry(app))))
            .chain(commands().into_iter().filter_map(|entry| Some((best(&|wanted| score(&entry.title, wanted))? - 10, entry))))
            .collect()
    };

    let turned = other_layout(&wanted);
    let is_cyrillic = wanted.chars().any(|letter| CYRILLIC.contains(letter));

    let mut ranked = rank(&wanted, turned.as_deref().filter(|_| is_cyrillic));

    if ranked.is_empty() && let Some(turned) = &turned {
        ranked = rank(turned, None);
    }

    ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));

    // programs that fit well stand before what the plugins found, the rest after it
    let good = ranked.iter().take_while(|(score, _)| *score >= 60).count();

    let mut ranked = ranked.into_iter().take(30).map(|(_, entry)| entry);

    found.extend(ranked.by_ref().take(good));
    found.extend(plugged);
    found.extend(ranked);

    found.push(search(query));

    found
}

fn activate(entry: &Entry) {
    if let Act::Mode(mode) = entry.act {
        return show(mode);
    }

    let query = Launcher::read().query.clone();
    let kept = entries(&query);

    Launcher::write().kept = Some(kept);

    Panels::close();

    if matches!(entry.act, Act::Launch(_) | Act::Open(_) | Act::Run(_)) {
        leave_overview();
    }

    match &entry.act {
        Act::Launch(app) => {
            start(app.exec());

            let mut launcher = Launcher::write();

            *launcher.launches.entry(String::from(app.exec())).or_default() += 1;

            let text = serde_json::to_string(&launcher.launches).unwrap_or_default();

            drop(launcher);

            if let Err(error) = write_atomically(&paths::state("launches.json"), &text) {
                eprintln!("amend4: could not remember the launch: {error}");
            }
        }
        Act::Copy(text) => Clips::copy_text(text),
        Act::Clip(id) => Clips::pick(*id),
        Act::Todo(text) => Todo::add(text),
        Act::Open(target) => start(&format!("xdg-open {}", quote(target))),
        Act::Run(command) if !command.is_empty() => start(command),
        Act::Do(action) => action(),
        Act::Plugin(plugin, index) => plugins::choose(plugin, *index),
        Act::Run(_) | Act::Mode(_) => {}
    }
}

/// Nothing is asked for yet.
fn is_idle(query: &str) -> bool {
    query.trim().is_empty()
}

/// The programs used most stand in one row, as icons.
fn is_row(query: &str) -> bool {
    is_idle(query) && look() == LauncherLook::Card
}

/// The web, the terminal and the file search have nothing to list before there are words.
fn is_waiting(query: &str) -> bool {
    // a line is only a line until something is typed
    if is_idle(query) {
        return look() == LauncherLook::Line;
    }

    let (mode, typed) = split(query);

    if !suggested(typed).is_empty() {
        return false;
    }

    match mode {
        "?" | "$" => true,
        "~" => files::is_there() && (typed.trim().len() < files::SHORTEST || Files::read().query != typed.trim()),
        _ => false,
    }
}

/// How many entries are in view.
fn room(query: &str) -> usize {
    if is_row(query) { ACROSS } else { ROWS.load(Ordering::Relaxed) }
}

/// The first entry in view, moved no further than it takes to have the selected one in view.
fn follow(top: usize, selected: usize, room: usize) -> usize {
    top.clamp((selected + 1).saturating_sub(room), selected)
}

/// Keys the field has no use for. There is no field at all in the row of icons, or it would keep
/// the left and right arrows to itself, so typing starts here.
pub fn key(key: Key) {
    let query = Launcher::read().query.clone();

    match key {
        // the field only leaves it to us when there is nothing in it, and then it takes back the mode
        Key::Backspace => {
            let mut query = query;

            query.pop();

            return show(&query);
        }
        Key::Enter => return submit(),
        Key::Tab if !suggested(split(&query).1).is_empty() => return submit(),
        _ => {}
    }

    let count = entries(&query).len();

    if count == 0 || is_waiting(&query) {
        return;
    }

    let mut launcher = Launcher::write();

    launcher.selected = match key {
        Key::Down | Key::Tab | Key::Right => (launcher.selected + 1) % count,
        Key::Up | Key::Left | Key::BackTab => (launcher.selected + count - 1) % count,
        _ => return,
    };

    launcher.top = follow(launcher.top, launcher.selected, room(&query));
}

fn submit() {
    let (query, selected) = {
        let launcher = Launcher::read();

        (launcher.query.clone(), launcher.selected)
    };

    if is_waiting(&query) && is_idle(&query) {
        return;
    }

    if let Some(entry) = entries(&query).get(selected) {
        activate(entry);
    }
}

/// Everything but the rows, from top to bottom.
fn around() -> f32 {
    super::inset() * 2.0 + FIELD + if look() == LauncherLook::Line { 0.0 } else { EDGE + FOOTER }
}

/// How many rows there are when there is only so much room.
fn rows_in(most: f32) -> usize {
    let fits = ((most - around() - EDGE) / ROW).floor().max(3.0) as usize;

    if look() == LauncherLook::Drawer { fits } else { fits.min(SHOWN) }
}

/// How tall it is with a full list.
pub fn tallest(most: f32) -> f32 {
    around() + EDGE + rows_in(most) as f32 * ROW
}

/// `most` is how tall it may be.
pub fn view(c: &Scheme, most: f32) -> Rectangle {
    let look = look();
    let inside = inside();
    let inset = super::inset();

    let bar = look != LauncherLook::Line;
    let around = around();

    ROWS.store(rows_in(most), Ordering::Relaxed);

    let launcher = Launcher::read();

    let query = launcher.query.as_str();
    let entries = launcher.kept.clone().unwrap_or_else(|| entries(query));

    let icons_only = is_row(query);
    let room = room(query);

    let last = entries.len().saturating_sub(room);

    let selected = launcher.selected.min(entries.len().saturating_sub(1));
    let top = launcher.top.min(last);

    let visible = entries.iter().enumerate().skip(top).take(room);

    let (list, tall): (Box<dyn Widget>, f32) = if icons_only {
        let cells = visible.map(|(index, entry)| Box::new(cell(c, entry, index, index == selected)) as Box<dyn Widget>);

        (Box::new(Row::new(cells.collect()).gap(GAP)), CELL)
    } else if is_waiting(query) && (entries.is_empty() || is_idle(query)) {
        (Box::new(Rectangle::new().width(0.0).height(0.0)), 0.0)
    } else if entries.is_empty() {
        (Box::new(ui::boxed(inside, ROW, text(nothing(query), BODY, c.on_surface_variant))), ROW)
    } else {
        let rows: Items = visible.map(|(index, entry)| Box::new(row(c, entry, index, index == selected)) as Box<dyn Widget>).collect();

        let tall = rows.len() as f32 * ROW;

        (Box::new(Column::new(rows).width(Parent)), tall)
    };

    let list = Rectangle::new()
        .width(Parent)
        .height(tall)
        .on_scroll(move |scroll: Scroll| {
            let mut launcher = Launcher::write();

            launcher.top = if scroll.y > 0.0 { (top + 1).min(last) } else { top.saturating_sub(1) };
            launcher.selected = launcher.selected.clamp(launcher.top, launcher.top + room - 1);
        })
        .child(Column::new(vec![list]).width(Parent));

    // an icon alone does not always say what it is, so the field does
    let pointed = entries.iter().enumerate().find(|(index, _)| motion::is_hovered(&cell_id(*index)));

    let named = match pointed {
        Some((_, entry)) if icons_only => Some(entry.title.as_str()),
        None if icons_only && selected > 0 => entries.get(selected).map(|entry| entry.title.as_str()),
        _ => None,
    };

    // it goes on to the end of the screen, whatever is in it
    let tall = if look == LauncherLook::Drawer { most - around - EDGE } else { tall };

    let list = Rectangle::new().width(Parent).height(tall).child(list);

    let height = around + if tall > 0.0 { tall + EDGE } else { 0.0 };

    let field = field(c, query, named, inside);

    let mut parts: Items = Vec::new();

    match look {
        // everything is where the hands are, and the list grows away from them
        LauncherLook::Sheet | LauncherLook::Merged => {
            parts.push(Box::new(modes_bar(c, query, inside)));

            if tall > 0.0 {
                parts.push(Box::new(list));
            }

            parts.push(Box::new(field));
        }
        _ => {
            parts.push(Box::new(field));

            if tall > 0.0 {
                parts.push(Box::new(list));
            }

            if bar {
                parts.push(Box::new(modes_bar(c, query, inside)));
            }
        }
    }

    let sheet = ui::sheet(c, inside + inset * 2.0, height, inset);

    // what it grows out of is what it is made of
    let sheet = if look == LauncherLook::Merged { sheet.fill(Color::TRANSPARENT).border(0.0, Color::TRANSPARENT) } else { sheet };

    sheet.clip().child(Column::new(parts).gap(EDGE).width(Parent))
}

fn field(c: &Scheme, query: &str, named: Option<&str>, width: f32) -> Rectangle {
    const SIZE: f32 = 16.0;

    // the glass stands over the icons of the list, and the text over the names
    const SIDE: f32 = 17.0;
    const APART: f32 = 15.0;

    let (mode, typed) = split(query);

    let hint = named.unwrap_or(match mode {
        "/" => t("Actions", "Действия"),
        "~" => t("Files", "Файлы"),
        ";" => t("Clipboard", "Буфер обмена"),
        ":" => t("Emoji", "Эмодзи"),
        "?" => t("Web", "Интернет"),
        "$" => t("Command", "Команда"),
        _ => t("Search", "Поиск"),
    });

    let hint = text(hint, SIZE, if named.is_some() { c.on_surface } else { c.on_surface_variant });
    let tall = ui::height_of(&hint);

    // beside the cursor, not under it
    let hint = Rectangle::new().width(width - 80.0).height(tall).translate(5.0, 0.0).child(hint.elide());

    let input = || super::typed_into(TextInput::new(INPUT)).size(SIZE).color(c.on_surface).reach(SIDE, 10.0).on_change(changed).on_submit(|_| submit());

    let line = Rectangle::new().width(Parent).height(tall);

    let line = if typed.is_empty() {
        line.child(Stack::new(children![hint, input()]))
    } else {
        line.child(input())
    };

    // a line has nothing else that tells which mode it is in
    let sign = BAR.iter().find(|(prefix, _)| !mode.is_empty() && *prefix == mode).map_or(icons::SEARCH, |(_, symbol)| symbol);

    let mut inside: Items = vec![Box::new(icon(sign, 22.0, c.on_surface_variant)), Box::new(line)];

    if !typed.is_empty() {
        inside.push(Box::new(ui::icon_button(c, "launcher clear", icons::CLOSE, 36.0, ui::Look::Plain, move || show(mode))));
    }

    Rectangle::new()
        .width(Parent)
        .height(FIELD)
        .radius(ui::corner())
        .fill(ui::surface::inner(c.surface_container_highest))
        .padding(amane::Padding { left: SIDE, right: if typed.is_empty() { SIDE } else { 6.0 }, ..Default::default() })
        .align_child(amane::Start, Center)
        .child(Row::new(inside).gap(APART).align(Center).width(Parent))
}

fn cell_id(index: usize) -> String {
    format!("launcher cell {index}")
}

/// A program in the row.
fn cell(c: &Scheme, entry: &Entry, index: usize, selected: bool) -> Rectangle {
    const ICON: f32 = 36.0;

    let id = cell_id(index);

    let symbol = |symbol: &str| ui::boxed(ICON, ICON, icon(symbol, 24.0, c.on_surface_variant));

    let picture = match &entry.picture {
        Picture::File(path) => ui::tint::tile(c, path, ICON, ui::tile_corner(ICON), 0.0),
        Picture::Symbol(name) => symbol(name),
        Picture::Emoji(emoji) => ui::emoji(emoji, ICON).unwrap_or_else(|| symbol(icons::MOOD)),
        Picture::None(name) => ui::stand_in(c, name, ICON),
    };

    let base = if selected { c.secondary_container } else { Color::TRANSPARENT };

    let entry = entry.clone();

    let body = Rectangle::new()
        .width(CELL)
        .height(CELL)
        .radius(ui::squeezed(&id, ui::corner(), 10.0))
        .fill(ui::lit(&id, base, c.on_surface))
        .align_child(Center, Center)
        .child(picture);

    ui::tap(body, &id, move || activate(&entry))
}

/// What can be searched. Each has a first character that leads to it too.
const BAR: [(&str, &str); ACROSS] = [
    ("", icons::APPS),
    ("/", icons::BOLT),
    ("~", icons::FOLDER),
    (";", icons::CONTENT_PASTE),
    (":", icons::MOOD),
    ("?", icons::PUBLIC),
    ("$", icons::TERMINAL),
];

fn modes_bar(c: &Scheme, query: &str, width: f32) -> Row {
    let (mode, _) = split(query);

    let each = (width - GAP * (ACROSS - 1) as f32) / ACROSS as f32;

    let cells = BAR.into_iter().enumerate().map(|(index, (prefix, symbol))| {
        let id = format!("launcher mode {index}");
        let chosen = prefix == mode;

        let (base, ink) =
            if chosen { (c.primary, c.on_primary) } else { (ui::surface::inner(c.surface_container_highest), c.on_surface_variant) };

        let cell = Rectangle::new()
            .width(each)
            .height(FOOTER)
            .fill(ui::lit(&id, base, c.on_surface))
            .align_child(Center, Center)
            .child(icon(symbol, 22.0, ink));

        let cell = ui::chosen_round(&id, cell, (index == 0, index == ACROSS - 1), chosen, FOOTER);

        Box::new(ui::tap(cell, &id, move || switch_to(prefix))) as Box<dyn Widget>
    });

    Row::new(cells.collect()).gap(GAP)
}

/// Goes to a mode with what was typed so far.
fn switch_to(mode: &str) {
    let query = Launcher::read().query.clone();

    let typed = split(&query).1;

    show(&format!("{mode}{}", if suggested(typed).is_empty() { typed } else { "" }));
}

/// Puts a whole query in, as if it had been typed.
fn show(query: &str) {
    TextInput::set_text(INPUT, split(query).1);

    search_for(String::from(query));
}

/// Puts one more letter behind what was typed.
pub fn add(letter: char) {
    let query = Launcher::read().query.clone();

    show(&format!("{query}{letter}"));
}

/// The size of the launcher at its usual height, for a small drawing of it.
pub fn usual() -> (f32, f32) {
    (inside() + super::inset() * 2.0, tallest(f32::MAX))
}

/// Leaves the mode and what was typed. Says whether there was anything to leave.
pub fn back() -> bool {
    if Launcher::read().query.is_empty() {
        return false;
    }

    show("");

    true
}

fn nothing(query: &str) -> &'static str {
    match query.trim_start().chars().next() {
        Some(';') if query.trim() == ";" => t("The clipboard is empty", "Буфер обмена пуст"),
        Some('~') if !files::is_there() => t("fd is not installed", "fd не установлен"),
        Some('~') => t("No files", "Нет файлов"),
        Some('=') => t("Nothing to calculate", "Нечего считать"),
        _ => t("Nothing found", "Ничего не найдено"),
    }
}

fn changed(typed: String) {
    if let Some(query) = led(&typed).filter(|_| typed.trim_start().contains(' ')) {
        return show(&query);
    }

    let query = Launcher::read().query.clone();

    let (mode, _) = split(&query);

    // the icons do not go away for a space
    if is_row(&query) && typed.trim().is_empty() {
        return TextInput::set_text(INPUT, "");
    }

    // the first character of a mode is taken out of the field once it has done its work
    if mode.is_empty() && !split(&typed).0.is_empty() {
        show(&typed);
    } else {
        search_for(format!("{mode}{typed}"));
    }
}

fn search_for(query: String) {
    if let Some(wanted) = query.trim_start().strip_prefix('~') {
        files::search(wanted);
    }

    plugins::search(&query);

    let mut launcher = Launcher::write();

    launcher.query = query;
    launcher.selected = 0;
    launcher.top = 0;
    launcher.kept = None;
}

const PICTURE: f32 = 28.0;

fn row(c: &Scheme, entry: &Entry, index: usize, selected: bool) -> Rectangle {
    let ink = if selected { c.on_secondary_container } else { c.on_surface };
    let muted = if selected { c.on_secondary_container } else { c.on_surface_variant };

    // emoji keep their colours
    let tinted = matches!(entry.act, Act::Launch(_));

    let plain = |path| Rectangle::new().width(PICTURE).height(PICTURE).fill(Image::contain(path).thumbnail(72, 72).sharp());

    let symbol = |symbol: &str| {
        Rectangle::new()
            .width(PICTURE)
            .height(PICTURE)
            .radius(ui::tile_corner(PICTURE))
            .fill(if selected { c.surface_container_low } else { c.surface_container_highest })
            .align_child(Center, Center)
            .child(icon(symbol, 18.0, if selected { c.primary } else { c.on_surface_variant }))
    };

    let picture: Box<dyn Widget> = Box::new(match &entry.picture {
        Picture::Symbol(name) => symbol(name),
        Picture::None(name) => ui::stand_in(c, name, PICTURE),
        Picture::File(path) if tinted => ui::tint::tile(c, path, PICTURE, ui::tile_corner(PICTURE), 0.0),
        Picture::File(path) => plain(path),
        Picture::Emoji(emoji) => ui::emoji(emoji, PICTURE).unwrap_or_else(|| symbol(icons::MOOD)),
    });

    let title = strong(entry.title.as_str(), BODY, ink);

    // only a few have something to add: the folder of a file, the sum behind a result
    let most = inside() - 28.0 - PICTURE - 12.0;
    let width = (ui::width_of(&title) + 1.0).min(if entry.detail.is_empty() { most } else { most * 0.7 });

    let words = Row::new(children![
        Rectangle::new().width(width).height(ui::height_of(&title)).child(title.elide()),
        text(entry.detail.as_str(), SMALL, muted).elide(),
    ])
    .gap(10.0)
    .align(Center)
    .width(Parent);

    let entry = entry.clone();

    let fill = if selected { c.secondary_container } else { Color::TRANSPARENT };

    ui::list_row(
        c,
        &format!("launcher {index}"),
        selected,
        ROW,
        Row::new(vec![picture, Box::new(words)]).gap(12.0).align(Center).width(Parent),
        move |_| activate(&entry),
    )
    .fill(if selected { fill } else { ui::lit(&format!("launcher {index}"), fill, c.on_surface) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closer_names_come_first() {
        let query = "fire";

        let ranks: Vec<_> = ["fire", "Firefox", "Web Firewall", "Campfire", "Files", "Terminal"]
            .iter()
            .map(|name| score(name, query))
            .collect();

        assert_eq!(ranks, [Some(100), Some(80), Some(60), Some(40), None, None]);
        assert_eq!(score("Visual Studio Code", "vsc"), Some(35));
        assert_eq!(score("Files", "fls"), Some(15));
        assert_eq!(score("LibreOffice Writer", "fire"), None);
        assert_eq!(score("Screenshot of an area", "set"), None);
    }

    #[test]
    fn the_wrong_layout_is_turned() {
        assert_eq!(other_layout("ашкуащч").as_deref(), Some("firefox"));
        assert_eq!(other_layout("ыщиук").as_deref(), Some("sober"));
        assert_eq!(other_layout("yfcnhjqrb").as_deref(), Some("настройки"));
        assert_eq!(other_layout("123"), None);
        assert_eq!(LATIN.chars().count(), CYRILLIC.chars().count());
    }

    #[test]
    fn the_mode_is_taken_off_the_query() {
        assert_eq!(split(":cat"), (":", "cat"));
        assert_eq!(split(" ~ notes"), ("~", "notes"));
        assert_eq!(split("firefox"), ("", "firefox"));
    }

    #[test]
    fn a_name_after_an_at_sign_leads_to_a_mode() {
        let names = |typed: &str| suggested(typed).into_iter().map(|called| called.names[0]).collect::<Vec<_>>();

        assert_eq!(names("@").len(), CALLED.len());
        assert_eq!(names("@em"), ["emoji"]);
        assert_eq!(names("@Фай"), ["files"]);
        assert_eq!(names("\"ыру"), ["shell"]);
        assert_eq!(names("@nobody"), Vec::<&str>::new());
        assert_eq!(names("@emoji cat"), Vec::<&str>::new());
        assert_eq!(names("firefox"), Vec::<&str>::new());
        assert_eq!(names("\""), Vec::<&str>::new());

        assert_eq!(led("@shell htop -d 5").as_deref(), Some("$htop -d 5"));
        assert_eq!(led("@emoji ").as_deref(), Some(":"));
        assert_eq!(led("@browser rust book").as_deref(), Some("?rust book"));
        assert_eq!(led("@files").as_deref(), Some("~"));
        assert_eq!(led("@apps fire").as_deref(), Some("fire"));
        assert_eq!(led("\"уьщош кот").as_deref(), Some(":кот"));
        assert_eq!(led("@em cat"), None);
        assert_eq!(led("\"hello world\""), None);
        assert_eq!(led("me@files now"), None);
    }

    #[test]
    fn every_name_leads_to_one_mode() {
        let names: Vec<&str> = CALLED.iter().flat_map(|called| called.names.iter().copied()).collect();

        assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), names.len());
        assert!(MODES.iter().all(|mode| CALLED.iter().any(|called| called.mode == *mode)));
    }

    #[test]
    fn the_view_follows_the_selection() {
        assert_eq!(follow(0, 6, 7), 0);
        assert_eq!(follow(0, 7, 7), 1);
        assert_eq!(follow(5, 2, 7), 2);
    }
}
