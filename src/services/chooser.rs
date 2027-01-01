//! The window in which files are chosen for other programs: what it shows, and what comes of it.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fs, thread};

use amane::{Animation, Service};
use serde::{Deserialize, Serialize};

use super::digest::md5;
use super::held::shared;
use crate::config::write_atomically;
use crate::i18n::t;
use crate::paths;
use crate::state::Panels;
use crate::ui::{icons, motion};

const REST: Duration = Duration::from_millis(350);

/// What is asked for.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Task {
    #[default]
    Open,
    Folder,
    Save,
    SaveAll,
}

impl Task {
    pub fn is_save(self) -> bool {
        self == Self::Save
    }

    fn wants_folder(self) -> bool {
        matches!(self, Self::Folder | Self::SaveAll)
    }
}

/// The kinds of files that are shown, as the program names them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Filter {
    pub name: String,
    /// A pattern for the name when the number is 0, a kind like `image/png` when it is 1.
    pub rules: Vec<(u32, String)>,
}

/// Something more the program wants to know, a switch or a list.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub chosen: String,
}

/// Everything a program has asked for.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Wish {
    pub app: String,
    pub root: PathBuf,
    pub title: String,
    pub label: String,
    pub task: Task,
    pub several: bool,
    pub folder: Option<PathBuf>,
    pub name: String,
    pub files: Vec<String>,
    pub filters: Vec<Filter>,
    pub filter: usize,
    pub choices: Vec<Choice>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Answer {
    pub paths: Vec<PathBuf>,
    pub filter: Option<Filter>,
    pub choices: Vec<(String, String)>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub name: String,
    pub path: PathBuf,
    pub is_folder: bool,
    pub size: u64,
    pub changed: i64,
    pub symbol: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    Name,
    Size,
    Changed,
}

/// How the window was left, and the folder each program was in last.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    pub grid: bool,
    pub hidden: bool,
    pub sort: Sort,
    pub reversed: bool,
    folders: BTreeMap<String, PathBuf>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub symbol: &'static str,
    pub name: String,
    pub path: PathBuf,
}

/// The window, whether or not it is there.
pub struct Chooser {
    pub wish: Option<Wish>,
    pub folder: PathBuf,
    /// What the filter and the search leave, in order.
    pub seen: Vec<Arc<Item>>,
    pub trouble: String,
    pub query: String,
    pub chosen: Option<PathBuf>,
    pub marked: Vec<PathBuf>,
    pub name: String,
    /// A file that would be written over, once more to confirm.
    pub replaces: Option<PathBuf>,
    /// The name of a new folder is being typed.
    pub makes: bool,
    pub habits: Habits,
    pub places: Vec<Place>,
    /// Goes up with every folder that is opened, so a slow one that was left behind is dropped.
    pub turn: u64,
    /// Goes up with every wish, for the fields that start anew.
    pub times: u64,
    items: Vec<Arc<Item>>,
    busy: Option<Instant>,
    stamp: Option<SystemTime>,
    anchor: Option<PathBuf>,
    tapped: Option<(PathBuf, Instant)>,
    since: Instant,
    shown: Animation,
    answer: Option<Option<Answer>>,
}

shared!(Chooser);

