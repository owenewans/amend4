//! The window in which files are chosen for other programs.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use amane::{
    Apps, Center, Color, Column, Full, Held, Image, Key, Keyboard, Layer, LayerWindow, Monitor, Parent, Rectangle, Row, Stack, Start, TextInput,
    Zone, children,
};
use chrono::{DateTime, Datelike, Local};

use super::toasts::is_here;
use crate::i18n::{day_month, t};
use crate::panels::inset;
use crate::services::chooser::{self, Chooser, Item, Sort, Task, Wish, last_name};
use crate::services::held::held;
use crate::services::stats::size_text;
use crate::services::window_name;
use crate::theme::{Scheme, Theme};
use crate::ui::card::{self, Press, Tone};
use crate::ui::scroll::{reveal, sight};
use crate::ui::{self, BODY, BUTTON, Ends, Items, Look, ROW_GAP, SMALL, at, height_of, icon, icons, motion, strong, surface, text};

const NAME: &str = "amend4-files";
const SEARCH: &str = "files search";
const TITLE: &str = "files name";
const MAKER: &str = "files folder";
const LIST: &str = "files list";
const PLACES: &str = "files places";
const KINDS: &str = "files kinds";

const WIDTH: f32 = 960.0;
const SIDE: f32 = 212.0;
const STRIP: f32 = 16.0;
const FIELD: f32 = 48.0;
const HEAD: f32 = 28.0;

const ROW: f32 = 46.0;
const TILE: f32 = 136.0;
const NARROWEST: f32 = 132.0;

const SIZES: f32 = 84.0;
const DATES: f32 = 112.0;

thread_local! {
    static SHOWN: Cell<u64> = const { Cell::new(0) };
    static HELD: Cell<Held> = const { Cell::new(Held { shift: false, ctrl: false, alt: false, logo: false, caps: false }) };
    /// The field that gets the keyboard next, and since when.
    static WANTED: Cell<Option<(&'static str, Instant)>> = const { Cell::new(None) };
    static COLUMNS: Cell<usize> = const { Cell::new(1) };
    static TYPED: RefCell<HashMap<&'static str, String>> = RefCell::default();
    static PICTURES: RefCell<HashMap<(PathBuf, i64), Option<PathBuf>>> = RefCell::default();
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let chooser = Chooser::read();

    let Some(wish) = chooser.wish.as_ref().filter(|_| is_here(monitor)) else {
        if chooser.wish.is_none() && SHOWN.replace(0) != 0 {
            HELD.take();
            PICTURES.take();
        }

        return super::away(NAME, Layer::Overlay);
    };

    if SHOWN.replace(chooser.times) != chooser.times {
        want(main_field(wish.task));

        write(MAKER, "");
    }

    if chooser.is_busy() {
        motion::once_more();
    }

    write(SEARCH, &chooser.query);
    write(TITLE, &chooser.name);

    let c = Theme::colors();

    let wide = WIDTH.min(monitor.width as f32 - 48.0);

    dialog(&c, monitor, NAME, wide, content(&c, monitor, &chooser, wish, wide - inset() * 2.0), chooser.progress(), pressed).on_held(|held| HELD.set(held))
}

/// A card in the middle of the screen, over everything else.
fn dialog(
    c: &Scheme,
    monitor: &Monitor,
    name: &'static str,
    wide: f32,
    content: Column,
    progress: f32,
    pressed: impl Fn(Key) + 'static,
) -> LayerWindow {
    let (width, height) = (monitor.width as f32, monitor.height as f32);

    let tall = height_of(&content) + inset() * 2.0;

    let card = ui::sheet(c, wide, tall, inset()).child(content);

    let (x, y) = (((width - wide) / 2.0).round(), ((height - tall) / 2.0 + (1.0 - motion::spatial(progress)) * 14.0).round());

    let card = surface::mounted(c, card, surface::Spot { x, y, screen: (width, height) }, ui::SHEET, true).opacity(motion::effects(progress));

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace(name)
        .keyboard(Keyboard::Exclusive)
        .on_key(pressed)
        .child(Stack::new(children![
            Rectangle::new().width(Parent).height(Parent).fill(Color::rgba(0, 0, 0, (140.0 * progress) as u8)).on_click(|_| {}),
            at(x, y, card),
        ]))
}

/// The field that has the keyboard at first.
fn main_field(task: Task) -> &'static str {
    if task.is_save() { TITLE } else { SEARCH }
}