impl Service for Chooser {
    fn new() -> Self {
        let habits = fs::read_to_string(habits_file()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();

        Self {
            wish: None,
            folder: PathBuf::new(),
            seen: Vec::new(),
            trouble: String::new(),
            query: String::new(),
            chosen: None,
            marked: Vec::new(),
            name: String::new(),
            replaces: None,
            makes: false,
            habits,
            places: Vec::new(),
            turn: 0,
            times: 0,
            items: Vec::new(),
            busy: None,
            stamp: None,
            anchor: None,
            tapped: None,
            since: Instant::now(),
            shown: motion::animation(0),
            answer: None,
        }
    }

    fn listen() {}
}

fn habits_file() -> PathBuf {
    paths::state("files.json")
}

/// Shows the window and waits for the answer. None when nothing was chosen, or the program is gone.
pub fn ask(wish: Wish, gone: impl Fn() -> bool) -> Option<Answer> {
    const LOOK: Duration = Duration::from_millis(30);
    const AGAIN: Duration = Duration::from_secs(1);

    static LINE: Mutex<()> = Mutex::new(());

    let _line = LINE.lock().unwrap_or_else(PoisonError::into_inner);

    if gone() {
        return None;
    }

    let places = places(&wish.root);
    let folder = first_folder(&wish, &Chooser::read().habits, &places);

    Panels::close();

    {
        let mut chooser = Chooser::write();

        chooser.name.clone_from(&wish.name);
        chooser.wish = Some(wish);
        chooser.places = places;
        chooser.replaces = None;
        chooser.makes = false;
        chooser.answer = None;
        chooser.items.clear();
        chooser.seen.clear();
        chooser.times += 1;
        chooser.since = Instant::now();
        chooser.shown = motion::animation(260);
        chooser.shown.to(1.0);
    }

    go(&folder);

    let mut looked = Instant::now();

    let answer = loop {
        thread::sleep(LOOK);

        if Chooser::read().answer.is_some() {
            break Chooser::write().answer.take().flatten();
        }

        if gone() {
            break None;
        }

        if looked.elapsed() >= AGAIN {
            looked = Instant::now();

            again();
        }
    };

    let mut chooser = Chooser::write();

    chooser.wish = None;
    chooser.items.clear();
    chooser.seen.clear();
    chooser.turn += 1;

    answer
}

fn first_folder(wish: &Wish, habits: &Habits, places: &[Place]) -> PathBuf {
    let known = habits.folders.get(&wish.app);
    let downloads = places.iter().find(|place| place.symbol == icons::DOWNLOAD).map(|place| place.path.clone());

    let home = || inside(&wish.root, &paths::home());

    [wish.folder.as_ref(), known]
        .into_iter()
        .flatten()
        .map(|path| inside(&wish.root, path))
        .chain(downloads)
        .find(|path| path.is_dir())
        .unwrap_or_else(home)
}

fn inside(root: &Path, path: &Path) -> PathBuf {
    root.join(path.strip_prefix("/").unwrap_or(path))
}

fn outside(root: &Path, path: &Path) -> PathBuf {
    Path::new("/").join(path.strip_prefix(root).unwrap_or(path))
}

/// Opens a folder. It is read in a thread, as it may be on a slow drive.
pub fn go(folder: &Path) {
    let folder = folder.to_path_buf();

    let turn = {
        let mut chooser = Chooser::write();

        chooser.turn += 1;
        chooser.folder.clone_from(&folder);
        chooser.query.clear();
        chooser.trouble.clear();
        chooser.chosen = None;
        chooser.anchor = None;
        chooser.tapped = None;
        chooser.replaces = None;
        chooser.marked.clear();
        chooser.busy = Some(Instant::now());

        chooser.turn
    };

    thread::spawn(move || {
        let stamp = changed(&folder);
        let found = look(&folder);

        let mut chooser = Chooser::write();

        if chooser.turn != turn {
            return;
        }

        chooser.busy = None;
        chooser.stamp = stamp;

        match found {
            Ok(items) => chooser.items = items.into_iter().map(Arc::new).collect(),
            Err(error) => {
                chooser.items.clear();
                chooser.trouble = unreadable(&error);
            }
        }

        chooser.arrange();
    });
}

fn unreadable(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => String::from(t("No access to this folder", "Нет доступа к этой папке")),
        std::io::ErrorKind::NotFound => String::from(t("There is no such folder", "Такой папки нет")),
        _ => error.to_string(),
    }
}

/// Reads the folder once more when something in it has changed.
fn again() {
    let (folder, turn, stamp, busy) = {
        let chooser = Chooser::read();

        (chooser.folder.clone(), chooser.turn, chooser.stamp, chooser.busy.is_some())
    };

    let now = changed(&folder);

    if busy || now == stamp {
        return;
    }

    let Ok(items) = look(&folder) else {
        return;
    };

    let mut chooser = Chooser::write();

    if chooser.turn == turn {
        chooser.stamp = now;
        chooser.items = items.into_iter().map(Arc::new).collect();

        chooser.arrange();
    }
}

fn changed(folder: &Path) -> Option<SystemTime> {
    fs::metadata(folder).and_then(|about| about.modified()).ok()
}

fn look(folder: &Path) -> std::io::Result<Vec<Item>> {
    Ok(fs::read_dir(folder)?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let about = fs::metadata(&path).or_else(|_| entry.metadata()).ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_folder = about.is_dir();

            Some(Item {
                symbol: if is_folder { icons::FOLDER } else { symbol(&name) },
                size: if is_folder { 0 } else { about.len() },
                changed: about.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |since| since.as_secs().cast_signed()),
                name,
                path,
                is_folder,
            })
        })
        .collect())
}

impl Chooser {
    pub fn progress(&self) -> f32 {
        self.shown.value()
    }