/// Gives the keyboard to a field.
fn want(id: &'static str) {
    WANTED.set(Some((id, Instant::now())));
}

fn write(id: &'static str, content: &str) {
    TYPED.with_borrow_mut(|typed| {
        if typed.get(id).is_none_or(|known| known != content) {
            typed.insert(id, String::from(content));

            TextInput::set_text(id, content);
        }
    });
}

fn input(id: &'static str, hint: &str, change: impl Fn(String) + 'static) -> TextInput {
    let input = TextInput::new(id).placeholder(hint).on_change(move |content| {
        TYPED.with_borrow_mut(|typed| typed.insert(id, content.clone()));

        change(content);
    });

    // a window that has just come up is laid out more than once, and only the last time counts
    const SETTLES: Duration = Duration::from_millis(500);

    if WANTED.get().is_some_and(|(wanted, since)| wanted == id && since.elapsed() < SETTLES) {
        input.focused()
    } else {
        input
    }
}

fn pressed(key: Key) {
    let (task, grid) = {
        let chooser = Chooser::read();

        (chooser.wish.as_ref().map_or(Task::Open, |wish| wish.task), chooser.habits.grid)
    };

    let line = if grid { COLUMNS.get().cast_signed() } else { 1 };

    let by = match key {
        Key::Escape => {
            want(main_field(task));

            return chooser::close();
        }
        Key::Enter => return chooser::open_chosen(),
        Key::Backspace => return chooser::up(),
        Key::Up if HELD.get().alt => return chooser::up(),
        Key::Down if HELD.get().alt => return chooser::open_chosen(),
        Key::Up => -line,
        Key::Down => line,
        Key::Left if grid => -1,
        Key::Right if grid => 1,
        Key::Home => -isize::MAX,
        Key::End => isize::MAX,
        _ => return,
    };

    if let Some(index) = chooser::step(by) {
        let (row, tall) = if grid { (index / COLUMNS.get().max(1), TILE) } else { (index, ROW) };

        let top = row as f32 * (tall + ROW_GAP);

        reveal(LIST, top, top + tall);
    }
}

fn content(c: &Scheme, monitor: &Monitor, chooser: &Chooser, wish: &Wish, inside: f32) -> Column {
    let hero = hero(c, chooser, wish, inside);

    let mut around = inset() * 2.0 + ui::height_of(&hero) + BUTTON + card::PRESS + ui::APART * 3.0;

    let mut parts: Items = vec![Box::new(hero), Box::new(bar(c, chooser, inside))];

    if chooser.makes {
        parts.push(Box::new(maker(c, inside)));

        around += FIELD + ui::APART;
    }

    if wish.task.is_save() {
        around += FIELD + ui::APART;
    }

    let tall = (monitor.height as f32 * 0.88 - around).clamp(200.0, 470.0).round();

    parts.push(Box::new(
        Row::new(children![side(c, chooser, wish, tall), files(c, chooser, wish, (inside - SIDE - ui::APART, tall))]).gap(ui::APART),
    ));

    if wish.task.is_save() {
        let name = input(TITLE, t("File name", "Имя файла"), chooser::set_name).on_submit(|_| chooser::accept());

        parts.push(Box::new(ui::field(c, Some(icons::EDIT), inside, FIELD, name)));
    }

    parts.push(Box::new(buttons(c, chooser, wish, inside)));

    Column::new(parts).gap(ui::APART)
}