    pub fn is_slow(&self) -> bool {
        self.busy.is_some_and(|since| since.elapsed() > Duration::from_millis(180))
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    pub fn name_of(&self, path: &Path) -> String {
        self.places.iter().find(|place| place.path == path).map_or_else(|| last_name(path), |place| place.name.clone())
    }

    pub fn has_any(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn is_chosen(&self, path: &Path) -> bool {
        if self.marked.is_empty() { self.chosen.as_deref() == Some(path) } else { self.marked.iter().any(|marked| marked == path) }
    }

    /// The path in the search field, when it is one.
    pub fn typed_path(&self) -> Option<PathBuf> {
        is_path(&self.query).then(|| resolve(&self.root(), &self.folder, &self.query))
    }

    fn root(&self) -> PathBuf {
        self.wish.as_ref().map_or_else(|| PathBuf::from("/"), |wish| wish.root.clone())
    }

    pub fn told(&self, path: &Path) -> PathBuf {
        outside(&self.root(), path)
    }

    fn arrange(&mut self) {
        let Some(wish) = &self.wish else {
            return;
        };

        let filter = wish.filters.get(wish.filter);
        let query = if is_path(&self.query) { String::new() } else { self.query.to_lowercase() };
        let hidden = self.habits.hidden || query.starts_with('.');

        let shown = |item: &&Arc<Item>| {
            (hidden || !item.name.starts_with('.'))
                && (item.is_folder || !wish.task.wants_folder())
                && (item.is_folder || filter.is_none_or(|filter| filter.fits(&item.name)))
                && (query.is_empty() || item.name.to_lowercase().contains(&query))
        };

        let mut seen: Vec<Arc<Item>> = self.items.iter().filter(shown).cloned().collect();

        let (sort, reversed) = (self.habits.sort, self.habits.reversed);

        seen.sort_by(|one, other| {
            let order = match sort {
                Sort::Name => Ordering::Equal,
                Sort::Size => other.size.cmp(&one.size),
                Sort::Changed => other.changed.cmp(&one.changed),
            }
            .then_with(|| by_name(&one.name, &other.name));

            other.is_folder.cmp(&one.is_folder).then(if reversed { order.reverse() } else { order })
        });

        self.seen = seen;

        let here = |path: &PathBuf| self.items.iter().any(|item| item.path == *path);

        self.marked = self.marked.iter().filter(|path| here(path)).cloned().collect();

        if is_path(&self.query) {
            self.chosen = None;
        } else if !query.is_empty() {
            self.chosen = self.seen.first().map(|item| item.path.clone());
        } else if self.chosen.as_ref().is_some_and(|path| !here(path)) {
            self.chosen = None;
        }
    }

    fn item(&self, path: &Path) -> Option<&Arc<Item>> {
        self.items.iter().find(|item| item.path == path)
    }

    fn several(&self) -> bool {
        self.wish.as_ref().is_some_and(|wish| wish.several)
    }

    fn can_mark(&self, item: &Item) -> bool {
        self.wish.as_ref().is_some_and(|wish| item.is_folder == wish.task.wants_folder())
    }

    fn mark(&mut self, path: &Path) {
        let Some(item) = self.item(path).cloned() else {
            return;
        };

        if !self.several() || !self.can_mark(&item) {
            return;
        }

        match self.marked.iter().position(|marked| marked == path) {
            Some(place) => drop(self.marked.remove(place)),
            None => self.marked.push(path.to_path_buf()),
        }
    }

    /// Marks everything from the last one that was touched up to this one.
    fn mark_range(&mut self, to: &Path) {
        let place = |path: &Path| self.seen.iter().position(|item| item.path == path);

        let from = self.anchor.as_deref().and_then(place).unwrap_or(0);

        let Some(to) = place(to) else {
            return;
        };

        let range = from.min(to)..=from.max(to);

        self.marked = self.seen[range].iter().filter(|item| self.can_mark(item)).map(|item| item.path.clone()).collect();
    }

    fn picked(&self) -> Vec<PathBuf> {
        if self.marked.is_empty() { self.chosen.iter().cloned().collect() } else { self.marked.clone() }
    }

    pub fn count(&self) -> usize {
        self.marked.len()
    }

    pub fn is_ready(&self) -> bool {
        match self.wish.as_ref().map(|wish| wish.task) {
            Some(Task::Open) => !self.picked().is_empty() || self.typed_path().is_some_and(|path| path.exists()),
            Some(Task::Save) => !self.name.trim().is_empty(),
            Some(_) => true,
            None => false,
        }
    }

    fn finish(&mut self, paths: Vec<PathBuf>) {
        let Some(wish) = &self.wish else {
            return;
        };

        if !wish.app.is_empty() {
            self.habits.folders.insert(wish.app.clone(), outside(&wish.root, &self.folder));

            keep(&self.habits);
        }

        self.answer = Some(Some(Answer {
            paths: paths.iter().map(|path| outside(&wish.root, path)).collect(),
            filter: wish.filters.get(wish.filter).cloned(),
            choices: wish.choices.iter().map(|choice| (choice.id.clone(), choice.chosen.clone())).collect(),
        }));
    }
}

fn keep(habits: &Habits) {
    let text = serde_json::to_string(habits).unwrap_or_default();

    if let Err(error) = write_atomically(&habits_file(), &text) {
        eprintln!("amend4: could not remember the folders of programs: {error}");
    }
}

pub fn close() {
    let mut chooser = Chooser::write();

    if chooser.replaces.take().is_none() && !std::mem::take(&mut chooser.makes) {
        chooser.answer = Some(None);
    }
}

pub fn cancel() {
    let mut chooser = Chooser::write();

    if chooser.replaces.take().is_none() {
        chooser.answer = Some(None);
    }
}

pub fn search(query: String) {
    let mut chooser = Chooser::write();

    chooser.query = query;

    chooser.arrange();
}

pub fn set_name(name: String) {
    let mut chooser = Chooser::write();

    chooser.name = name;
    chooser.trouble.clear();
}

pub fn set_filter(index: usize) {
    let mut chooser = Chooser::write();

    if let Some(wish) = &mut chooser.wish {
        wish.filter = index;
    }

    chooser.arrange();
}

pub fn set_choice(index: usize, value: &str) {
    if let Some(choice) = Chooser::write().wish.as_mut().and_then(|wish| wish.choices.get_mut(index)) {
        choice.chosen = String::from(value);
    }
}

pub fn change_habits(change: impl FnOnce(&mut Habits)) {
    let mut chooser = Chooser::write();

    change(&mut chooser.habits);

    keep(&chooser.habits);

    chooser.arrange();
}

pub fn sort_by(sort: Sort) {
    change_habits(|habits| {
        habits.reversed = habits.sort == sort && !habits.reversed;
        habits.sort = sort;
    });
}

pub fn up() {
    let (folder, root) = {
        let chooser = Chooser::read();

        (chooser.folder.clone(), chooser.root())
    };

    if let Some(above) = folder.parent().filter(|_| folder != root) {
        go(above);

        Chooser::write().chosen = Some(folder);
    }
}

/// Goes this many on with the keys, and says where that is.
pub fn step(by: isize) -> Option<usize> {
    let mut chooser = Chooser::write();

    let count = chooser.seen.len();

    if count == 0 {
        return None;
    }

    let now = chooser.chosen.as_ref().and_then(|path| chooser.seen.iter().position(|item| item.path == *path));

    let next = match now {
        Some(now) => now.saturating_add_signed(by).min(count - 1),
        None if by == -isize::MAX || (1..isize::MAX).contains(&by) => 0,
        None => count - 1,
    };

    let path = chooser.seen[next].path.clone();

    chooser.marked.clear();
    chooser.pick(&path);

    Some(next)
}

impl Chooser {
    /// Whether this is the second half of a double click.
    fn is_second(&mut self, path: &Path) -> bool {
        const TWICE: Duration = Duration::from_millis(400);

        let is_second = self.tapped.take().is_some_and(|(before, at)| before == path && at.elapsed() < TWICE);

        if !is_second {
            self.tapped = Some((path.to_path_buf(), Instant::now()));
        }

        is_second
    }

    fn pick(&mut self, path: &Path) {
        self.chosen = Some(path.to_path_buf());
        self.anchor = Some(path.to_path_buf());

        let is_save = self.wish.as_ref().is_some_and(|wish| wish.task.is_save());

        if is_save && let Some(name) = self.item(path).filter(|item| !item.is_folder).map(|item| item.name.clone()) {
            self.name = name;
        }
    }
}

pub fn tap(path: &Path, shift: bool, ctrl: bool) {
    let twice = {
        let mut chooser = Chooser::write();

        if ctrl && chooser.several() {
            if chooser.marked.is_empty()
                && let Some(before) = chooser.chosen.clone().filter(|before| before != path)
            {
                chooser.mark(&before);
            }

            chooser.mark(path);
            chooser.chosen = Some(path.to_path_buf());
            chooser.anchor = Some(path.to_path_buf());

            return;
        }

        if shift && chooser.several() {
            chooser.mark_range(path);
            chooser.chosen = Some(path.to_path_buf());

            return;
        }

        let twice = chooser.is_second(path);

        if !twice {
            chooser.marked.clear();
        }

        chooser.pick(path);

        twice
    };

    if twice {
        open_chosen();
    }
}

pub fn toggle(path: &Path) {
    let twice = {
        let mut chooser = Chooser::write();

        let twice = chooser.is_second(path);

        if !twice || !chooser.marked.iter().any(|marked| marked == path) {
            chooser.mark(path);
        }

        chooser.chosen = Some(path.to_path_buf());
        chooser.anchor = Some(path.to_path_buf());

        twice
    };

    if twice {
        accept();
    }
}

pub fn open_chosen() {
    let folder = {
        let chooser = Chooser::read();

        if let Some(typed) = chooser.typed_path() {
            Some(typed).filter(|path| path.is_dir())
        } else {
            chooser.chosen.as_ref().filter(|_| chooser.marked.is_empty()).and_then(|path| chooser.item(path)).filter(|item| item.is_folder).map(|item| item.path.clone())
        }
    };

    match folder {
        Some(folder) => go(&folder),
        None => accept(),
    }
}

/// The button: opens, saves, or asks before it writes over something.
pub fn accept() {
    let mut chooser = Chooser::write();

    if chooser.since.elapsed() < REST {
        return;
    }

    let Some(task) = chooser.wish.as_ref().map(|wish| wish.task) else {
        return;
    };

    match task {
        Task::Open => {
            if let Some(typed) = chooser.typed_path() {
                if typed.is_dir() {
                    drop(chooser);

                    go(&typed);
                } else if typed.exists() {
                    chooser.finish(vec![typed]);
                } else {
                    chooser.trouble = String::from(t("There is no such file", "Такого файла нет"));
                }

                return;
            }

            let picked = chooser.picked();

            if let [one] = picked.as_slice()
                && chooser.item(one).is_some_and(|item| item.is_folder)
            {
                let folder = one.clone();

                drop(chooser);

                go(&folder);
            } else if !picked.is_empty() {
                chooser.finish(picked);
            }
        }
        Task::Folder => {
            let picked = chooser.picked();
            let picked = if picked.is_empty() { vec![chooser.folder.clone()] } else { picked };

            chooser.finish(picked);
        }
        Task::SaveAll => {
            let folder = chooser.chosen.clone().unwrap_or_else(|| chooser.folder.clone());
            let files = chooser.wish.as_ref().map(|wish| wish.files.clone()).unwrap_or_default();

            let mut paths: Vec<PathBuf> = Vec::new();

            for name in files {
                let path = free(&folder, &name, &paths);

                paths.push(path);
            }

            chooser.finish(paths);
        }
        Task::Save => save(chooser),
    }
}

fn save(mut chooser: impl std::ops::DerefMut<Target = Chooser>) {
    let name = String::from(chooser.name.trim());

    if name.is_empty() {
        return;
    }

    let path = resolve(&chooser.root(), &chooser.folder, &name);

    if path.is_dir() {
        chooser.name = String::new();

        drop(chooser);

        go(&path);

        return;
    }

    if !path.parent().is_some_and(Path::is_dir) {
        chooser.trouble = String::from(t("There is no such folder", "Такой папки нет"));

        return;
    }

    if path.exists() && chooser.replaces.as_ref() != Some(&path) {
        chooser.replaces = Some(path);
        chooser.since = Instant::now();

        return;
    }

    chooser.finish(vec![path]);
}

pub fn start_making() {
    let mut chooser = Chooser::write();

    chooser.makes = !chooser.makes;
    chooser.trouble.clear();
}

pub fn make(name: &str) {
    let name = name.trim();

    if name.is_empty() {
        Chooser::write().makes = false;

        return;
    }

    let path = Chooser::read().folder.join(name.replace('/', "-"));

    match fs::create_dir(&path) {
        Ok(()) => {
            Chooser::write().makes = false;

            go(&path);
        }
        Err(error) => {
            let taken = error.kind() == std::io::ErrorKind::AlreadyExists;

            Chooser::write().trouble = if taken { String::from(t("This name is taken", "Такое имя уже занято")) } else { unreadable(&error) };
        }
    }
}

/// A name that is not taken, with a number when it has to be.
fn free(folder: &Path, name: &str, taken: &[PathBuf]) -> PathBuf {
    let is_free = |path: &PathBuf| !path.exists() && !taken.contains(path);

    let first = folder.join(name);

    if is_free(&first) {
        return first;
    }

    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() => (stem, format!(".{end}")),
        _ => (name, String::new()),
    };

    (1..).map(|number| folder.join(format!("{stem} ({number}){end}"))).find(is_free).unwrap_or(first)
}

fn is_path(text: &str) -> bool {
    text.starts_with('/') || text == "~" || text.starts_with("~/")
}

fn resolve(root: &Path, folder: &Path, text: &str) -> PathBuf {
    let path = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => inside(root, &paths::home()).join(rest.trim_start_matches('/')),
        _ if text.starts_with('/') => inside(root, Path::new(text)),
        _ => folder.join(text),
    };