fn hero(c: &Scheme, chooser: &Chooser, wish: &Wish, inside: f32) -> Rectangle {
    if let Some(path) = &chooser.replaces {
        let detail = path.parent().map_or_else(String::new, |folder| format!("{} {} {}", last_name(path), t("is already in", "уже есть в"), chooser.name_of(folder)));

        return card::hero(c, Tone::Error, icons::SAVE, inside, t("Replace the file?", "Заменить файл?"), &detail);
    }

    let (symbol, usual) = match wish.task {
        Task::Open if wish.several => (icons::FOLDER_OPEN, t("Choose files", "Выберите файлы")),
        Task::Open => (icons::FOLDER_OPEN, t("Choose a file", "Выберите файл")),
        Task::Folder => (icons::FOLDER_OPEN, t("Choose a folder", "Выберите папку")),
        Task::Save => (icons::SAVE, t("Save the file", "Сохранить файл")),
        Task::SaveAll => (icons::SAVE, t("Where to save", "Куда сохранить")),
    };

    let title = if wish.title.trim().is_empty() { usual } else { wish.title.trim() };

    let app = window_name(&held::<Apps>(), &wish.app, "");
    let asks = if app.is_empty() { String::new() } else { format!("{} {app}", t("For:", "Для:")) };

    if chooser.trouble.is_empty() {
        card::hero(c, Tone::Accent, symbol, inside, title, &asks)
    } else {
        card::hero(c, Tone::Error, symbol, inside, title, &chooser.trouble)
    }
}

fn bar(c: &Scheme, chooser: &Chooser, inside: f32) -> Rectangle {
    const FIND: f32 = 230.0;

    let hint = t("Search or a path", "Поиск или путь");

    let find = ui::field(c, Some(icons::SEARCH), FIND, BUTTON, input(SEARCH, hint, chooser::search).on_submit(|_| chooser::open_chosen()));

    let (grid, hidden) = (chooser.habits.grid, chooser.habits.hidden);

    let eye = if hidden { icons::VISIBILITY } else { icons::VISIBILITY_OFF };

    let make = || {
        write(MAKER, "");

        let makes = Chooser::read().makes;

        want(if makes { SEARCH } else { MAKER });

        chooser::start_making();
    };

    let room = inside - FIND - BUTTON * 4.0 - ui::APART * 5.0;

    let row = Row::new(children![
        ui::icon_button(c, "files up", icons::ARROW_UPWARD, BUTTON, Look::Tonal, chooser::up),
        trail(c, chooser, room),
        find,
        ui::icon_toggle(c, "files hidden", eye, BUTTON, hidden, || chooser::change_habits(|habits| habits.hidden = !habits.hidden)),
        ui::icon_toggle(c, "files grid", if grid { icons::VIEW_LIST } else { icons::GRID_VIEW }, BUTTON, false, || chooser::change_habits(|habits| habits.grid = !habits.grid)),
        ui::icon_toggle(c, "files make", icons::CREATE_NEW_FOLDER, BUTTON, chooser.makes, make),
    ])
    .gap(ui::APART)
    .align(Center);

    Rectangle::new().width(inside).height(BUTTON).child(row)
}