    let mut plain = PathBuf::new();

    for part in path.components() {
        match part {
            Component::ParentDir if plain == root => {}
            Component::ParentDir => drop(plain.pop()),
            Component::CurDir => {}
            part => plain.push(part),
        }
    }

    plain
}

/// What is left of a name that a program suggests: never a way into another folder.
pub fn only_name(name: &str) -> String {
    name.rsplit('/').next().unwrap_or_default().trim_matches('\0').to_owned()
}

pub fn path_of(mut bytes: Vec<u8>) -> Option<PathBuf> {
    while bytes.last() == Some(&0) {
        bytes.pop();
    }

    (!bytes.is_empty()).then(|| PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// The path as `file://`.
pub fn address(path: &Path) -> String {
    use std::fmt::Write;

    let mut text = String::from("file://");

    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@".contains(byte) {
            text.push(char::from(*byte));
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
    }

    text
}

/// The path behind `file://`, unless it is on another computer.
fn local(address: &str) -> Option<PathBuf> {
    let text = address.strip_prefix("file://")?.as_bytes();

    let mut bytes = Vec::with_capacity(text.len());
    let mut at = 0;

    while at < text.len() {
        let coded = (text[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().and_then(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok());

        bytes.push(coded.unwrap_or(text[at]));

        at += if coded.is_some() { 3 } else { 1 };
    }

    path_of(bytes)
}

/// Compares as people do: 2 comes before 10, and large letters are like small ones.
fn by_name(one: &str, other: &str) -> Ordering {
    let (one, other) = (one.to_lowercase(), other.to_lowercase());
    let (mut left, mut right) = (one.chars().peekable(), other.chars().peekable());

    fn number(letters: &mut std::iter::Peekable<std::str::Chars>) -> (usize, String) {
        let mut digits = String::new();

        while let Some(digit) = letters.next_if(char::is_ascii_digit) {
            digits.push(digit);
        }

        let digits = String::from(digits.trim_start_matches('0'));

        (digits.len(), digits)
    }

    loop {
        let order = match (left.peek(), right.peek()) {
            (None, None) => return one.cmp(&other),
            (Some(a), Some(b)) if a.is_ascii_digit() && b.is_ascii_digit() => number(&mut left).cmp(&number(&mut right)),
            _ => left.next().cmp(&right.next()),
        };

        if order != Ordering::Equal {
            return order;
        }
    }
}

impl Filter {
    pub fn fits(&self, name: &str) -> bool {
        self.rules.iter().any(|(kind, rule)| if *kind == 0 { matches(rule, name) } else { is_of(rule, kind_of(name)) })
    }

    pub fn title(&self) -> String {
        let name = self.name.trim();

        match name.rsplit_once(" (") {
            Some((plain, rules)) if rules.starts_with('*') && !plain.is_empty() => String::from(plain),
            _ => String::from(name),
        }
    }
}

/// Whether a name fits a pattern with `*`, `?` and `[abc]`.
fn matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let name: Vec<char> = name.to_lowercase().chars().collect();

    fn go(pattern: &[char], name: &[char]) -> bool {
        match (pattern.first(), name.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&pattern[1..], name) || (!name.is_empty() && go(pattern, &name[1..])),
            (Some('?'), Some(_)) => go(&pattern[1..], &name[1..]),
            (Some('['), Some(letter)) => match pattern.iter().skip(2).position(|end| *end == ']') {
                Some(end) => {
                    let set = &pattern[1..end + 2];

                    is_in(set, *letter) && go(&pattern[end + 3..], &name[1..])
                }
                None => *letter == '[' && go(&pattern[1..], &name[1..]),
            },
            (Some(one), Some(other)) => one == other && go(&pattern[1..], &name[1..]),
            _ => false,
        }
    }

    go(&pattern, &name)
}

fn is_in(set: &[char], letter: char) -> bool {
    let (set, not) = match set {
        ['!' | '^', rest @ ..] => (rest, true),
        set => (set, false),
    };

    let mut at = 0;
    let mut found = false;

    while at < set.len() {
        if let [from, '-', to, ..] = set[at..] {
            found |= (from..=to).contains(&letter);
            at += 3;
        } else {
            found |= set[at] == letter;
            at += 1;
        }
    }

    found != not
}

/// What the system knows about endings and the kinds of files behind them.
struct Kinds {
    ends: HashMap<String, String>,
    names: HashMap<String, String>,
}

const UNKNOWN: &str = "application/octet-stream";

/// The most common ones, for a system where shared-mime-info is not installed.
const USUAL: [(&str, &str); 28] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg jpeg jpe"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
    ("image/svg+xml", "svg"),
    ("image/avif", "avif"),
    ("image/jxl", "jxl"),
    ("image/bmp", "bmp"),
    ("image/tiff", "tif tiff"),
    ("video/mp4", "mp4 m4v"),
    ("video/x-matroska", "mkv"),
    ("video/webm", "webm"),
    ("video/quicktime", "mov"),
    ("audio/mpeg", "mp3"),
    ("audio/flac", "flac"),
    ("audio/ogg", "ogg oga opus"),
    ("audio/x-wav", "wav"),
    ("audio/mp4", "m4a"),
    ("text/plain", "txt log conf"),
    ("text/markdown", "md"),
    ("text/html", "html htm"),
    ("text/csv", "csv"),
    ("application/json", "json"),
    ("application/pdf", "pdf"),
    ("application/zip", "zip"),
    ("application/x-compressed-tar", "tar.gz tgz"),
    ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "docx"),
    ("application/vnd.oasis.opendocument.text", "odt"),
];

static KINDS: LazyLock<Kinds> = LazyLock::new(|| {
    let mut kinds = Kinds { ends: HashMap::new(), names: HashMap::new() };

    let read = |name: &str| fs::read_to_string(Path::new("/usr/share/mime").join(name)).unwrap_or_default();

    for line in read("globs2").lines().filter(|line| !line.starts_with('#')) {
        let mut parts = line.splitn(4, ':').skip(1);

        let (Some(kind), Some(pattern)) = (parts.next(), parts.next()) else {
            continue;
        };

        match pattern.strip_prefix("*.") {
            Some(end) if !end.contains(['*', '[', '?']) => drop(kinds.ends.entry(end.to_lowercase()).or_insert_with(|| String::from(kind))),
            None if !pattern.contains(['*', '[', '?']) => drop(kinds.names.entry(pattern.to_lowercase()).or_insert_with(|| String::from(kind))),
            _ => {}
        }
    }

    for (kind, ends) in USUAL {
        for end in ends.split(' ') {
            kinds.ends.entry(String::from(end)).or_insert_with(|| String::from(kind));
        }
    }

    kinds
});

static ALIASES: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let text = fs::read_to_string("/usr/share/mime/aliases").unwrap_or_default();

    text.lines().filter_map(|line| line.split_once(' ')).map(|(alias, kind)| (String::from(alias), String::from(kind))).collect()
});