/// The folders on the way here. Those that do not fit are left out from the front.
fn trail(c: &Scheme, chooser: &Chooser, room: f32) -> Rectangle {
    const MOST: f32 = 170.0;
    const SIGN: f32 = 26.0;
    const CUT: f32 = 40.0;

    let roots = chooser.places.iter().filter(|place| matches!(place.symbol, icons::HOME | icons::USB | icons::HARD_DRIVE));

    let root = roots.filter(|place| chooser.folder.starts_with(&place.path)).max_by_key(|place| place.path.components().count());

    let mut steps: Vec<(Option<&'static str>, String, PathBuf)> = Vec::new();

    let start = root.map_or(Path::new("/"), |place| &place.path);

    let first = root.map_or_else(|| (icons::HARD_DRIVE, String::from("/")), |place| (place.symbol, place.name.clone()));

    steps.push((Some(first.0), first.1, start.to_path_buf()));

    let mut path = start.to_path_buf();

    for part in chooser.folder.strip_prefix(start).unwrap_or(Path::new("")).components() {
        path.push(part);

        steps.push((None, chooser.name_of(&path), path.clone()));
    }

    let wide = |(symbol, name, _): &(Option<&str>, String, PathBuf)| {
        (ui::width_of(&strong(name.as_str(), BODY, c.on_surface)) + 24.0 + if symbol.is_some() { SIGN } else { 0.0 }).min(MOST)
    };

    let mut from = steps.len() - 1;
    let mut used = wide(&steps[from]);

    while from > 0 {
        let more = wide(&steps[from - 1]) + ROW_GAP;
        let cut = if from > 1 { CUT + ROW_GAP } else { 0.0 };

        if used + more + cut > room {
            break;
        }

        used += more;
        from -= 1;
    }

    let mut pieces: Items = Vec::new();

    let shown = steps.len() - from;
    let count = shown + usize::from(from > 0);

    if from > 0 {
        let above = steps[from - 1].2.clone();
        let colors = (surface::inner(c.surface_container_high), c.on_surface_variant);

        let cut = strong("…", BODY, c.on_surface_variant);

        pieces.push(Box::new(ui::piece("files trail more", (CUT, BUTTON), Ends::ALL.beside(0, count), colors, cut, move || chooser::go(&above))));
    }

    for (index, step) in steps.iter().enumerate().skip(from) {
        let is_last = index + 1 == steps.len();

        let (fill, ink) = if is_last { (c.secondary_container, c.on_secondary_container) } else { (surface::inner(c.surface_container_high), c.on_surface_variant) };

        let width = wide(step);

        let mut face: Items = Vec::new();

        if let Some(symbol) = step.0 {
            face.push(Box::new(icon(symbol, 20.0, ink)));
        }

        let words = width - 22.0 - if step.0.is_some() { SIGN } else { 0.0 };

        face.push(Box::new(Rectangle::new().width(words).height(24.0).align_child(Center, Center).child(strong(step.1.as_str(), BODY, ink).elide())));

        let to = step.2.clone();
        let ends = Ends::ALL.beside(index - from + usize::from(from > 0), count);

        pieces.push(Box::new(ui::piece(&format!("files trail {index}"), (width, BUTTON), ends, (fill, ink), Row::new(face).gap(6.0).align(Center), move || {
            chooser::go(&to);
        })));
    }

    Rectangle::new().width(room).height(BUTTON).align_child(Start, Center).child(Row::new(pieces).gap(ROW_GAP))
}

/// The field for the name of a new folder.
fn maker(c: &Scheme, inside: f32) -> Rectangle {
    let done = || {
        let name = TYPED.with_borrow(|typed| typed.get(MAKER).cloned().unwrap_or_default());

        chooser::make(&name);

        if !Chooser::read().makes {
            write(MAKER, "");

            let task = Chooser::read().wish.as_ref().map_or(Task::Open, |wish| wish.task);

            want(main_field(task));
        }
    };

    let button = ui::button(c, "files made", Some(icons::CHECK), t("Create", "Создать"), Look::Filled, done);

    let field = input(MAKER, t("Name of the new folder", "Имя новой папки"), |_| {}).on_submit(move |_| done());

    let room = inside - ui::width_of(&button) - ui::APART;

    Rectangle::new()
        .width(inside)
        .height(FIELD)
        .child(Row::new(children![ui::field(c, Some(icons::CREATE_NEW_FOLDER), room, FIELD, field), button]).gap(ui::APART).align(Center))
}

/// The places, and the kinds of files under them.
fn side(c: &Scheme, chooser: &Chooser, wish: &Wish, tall: f32) -> Column {
    const LINE: f32 = 42.0;

    let line = |id: String, symbol: &str, name: &str, chosen: bool, act: Box<dyn Fn()>| {
        let ink = if chosen { c.on_secondary_container } else { c.on_surface_variant };

        let row = Row::new(children![icon(symbol, 20.0, ink), strong(name, BODY, if chosen { ink } else { c.on_surface }).elide()]);

        ui::card_row(c, &id, chosen, LINE, row.gap(12.0).align(Center).width(Parent), move |_| act())
    };

    let places = chooser.places.iter().enumerate().map(|(index, place)| {
        let path = place.path.clone();

        line(format!("files place {index}"), place.symbol, &place.name, place.path == chooser.folder, Box::new(move || chooser::go(&path)))
    });

    let mut kinds: Vec<Vec<Rectangle>> = Vec::new();

    if wish.filters.len() > 1 {
        let filters = wish.filters.iter().enumerate().map(|(index, filter)| {
            let chosen = index == wish.filter;

            line(format!("files filter {index}"), if chosen { icons::CHECK } else { icons::DRAFT }, &filter.title(), chosen, Box::new(move || chooser::set_filter(index)))
        });

        kinds.push(filters.collect());
    }

    for (index, choice) in wish.choices.iter().enumerate() {
        if choice.options.is_empty() {
            let on = choice.chosen == "true";

            let turn = Box::new(move || chooser::set_choice(index, if on { "false" } else { "true" }));

            kinds.push(vec![line(format!("files choice {index}"), if on { icons::CHECK } else { icons::CLOSE }, &choice.label, on, turn)]);

            continue;
        }

        let options = choice.options.iter().map(|(id, name)| {
            let chosen = *id == choice.chosen;
            let value = id.clone();

            let symbol = if chosen { icons::CHECK } else { icons::TUNE };

            line(format!("files choice {index} {id}"), symbol, name, chosen, Box::new(move || chooser::set_choice(index, &value)))
        });

        kinds.push(options.collect());
    }

    let rows: usize = kinds.iter().map(Vec::len).sum();
    let groups = kinds.len();

    let whole = rows as f32 * (LINE + ROW_GAP) - groups as f32 * ROW_GAP + groups.saturating_sub(1) as f32 * ui::APART;
    let below = whole.min((tall * 0.42).round());

    let above = if groups == 0 { tall } else { tall - below - ui::APART };

    let mut parts: Items = vec![Box::new(ui::scroll(c, PLACES, (SIDE, above), 0.0, ui::rows(places.collect())))];

    if groups > 0 {
        let groups: Items = kinds.into_iter().map(|group| Box::new(ui::rows(group)) as Box<dyn amane::Widget>).collect();

        parts.push(Box::new(ui::scroll(c, KINDS, (SIDE, below), 0.0, Column::new(groups).gap(ui::APART).width(Parent))));
    }

    Column::new(parts).gap(ui::APART)
}

fn files(c: &Scheme, chooser: &Chooser, wish: &Wish, (width, tall): (f32, f32)) -> Column {
    let view = tall - HEAD;

    let place = Rectangle::new().width(width).height(view).align_child(Center, Center);

    let body = if chooser.is_busy() && chooser.seen.is_empty() {
        if chooser.is_slow() { place.child(ui::loader(40.0, c.primary)) } else { place }
    } else if chooser.seen.is_empty() {
        place.child(nothing(c, chooser, wish))
    } else if chooser.habits.grid {
        grid(c, chooser, wish, (width, view))
    } else {
        list(c, chooser, wish, (width, view))
    };

    Column::new(children![head(c, chooser, width), body])
}

fn nothing(c: &Scheme, chooser: &Chooser, wish: &Wish) -> Rectangle {
    if let Some(path) = chooser.typed_path() {
        let there = path.exists();

        let title = if there { t("Enter opens it", "Enter откроет его") } else { t("There is no such file", "Такого файла нет") };

        return ui::empty(c, if there { icons::FOLDER_OPEN } else { icons::SEARCH_OFF }, title, &chooser.told(&path).to_string_lossy());
    }

    if !chooser.query.is_empty() {
        return ui::empty(c, icons::SEARCH_OFF, t("Nothing found", "Ничего не найдено"), "");
    }

    if !chooser.trouble.is_empty() {
        return ui::empty(c, icons::ERROR, t("Could not be opened", "Не удалось открыть"), "");
    }

    if !chooser.has_any() {
        return ui::empty(c, icons::FOLDER_OPEN, t("Empty", "Здесь пусто"), "");
    }

    let filter = wish.filters.get(wish.filter).map(|filter| filter.title()).unwrap_or_default();

    ui::empty(c, icons::SEARCH_OFF, t("Nothing suitable here", "Здесь нет подходящего"), &filter)
}

fn head(c: &Scheme, chooser: &Chooser, width: f32) -> Rectangle {
    let column = |sort: Sort, name: &str, width: f32| {
        let is = chooser.habits.sort == sort;
        let ink = if is { c.primary } else { c.on_surface_variant };

        let mut row: Items = vec![Box::new(strong(name, SMALL, ink))];

        if is {
            let falls = (sort == Sort::Name) == chooser.habits.reversed;

            row.push(Box::new(icon(if falls { icons::ARROW_DOWNWARD } else { icons::ARROW_UPWARD }, 14.0, ink)));
        }

        let id = format!("files sort {name}");

        let place = Rectangle::new().width(width).height(HEAD - 4.0).radius(8.0).fill(ui::lit(&id, Color::TRANSPARENT, c.on_surface));

        ui::tap(place.align_child(Start, Center).child(Row::new(row).gap(4.0).align(Center)), &id, move || chooser::sort_by(sort))
    };

    let names = width - STRIP - 28.0 - SIZES - DATES;

    let row = Row::new(children![
        ui::space(14.0, 1.0),
        column(Sort::Name, t("Name", "Имя"), names),
        column(Sort::Size, t("Size", "Размер"), SIZES),
        column(Sort::Changed, t("Changed", "Изменён"), DATES),
    ]);

    Rectangle::new().width(width).height(HEAD).child(row)
}

fn list(c: &Scheme, chooser: &Chooser, wish: &Wish, (width, view): (f32, f32)) -> Rectangle {
    let wide = width - STRIP;

    let count = chooser.seen.len();
    let whole = count as f32 * (ROW + ROW_GAP) - ROW_GAP;

    let offset = sight(LIST, chooser.turn, view, whole).offset;

    let rows = chooser.seen.iter().enumerate().skip((offset / (ROW + ROW_GAP)) as usize).take((view / ROW) as usize + 2).map(|(index, item)| {
        let row = Ends::ALL.below(index, count).on(row(c, chooser, wish, item, index, wide));

        Box::new(ui::below(index as f32 * (ROW + ROW_GAP), row)) as Box<dyn amane::Widget>
    });

    let rows = Stack::new(rows.collect());

    ui::scroll(c, LIST, (width, view), STRIP, Rectangle::new().width(wide).height(whole).child(rows))
}

fn row(c: &Scheme, chooser: &Chooser, wish: &Wish, item: &Arc<Item>, index: usize, wide: f32) -> Rectangle {
    const SIGN: f32 = 32.0;

    let chosen = chooser.is_chosen(&item.path);

    let (ink, faint) = if chosen { (c.on_secondary_container, c.on_secondary_container) } else { (c.on_surface, c.on_surface_variant) };

    let size = if item.is_folder { String::new() } else { size_text(item.size as f64) };

    let names = wide - 28.0 - SIGN - 12.0 - SIZES - DATES;

    let cell = |width: f32, words: amane::Text| Rectangle::new().width(width).height(24.0).align_child(Start, Center).child(words);

    let line = Row::new(children![
        sign(c, chooser, wish, item, index, SIGN),
        ui::space(12.0, 1.0),
        cell(names, strong(item.name.as_str(), BODY, ink).elide()),
        cell(SIZES, text(size, SMALL, faint)),
        cell(DATES - 14.0, text(when(item.changed), SMALL, faint).elide()),
    ])
    .align(Center);

    let path = item.path.clone();

    ui::card_row(c, &format!("files row {index}"), chosen, ROW, line, move |button| tap(button, &path))
}

fn tap(button: amane::Button, path: &Path) {
    if button == amane::Button::Left {
        let held = HELD.get();

        chooser::tap(path, held.shift, held.ctrl);
    }
}

fn sign(c: &Scheme, chooser: &Chooser, wish: &Wish, item: &Arc<Item>, index: usize, size: f32) -> Rectangle {
    let can = wish.several && item.is_folder == (wish.task == Task::Folder);

    let id = format!("files mark {index}");

    let is_marked = chooser.marked.contains(&item.path);

    let face = if is_marked {
        ui::badge(icons::CHECK, ui::shapes::Form::Circle, size, c.primary, c.on_primary)
    } else if can && motion::is_hovered(&id) {
        ui::badge(icons::CHECK, ui::shapes::Form::Circle, size, c.surface_container_highest, c.on_surface_variant)
    } else if let Some(picture) = picture(item) {
        Rectangle::new().width(size).height(size).radius(8.0).fill(Image::cover(picture).thumbnail(96, 96))
    } else {
        let ink = if item.is_folder { c.primary } else { c.on_surface_variant };

        ui::boxed(size, size, icon(item.symbol, 24.0, ink))
    };

    if !can {
        return face;
    }

    let path = item.path.clone();

    ui::tap(face, &id, move || chooser::toggle(&path))
}

fn picture(item: &Item) -> Option<PathBuf> {
    if item.is_folder {
        return None;
    }

    PICTURES.with_borrow_mut(|known| known.entry((item.path.clone(), item.changed)).or_insert_with(|| chooser::picture(item)).clone())
}

fn grid(c: &Scheme, chooser: &Chooser, wish: &Wish, (width, view): (f32, f32)) -> Rectangle {
    let wide = width - STRIP;

    let columns = ((wide + ROW_GAP) / (NARROWEST + ROW_GAP)).floor().max(1.0);
    let tile = ((wide - ROW_GAP * (columns - 1.0)) / columns).floor();

    let columns = columns as usize;

    COLUMNS.set(columns);

    let count = chooser.seen.len();
    let lines = count.div_ceil(columns);

    let whole = lines as f32 * (TILE + ROW_GAP) - ROW_GAP;

    let offset = sight(LIST, chooser.turn, view, whole).offset;

    let first = (offset / (TILE + ROW_GAP)) as usize;

    let rows = (first..lines.min(first + (view / TILE) as usize + 2)).map(|line| {
        let from = line * columns;

        let tiles = (from..count.min(from + columns)).map(|index| {
            let column = index - from;

            let ends = Ends {
                left: column == 0,
                right: column + 1 == columns || index + 1 == count,
                top: line == 0,
                bottom: index + columns >= count,
            };

            Box::new(ends.on(self::tile(c, chooser, wish, &chooser.seen[index], index, tile))) as Box<dyn amane::Widget>
        });

        let row = Rectangle::new().width(wide).height(TILE).child(Row::new(tiles.collect()).gap(ROW_GAP));

        Box::new(ui::below(line as f32 * (TILE + ROW_GAP), row)) as Box<dyn amane::Widget>
    });

    let rows = Stack::new(rows.collect());

    ui::scroll(c, LIST, (width, view), STRIP, Rectangle::new().width(wide).height(whole).child(rows))
}

fn tile(c: &Scheme, chooser: &Chooser, wish: &Wish, item: &Arc<Item>, index: usize, wide: f32) -> Rectangle {
    const PICTURE: f32 = 88.0;
    const PAD: f32 = 8.0;
    const MARK: f32 = 26.0;

    let chosen = chooser.is_chosen(&item.path);
    let id = format!("files row {index}");

    let (fill, ink) = if chosen { (c.secondary_container, c.on_secondary_container) } else { (surface::inner(c.surface_container_high), c.on_surface) };

    let room = wide - PAD * 2.0;

    let front = match picture(item) {
        Some(picture) => Rectangle::new().width(room).height(PICTURE).radius(12.0).fill(Image::cover(picture).thumbnail(256, 176)),
        None => ui::boxed(room, PICTURE, icon(item.symbol, 48.0, if item.is_folder { c.primary } else { c.on_surface_variant })),
    };

    let name = strong(item.name.as_str(), SMALL, ink);
    let name = if ui::width_of(&name) > room { name.elide() } else { name };
    let name = Rectangle::new().width(room).height(24.0).align_child(Center, Center).child(name);

    let can = wish.several && item.is_folder == (wish.task == Task::Folder);
    let is_marked = chooser.marked.contains(&item.path);

    let mut parts: Items = vec![Box::new(ui::at(PAD, PAD, front)), Box::new(ui::at(PAD, PICTURE + PAD + 6.0, name))];

    if can && (is_marked || motion::is_hovered(&id) || motion::is_hovered(&format!("files mark {index}"))) {
        let (fill, ink) = if is_marked { (c.primary, c.on_primary) } else { (c.surface_container_highest, c.on_surface_variant) };

        let badge = ui::badge(icons::CHECK, ui::shapes::Form::Circle, MARK, fill, ink);
        let path = item.path.clone();

        parts.push(Box::new(ui::at(wide - PAD - MARK - 4.0, PAD + 4.0, ui::tap(badge, &format!("files mark {index}"), move || chooser::toggle(&path)))));
    }

    let path = item.path.clone();

    let body = Rectangle::new().width(wide).height(TILE).fill(ui::lit(&id, fill, ink)).child(Stack::new(parts));

    ui::tap_with(body, &id, move |button| tap(button, &path))
}

/// The time for today, the day for this year, and the year for the rest.
fn when(changed: i64) -> String {
    let Some(time) = DateTime::from_timestamp(changed, 0).filter(|_| changed > 0).map(|time| time.with_timezone(&Local)) else {
        return String::new();
    };

    let now = Local::now();

    if time.date_naive() == now.date_naive() {
        time.format("%H:%M").to_string()
    } else if time.year() == now.year() {
        day_month(time.day(), time.month())
    } else {
        time.format("%d.%m.%Y").to_string()
    }
}

fn buttons(c: &Scheme, chooser: &Chooser, wish: &Wish, inside: f32) -> Rectangle {
    if chooser.replaces.is_some() {
        return card::presses(
            c,
            inside,
            vec![
                Press::new("files back", t("Back", "Назад"), Look::Plain, chooser::cancel),
                Press::new("files replace", t("Replace", "Заменить"), Look::Filled, chooser::accept).symbol(icons::CHECK),
            ],
        );
    }

    let own = wish.label.replace(['_', '&'], "");

    let usual = match wish.task {
        Task::Open => t("Open", "Открыть"),
        Task::Folder => t("Choose", "Выбрать"),
        Task::Save | Task::SaveAll => t("Save", "Сохранить"),
    };

    let word = if own.trim().is_empty() { usual } else { own.trim() };

    let label = match wish.task {
        Task::Folder | Task::SaveAll if chooser.count() < 2 => {
            let folder = chooser.marked.first().or(chooser.chosen.as_ref()).unwrap_or(&chooser.folder);

            format!("{word}: {}", short(&chooser.name_of(folder)))
        }
        _ if chooser.count() > 1 => format!("{word} ({})", chooser.count()),
        _ => String::from(word),
    };

    let symbol = if matches!(wish.task, Task::Save | Task::SaveAll) { icons::SAVE } else { icons::CHECK };

    let look = if chooser.is_ready() { Look::Filled } else { Look::Tonal };

    card::presses(
        c,
        inside,
        vec![
            Press::new("files cancel", t("Cancel", "Отмена"), Look::Plain, chooser::cancel),
            Press::new("files accept", &label, look, chooser::accept).symbol(symbol),
        ],
    )
}

fn short(name: &str) -> String {
    const MOST: usize = 28;

    if name.chars().count() <= MOST { String::from(name) } else { name.chars().take(MOST - 1).chain(['…']).collect() }
}