/// The kind of a file by its name alone, as nothing is opened for it.
pub fn kind_of(name: &str) -> &'static str {
    let name = name.to_lowercase();

    let end = || name.match_indices('.').filter(|(at, _)| *at > 0).find_map(|(at, _)| KINDS.ends.get(&name[at + 1..]));

    KINDS.names.get(&name).or_else(end).map_or(UNKNOWN, String::as_str)
}

fn is_of(rule: &str, kind: &str) -> bool {
    let rule = ALIASES.get(rule).map_or(rule, String::as_str);

    match rule.strip_suffix("/*") {
        Some("*") => true,
        Some(group) => kind.split('/').next() == Some(group),
        None => rule == kind || rule == UNKNOWN || (rule == "text/plain" && kind.starts_with("text/")),
    }
}

fn symbol(name: &str) -> &'static str {
    let kind = kind_of(name);

    match kind.split_once('/') {
        Some(("image", _)) => icons::IMAGE,
        Some(("video", _)) => icons::MOVIE,
        Some(("audio", _)) => icons::MUSIC_NOTE,
        Some(("text", _)) => icons::DESCRIPTION,
        Some(("font", _)) => icons::MATCH_CASE,
        Some((_, "pdf" | "epub+zip" | "msword" | "rtf" | "json" | "xml" | "toml" | "yaml")) => icons::DESCRIPTION,
        Some((_, name)) if name.contains("document") || name.contains("office") => icons::DESCRIPTION,
        Some((_, name)) if ["zip", "tar", "rar", "compressed", "gzip", "xz", "zstd", "bzip", "package"].iter().any(|part| name.contains(part)) => icons::FOLDER_ZIP,
        Some((_, "x-shellscript" | "x-executable" | "x-sharedlib" | "x-ms-dos-executable" | "vnd.microsoft.portable-executable" | "vnd.appimage")) => icons::TERMINAL,
        _ => icons::DRAFT,
    }
}

/// A small picture of a file: one another program has made and kept, or the file itself.
pub fn picture(item: &Item) -> Option<PathBuf> {
    const LARGEST: u64 = 24 * 1024 * 1024;

    let kind = kind_of(&item.name);

    if !kind.starts_with("image/") && !kind.starts_with("video/") && kind != "application/pdf" {
        return None;
    }

    let name = format!("{}.png", md5(address(&item.path).as_bytes()));

    let small = ["large", "x-large", "normal"].iter().map(|size| paths::cached("thumbnails").join(size).join(&name)).find(|path| {
        fs::metadata(path).and_then(|about| about.modified()).ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).is_some_and(|since| since.as_secs().cast_signed() >= item.changed)
    });

    small.or_else(|| (matches!(kind, "image/png" | "image/jpeg" | "image/svg+xml") && item.size < LARGEST).then(|| item.path.clone()))
}

/// What stands at the side: home and its folders, the marks of other programs, and drives.
fn places(root: &Path) -> Vec<Place> {
    let here = |path: PathBuf| inside(root, &path);
    let home = here(paths::home());

    let mut places = vec![Place { symbol: icons::HOME, name: String::from(t("Home", "Домашняя папка")), path: home.clone() }];

    let mut add = |symbol, name: String, path: PathBuf| {
        if places.iter().all(|place| place.path != path) && path.is_dir() {
            places.push(Place { symbol, name, path });
        }
    };

    let known = user_folders(&fs::read_to_string(here(paths::settings("user-dirs.dirs"))).unwrap_or_default(), &paths::home());

    for (key, usual, symbol, name) in [
        ("DESKTOP", "Desktop", icons::MONITOR, t("Desktop", "Рабочий стол")),
        ("DOWNLOAD", "Downloads", icons::DOWNLOAD, t("Downloads", "Загрузки")),
        ("DOCUMENTS", "Documents", icons::DESCRIPTION, t("Documents", "Документы")),
        ("PICTURES", "Pictures", icons::IMAGE, t("Pictures", "Изображения")),
        ("VIDEOS", "Videos", icons::MOVIE, t("Videos", "Видео")),
        ("MUSIC", "Music", icons::MUSIC_NOTE, t("Music", "Музыка")),
    ] {
        add(symbol, String::from(name), known.get(key).cloned().map_or_else(|| home.join(usual), here));
    }

    let marks = fs::read_to_string(here(paths::settings("gtk-3.0/bookmarks"))).map(|text| gtk_marks(&text)).unwrap_or_default();
    let more = fs::read_to_string(here(paths::data("user-places.xbel"))).map(|text| kde_marks(&text)).unwrap_or_default();

    for (name, path) in marks.into_iter().chain(more) {
        add(icons::FOLDER, name, here(path));
    }

    let mounts = if root == "/" { PathBuf::from("/proc/self/mounts") } else { root.with_file_name("mounts") };

    for (device, path) in mounted(&fs::read_to_string(mounts).unwrap_or_default()) {
        add(if is_plugged_in(&device) { icons::USB } else { icons::HARD_DRIVE }, last_name(&path), here(path));
    }

    add(icons::HARD_DRIVE, String::from(t("System", "Система")), root.to_path_buf());

    places
}

pub fn last_name(path: &Path) -> String {
    path.file_name().map_or_else(|| String::from("/"), |name| name.to_string_lossy().into_owned())
}

fn user_folders(text: &str, home: &Path) -> HashMap<String, PathBuf> {
    text.lines()
        .filter_map(|line| {
            let (key, path) = line.trim().strip_prefix("XDG_")?.split_once("_DIR=")?;
            let path = path.trim_matches('"');

            let path = match path.strip_prefix("$HOME") {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(path),
            };

            (path != home).then(|| (String::from(key), path))
        })
        .collect()
}

/// The folders somebody has marked in GTK programs.
fn gtk_marks(text: &str) -> Vec<(String, PathBuf)> {
    text.lines()
        .filter_map(|line| {
            let (address, name) = line.split_once(' ').unwrap_or((line, ""));
            let path = local(address)?;

            Some((if name.is_empty() { last_name(&path) } else { String::from(name) }, path))
        })
        .collect()
}

/// The same in KDE programs.
fn kde_marks(text: &str) -> Vec<(String, PathBuf)> {
    text.split("<bookmark ")
        .skip(1)
        .filter_map(|part| {
            let part = part.split("</bookmark>").next()?;

            if part.contains("<isSystemItem>true") || part.contains("<IsHidden>true") {
                return None;
            }

            let path = local(&plain(part.split_once("href=\"")?.1.split('"').next()?))?;
            let name = part.split_once("<title>").and_then(|(_, rest)| rest.split("</title>").next()).map(plain);

            Some((name.filter(|name| !name.is_empty()).unwrap_or_else(|| last_name(&path)), path))
        })
        .collect()
}

fn plain(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn mounted(text: &str) -> Vec<(String, PathBuf)> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split(' ');

            Some((String::from(parts.next()?), parts.next()?.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\")))
        })
        .filter(|(_, path)| ["/run/media/", "/media/", "/mnt/"].iter().any(|start| path.starts_with(start)))
        .map(|(device, path)| (device, PathBuf::from(path)))
        .collect()
}

fn is_plugged_in(device: &str) -> bool {
    let real = fs::canonicalize(device).ok().and_then(|device| fs::canonicalize(Path::new("/sys/class/block").join(device.file_name()?)).ok());

    real.is_some_and(|path| path.components().any(|part| part.as_os_str().to_string_lossy().starts_with("usb")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_understood() {
        for (pattern, name) in [("*", "a"), ("*.png", "Cat.PNG"), ("*.[pP][nN][gG]", "cat.png"), ("a?c*", "abcd"), ("*.[!a-c]", "x.d"), ("*.tar.*", "a.tar.gz")] {
            assert!(matches(pattern, name), "{pattern} {name}");
        }

        for (pattern, name) in [("*.png", "png"), ("*.png", "a.png.txt"), ("a?c", "ac"), ("*.[a-c]", "x.d"), ("", "a")] {
            assert!(!matches(pattern, name), "{pattern} {name}");
        }
    }

    #[test]
    fn kinds_cover_their_group() {
        assert!(is_of("image/*", "image/png") && is_of("*/*", UNKNOWN) && is_of("text/plain", "text/rust") && is_of(UNKNOWN, "a/b"));
        assert!(!is_of("image/*", "video/mp4") && !is_of("image/png", "image/jpeg"));
    }

    #[test]
    fn numbers_in_names_are_counted() {
        let mut names = ["b10", "B9", "a", "b1", "10", "9 x", "b010"];

        names.sort_by(|one, other| by_name(one, other));

        assert_eq!(names, ["9 x", "10", "a", "b1", "B9", "b010", "b10"]);
    }

    #[test]
    fn paths_go_there_and_back() {
        let path = Path::new("/home/a b/ё#%.png");

        assert_eq!(address(path), "file:///home/a%20b/%D1%91%23%25.png");
        assert_eq!(local(&address(path)).as_deref(), Some(path));
        assert_eq!(local("https://a"), None);
        assert_eq!(path_of(b"/a\0".to_vec()), Some(PathBuf::from("/a")));
        assert_eq!(path_of(b"\0".to_vec()), None);
    }

    #[test]
    fn paths_of_a_container_go_there_and_back() {
        for (root, path, seen) in [("/", "/a/b", "/a/b"), ("/", "/", "/"), ("/box/root", "/a/b", "/box/root/a/b"), ("/box/root", "/", "/box/root")] {
            let (root, path, seen) = (Path::new(root), Path::new(path), Path::new(seen));

            assert_eq!(inside(root, path), seen);
            assert_eq!(outside(root, seen), path);
        }
    }

    #[test]
    fn typed_paths_are_resolved() {
        let resolve = |root, folder, text| super::resolve(Path::new(root), Path::new(folder), text);

        assert_eq!(resolve("/", "/a/b", "../c/./d"), PathBuf::from("/a/c/d"));
        assert_eq!(resolve("/", "/a/b", "/x"), PathBuf::from("/x"));
        assert_eq!(resolve("/", "/a", "~x"), PathBuf::from("/a/~x"));
        assert_eq!(resolve("/", "/a", "../../b"), PathBuf::from("/b"));
        assert_eq!(resolve("/box/root", "/box/root/a", "/x"), PathBuf::from("/box/root/x"));
        assert_eq!(resolve("/box/root", "/box/root/a", "../../../x"), PathBuf::from("/box/root/x"));
        assert!(is_path("~/a") && is_path("/") && !is_path("a/b") && !is_path("~a"));
        assert_eq!(only_name("../../etc/passwd"), "passwd");
    }

    #[test]
    fn bookmarks_are_read() {
        assert_eq!(gtk_marks("file:///a%20b Two words\nfile:///c\nsftp://x y"), [(String::from("Two words"), PathBuf::from("/a b")), (String::from("c"), PathBuf::from("/c"))]);

        let text = "<bookmark href=\"file:///q&amp;a\"><title>Q &amp; A</title></bookmark><bookmark href=\"file:///s\"><title>S</title><isSystemItem>true</isSystemItem></bookmark><bookmark href=\"trash:/\"><title>T</title></bookmark>";

        assert_eq!(kde_marks(text), [(String::from("Q & A"), PathBuf::from("/q&a"))]);
        assert_eq!(mounted("/dev/sdb1 /run/media/a/My\\040stick vfat rw 0 0\nproc /proc proc rw 0 0"), [(String::from("/dev/sdb1"), PathBuf::from("/run/media/a/My stick"))]);

        let folders = user_folders("XDG_DOWNLOAD_DIR=\"$HOME/Загрузки\"\nXDG_MUSIC_DIR=\"$HOME/\"\n# x", Path::new("/h"));

        assert_eq!(folders, HashMap::from([(String::from("DOWNLOAD"), PathBuf::from("/h/Загрузки"))]));
    }

    #[test]
    fn filters_have_short_names() {
        let filter = |name: &str| Filter { name: String::from(name), rules: vec![(0, String::from("*.png"))] };

        assert_eq!(filter("Images (*.png *.jpg)").title(), "Images");
        assert_eq!(filter("All (every one)").title(), "All (every one)");
        assert_eq!(filter("(*.png)").title(), "(*.png)");
    }
}
