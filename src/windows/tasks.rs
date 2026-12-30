//! The task manager: how busy the machine is, and what keeps it so.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use amane::{
    Apps, Center, Color, Column, End, Key, Padding, Parent, Rectangle, Row, Service, Stack, Start, TextInput, Widget,
    Window, children, close_window, open_window, window_size,
};

use crate::i18n::{plural, russian, t};
use crate::panels::resources::of;
use crate::services::held::{held, shared};
use crate::services::processes::{Process, Processes, end, keep_watching};
use crate::services::stats::{Stats, size_text};
use crate::services::{app_icon, menu_icon, same_app, window_name, windows};
use crate::theme::{Scheme, Theme, alpha, mix};
use crate::ui::motion::{self, QUICK, STEADY, glide, glide_from};
use crate::ui::scroll;
use crate::ui::shapes::{Form, graph};
use crate::ui::{self, BODY, Ends, Items, Look, ROW_GAP, SMALL, icon, icons, lit, meter, segmented, strong, surface, text, width_of};

mod usage;

const NAME: &str = "tasks";

const LIST: &str = "processes";

const EDGE: f32 = 20.0;
const GAP: f32 = 12.0;

/// A card above the list, and a row in it.
const CARD: f32 = 136.0;
const ROW: f32 = 58.0;

/// What a row leaves free at its sides, its icon, and where the words begin after that.
const PAD: f32 = 14.0;
const PICTURE: f32 = 32.0;
const INDENT: f32 = PICTURE + 14.0;

/// The columns with numbers, and the one with the button after them.
const NUMBER: f32 = 112.0;
const LAST: f32 = 52.0;

/// A process of an opened program.
const PART: f32 = 34.0;

/// More than these are a few hundred lines of the same.
const PARTS: usize = 12;

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Processor,
    Memory,
    Time,
    Traffic,
    Energy,
}

#[derive(Clone, Copy, PartialEq)]
enum Show {
    Apps,
    All,
    Usage,
}

pub struct Tasks {
    show: Show,
    order: Order,
    period: u64,
    measure: Order,
    query: String,
    opened: String,
    /// A program that was asked to close, and when, so it can be ended for good if it does not.
    asked: Option<(String, Instant)>,
}

shared!(Tasks);

impl Service for Tasks {
    fn new() -> Self {
        Self { show: Show::Apps, order: Order::Processor, period: 1, measure: Order::Time, query: String::new(), opened: String::new(), asked: None }
    }

    fn listen() {}
}

/// What the list was made for. It stays the same for as long as none of this changes.
#[derive(Clone, PartialEq)]
struct Asked {
    round: u64,
    apps: (usize, usize),
    all: bool,
    order: Order,
    query: String,
    /// Nothing jumps away from under the pointer.
    steady: bool,
    russian: bool,
}

#[derive(Default)]
struct Listed {
    asked: Option<Asked>,
    /// In the order they are drawn in.
    programs: Rc<Vec<Program>>,
    /// Those that are opened up, or were a moment ago.
    unfolded: Vec<String>,
}

thread_local! {
    static LISTED: RefCell<Listed> = RefCell::default();
}

pub fn open() {
    if windows::raise(NAME, "amend4-tasks") {
        return;
    }

    TextInput::set_text("tasks search", "");

    let mut tasks = Tasks::write();

    tasks.query.clear();
    tasks.opened.clear();

    drop(tasks);

    open_window(NAME, view);
}

pub fn view() -> Window {
    keep_watching();

    let c = Theme::colors();
    let tasks = Tasks::read();

    let (width, height) = match window_size() {
        (width, height) if width > 1.0 => (width, height),
        _ => (980.0, 700.0),
    };

    let inside = (width - EDGE * 2.0).min(1200.0);

    let which = segmented(
        &c,
        "tasks which",
        &[
            (Show::Apps, String::from(t("Apps", "Программы"))),
            (Show::All, String::from(t("Everything", "Всё"))),
            (Show::Usage, String::from(t("Usage", "Использование"))),
        ],
        tasks.show,
        |show| Tasks::write().show = show,
    );

    let counts = tasks.show == Show::Usage;

    let is_narrow = counts && width_of(&which) + 12.0 + width_of(&usage::periods(&c, tasks.period)) + 136.0 > inside;

    let which = if counts && !is_narrow { usage::beside(which, usage::periods(&c, tasks.period)) } else { which };

    let search = ui::field(
        &c,
        Some(icons::SEARCH),
        (inside - width_of(&which) - 16.0).clamp(120.0, 280.0),
        40.0,
        TextInput::new("tasks search").placeholder(t("Search", "Поиск")).on_change(|query| Tasks::write().query = query.to_lowercase()),
    );

    let (cards, cards_height) = if counts { usage::cards(&c, inside, &tasks) } else { cards(&c, inside, tasks.order) };

    let bar_height = if is_narrow { 80.0 + GAP } else { 40.0 };

    let bar = Rectangle::new().width(inside).height(bar_height);

    let bar = if is_narrow {
        bar.child(Column::new(children![which, usage::periods(&c, tasks.period)]).gap(GAP))
    } else {
        bar.child(ui::spread(which, search))
    };

    let room = height - EDGE - cards_height - bar_height - GAP * 2.0;

    let list = if counts { usage::programs(&c, &tasks, inside, room) } else { programs(&c, inside, room) };

    let body = Column::new(children![cards, ui::space(1.0, GAP), bar, ui::space(1.0, GAP), list])
        .width(Parent);

    Window::new()
        .title(t("Task manager", "Диспетчер задач"))
        .size(980.0, 700.0)
        .resizable(true)
        .on_key(|key| {
            if key == Key::Escape {
                close_window(NAME);
            }
        })
        .child(
            Rectangle::new()
                .width(Parent)
                .height(Parent)
                .fill(c.surface)
                .padding(Padding { top: EDGE, ..Default::default() })
                .align_child(Center, Start)
                .child(Rectangle::new().width(inside).height(Parent).child(body)),
        )
}

struct Card<'a> {
    name: &'a str,
    symbol: &'a str,
    form: Form,
    level: String,
    detail: String,
    history: VecDeque<f32>,
    color: Color,
    ink: Color,
    /// The list can be sorted by it.
    order: Option<Order>,
    cores: &'a [f32],
}

/// The load of everything there is to measure, side by side.
fn cards(c: &Scheme, width: f32, order: Order) -> (Column, f32) {
    let stats = Stats::read();
    let processes = Processes::read();

    let per_second = t("/s", "/с");

    let speed = |bytes: f32| format!("{}{per_second}", size_text(f64::from(bytes)));

    let degrees = |degrees: Option<f32>| degrees.map(|degrees| format!("{degrees:.0} °C"));

    let clock = stats.clock.map(|clock| format!("{clock:.1} {}", t("GHz", "ГГц")));

    let joined = |parts: [Option<String>; 2]| parts.into_iter().flatten().collect::<Vec<_>>().join("  ");

    // the network has no natural top, so the busiest moment sets it
    let busiest = stats.received_history.iter().copied().fold(64.0 * 1024.0, f32::max);

    let mut cards = vec![
        Card {
            name: t("CPU", "Процессор"),
            symbol: icons::MEMORY,
            form: Form::Cookie(9),
            level: format!("{:.0}%", stats.cpu * 100.0),
            detail: joined([degrees(stats.temperature), clock]),
            history: stats.cpu_history.clone(),
            color: c.primary,
            ink: c.on_primary,
            order: Some(Order::Processor),
            cores: &stats.cores,
        },
        Card {
            name: t("Memory", "Память"),
            symbol: icons::MEMORY_ALT,
            form: Form::Clover(4),
            level: format!("{:.0}%", stats.memory() * 100.0),
            detail: of(stats.memory_used, stats.memory_total),
            history: stats.memory_history.clone(),
            color: c.tertiary,
            ink: c.on_tertiary,
            order: Some(Order::Memory),
            cores: &[],
        },
    ];

    if let Some(card) = &processes.card {
        cards.push(Card {
            name: t("Graphics", "Видеокарта"),
            symbol: icons::DEVELOPER_BOARD,
            form: Form::Cookie(6),
            level: format!("{:.0}%", card.load * 100.0),
            detail: joined([degrees(card.temperature), (card.memory.1 > 0).then(|| of(card.memory.0, card.memory.1))]),
            history: processes.card_history.clone(),
            color: c.secondary,
            ink: c.on_secondary,
            order: None,
            cores: &[],
        });
    }

    cards.push(Card {
        name: t("Network", "Сеть"),
        symbol: icons::SWAP_VERT,
        form: Form::Circle,
        level: speed(stats.received),
        detail: format!("↑ {}", speed(stats.sent)),
        history: stats.received_history.iter().map(|value| value / busiest).collect(),
        color: c.secondary,
        ink: c.on_secondary,
        order: None,
        cores: &[],
    });

    lay(c, width, cards, order)
}

fn lay(c: &Scheme, width: f32, cards: Vec<Card>, order: Order) -> (Column, f32) {
    // on a narrow window they stand in two rows
    let across = if width >= cards.len() as f32 * 190.0 { cards.len() } else { 2 };

    let all = cards.len().div_ceil(across);

    let mut rows: Items = Vec::new();
    let mut cards = cards.into_iter().peekable();

    while cards.peek().is_some() {
        let row: Vec<Card> = cards.by_ref().take(across).collect();

        let count = row.len();

        // one that is left over takes the whole row, and so does what is left of a pixel
        let each = ((width - ROW_GAP * (count - 1) as f32) / count as f32).floor();
        let last = width - (each + ROW_GAP) * (count - 1) as f32;

        let ends = Ends::ALL.below(rows.len(), all);

        let row = row.into_iter().enumerate().map(|(place, item)| {
            let chosen = item.order.is_some_and(|known| known == order);
            let wide = if place + 1 == count { last } else { each };

            Box::new(card(c, item, wide, ends.beside(place, count), chosen)) as Box<dyn Widget>
        });

        rows.push(Box::new(Row::new(row.collect()).gap(ROW_GAP)));
    }

    let height = rows.len() as f32 * (CARD + ROW_GAP) - ROW_GAP;

    (Column::new(rows).gap(ROW_GAP), height)
}

fn card(c: &Scheme, card: Card, width: f32, ends: Ends, chosen: bool) -> Rectangle {
    const PAD: f32 = 14.0;
    const BADGE: f32 = 36.0;
    const GRAPH: f32 = 46.0;

    let id = format!("tasks card {}", card.name);

    let part = glide(format!("{id} chosen"), if chosen { 1.0 } else { 0.0 }, QUICK);

    let base = mix(surface::inner(c.surface_container), c.secondary_container, part);
    let ink = mix(c.on_surface, c.on_secondary_container, part);
    let quiet = mix(c.on_surface_variant, c.on_secondary_container, part);

    let values: Vec<f32> = card.history.iter().copied().collect();

    let badge = ui::badge(card.symbol, card.form, BADGE, card.color, card.ink);

    let mut head: Items = vec![Box::new(badge), Box::new(strong(card.name, BODY, ink))];

    // a bar for every thread, as long as they can be told apart
    let room = width - PAD * 2.0 - BADGE - 10.0 - width_of(&strong(card.name, BODY, ink)) - 16.0;

    if !card.cores.is_empty() && card.cores.len() as f32 * 6.0 <= room {
        let bars = card.cores.iter().map(|load| {
            let tall = 4.0 + load.clamp(0.0, 1.0) * 18.0;

            let bar = Rectangle::new().width(4.0).height(tall).radius(2.0).fill(if *load > 0.9 { c.error } else { card.color });

            Box::new(Rectangle::new().width(4.0).height(22.0).align_child(Center, End).child(bar)) as Box<dyn Widget>
        });

        let wide = card.cores.len() as f32 * 6.0 - 2.0;

        head.push(Box::new(ui::space((room - 4.0 - wide).max(0.0), 1.0)));
        head.push(Box::new(Row::new(bars.collect()).gap(2.0)));
    }

    let detail = text(card.detail, SMALL, quiet);

    let number = strong(card.level, 26.0, ink);

    let words = Rectangle::new().width(width - PAD * 2.0).height(32.0).child(
        Row::new(children![number, Rectangle::new().width(Parent).height(20.0).align_child(End, Center).child(detail.elide())])
            .gap(10.0)
            .align(Center)
            .width(Parent),
    );

    let layers = children![
        ui::at(0.0, CARD - GRAPH, Rectangle::new().width(width).height(GRAPH).child(graph(&values, width, GRAPH, card.color, alpha(card.color, 0.22)))),
        ui::at(PAD, 12.0, Rectangle::new().width(width - PAD * 2.0).height(BADGE).child(Row::new(head).gap(10.0).align(Center))),
        ui::at(PAD, 12.0 + BADGE + 4.0, words),
    ];

    // the one the list is sorted by is round on all sides
    let round = motion::spring(format!("{id} round"), if chosen { 1.0 } else { 0.0 });

    let inner = ui::squeezed(&id, ui::INNER + (ui::corner() - ui::INNER) * round, 4.0);

    let body = ends
        .corners(ui::squeezed(&id, ui::corner(), 10.0), inner)
        .on(Rectangle::new().width(width).height(CARD))
        .clip()
        .fill(if card.order.is_some() { lit(&id, base, ink) } else { base })
        .child(Stack::new(layers));

    match card.order {
        Some(order) => ui::tap(body, &id, move || {
            let mut tasks = Tasks::write();

            match order {
                Order::Processor | Order::Memory => tasks.order = order,
                Order::Time | Order::Traffic | Order::Energy => tasks.measure = order,
            }
        }),
        None => body,
    }
}

/// A program with all its processes.
#[derive(Clone)]
struct Program {
    key: String,
    name: String,
    icon: Option<PathBuf>,
    cpu: f32,
    memory: u64,
    /// The busiest come first.
    parts: Vec<Process>,
}

fn grouped(list: &[Process]) -> Vec<Program> {
    let mut groups: Vec<Program> = Vec::new();

    for process in list {
        let at = groups.iter().position(|known| known.key == process.program).unwrap_or_else(|| {
            groups.push(Program {
                key: process.program.clone(),
                name: process.program.clone(),
                icon: None,
                cpu: 0.0,
                memory: 0,
                parts: Vec::new(),
            });

            groups.len() - 1
        });

        let group = &mut groups[at];

        group.cpu += process.cpu;
        group.memory += process.memory;
        group.parts.push(process.clone());
    }

    groups
}

/// Everything the list shows now. There can be hundreds of programs and frames follow each other
/// quickly, so this is only worked out when something has changed.
fn listed(tasks: &Tasks, processes: &Processes) -> Rc<Vec<Program>> {
    let apps = held::<Apps>();

    let asked = Asked {
        round: processes.round,
        apps: (apps.list().as_ptr() as usize, apps.list().len()),
        all: tasks.show == Show::All,
        order: tasks.order,
        query: tasks.query.clone(),
        steady: motion::hovered().starts_with("process "),
        russian: russian(),
    };

    LISTED.with_borrow_mut(|listed| {
        if listed.asked.as_ref() != Some(&asked) {
            let before: HashMap<&str, usize> = listed.programs.iter().enumerate().map(|(place, group)| (group.key.as_str(), place)).collect();

            let mut fresh = sorted(tasks, processes, &apps);

            if asked.steady {
                fresh.sort_by_key(|group| before.get(group.key.as_str()).copied().unwrap_or(usize::MAX));
            }

            drop(before);

            listed.programs = Rc::new(fresh);
            listed.asked = Some(asked);
        }

        Rc::clone(&listed.programs)
    })
}

fn sorted(tasks: &Tasks, processes: &Processes, apps: &Apps) -> Vec<Program> {
    let mut groups = grouped(&processes.list);

    let windows = windows::Windows::read();

    for group in &mut groups {
        // themes have an icon for "sleep" too, and only a window makes a program of what is in no menu
        let seen = windows.list.iter().any(|window| same_app(&window.app, &group.key));

        group.icon = if seen { app_icon(apps, &group.key) } else { menu_icon(apps, &group.key) };

        if group.icon.is_some() {
            group.name = window_name(apps, &group.key, "");
        }

        group.parts.sort_by(|one, other| {
            let load = other.cpu.partial_cmp(&one.cpu).unwrap_or(Ordering::Equal);

            if tasks.order == Order::Memory { other.memory.cmp(&one.memory) } else { load.then(other.memory.cmp(&one.memory)) }
        });
    }

    // what was searched for is found wherever it is
    if tasks.query.is_empty() {
        let some = groups.iter().any(|group| group.icon.is_some());

        groups.retain(|group| tasks.show == Show::All || !some || group.icon.is_some());
    } else {
        groups.retain(|group| {
            let fits = |text: &str| text.to_lowercase().contains(&tasks.query);

            fits(&group.name) || group.parts.iter().any(|part| fits(&part.name) || part.pid.to_string() == tasks.query)
        });
    }

    groups.sort_by(|one, other| {
        let load = other.cpu.partial_cmp(&one.cpu).unwrap_or(Ordering::Equal);
        let memory = other.memory.cmp(&one.memory);

        let order = if tasks.order == Order::Memory { memory } else { load.then(memory) };

        order.then_with(|| one.name.to_lowercase().cmp(&other.name.to_lowercase()))
    });

    groups
}

/// How much is seen below a program that is opened up, or about to be.
fn below(group: &Program, opened: bool) -> f32 {
    let known = LISTED.with_borrow(|listed| listed.unfolded.contains(&group.key));

    if !opened && !known {
        return 0.0;
    }

    let whole = if opened { group.parts.len().min(PARTS) as f32 * PART + 10.0 } else { 0.0 };

    let below = glide_from(format!("process {} height", group.key), 0.0, whole, STEADY).round();

    LISTED.with_borrow_mut(|listed| match opened || below > 0.0 {
        true if !known => listed.unfolded.push(group.key.clone()),
        false => listed.unfolded.retain(|key| *key != group.key),
        true => {}
    });

    below
}

fn programs(c: &Scheme, width: f32, height: f32) -> Rectangle {
    let tasks = Tasks::read();
    let processes = Processes::read();

    let cores = Stats::read().cores.len().max(1) as f32;

    let groups = listed(&tasks, &processes);

    if groups.is_empty() {
        // the first look takes a moment, and then there is always something
        let nothing: Rectangle = if processes.list.is_empty() {
            ui::boxed(width, height.min(200.0), ui::loader(40.0, c.primary))
        } else {
            ui::empty(c, icons::SEARCH_OFF, t("Nothing found", "Ничего не найдено"), "")
        };

        return Rectangle::new().width(width).height(height).align_child(Center, Start).child(nothing);
    }

    let most = groups.iter().map(|group| group.memory).max().unwrap_or(1).max(1) as f32;

    let mut whole = 0.0;

    let places: Vec<(f32, f32)> = groups
        .iter()
        .map(|group| {
            let (top, below) = (whole, below(group, tasks.opened == group.key));

            whole += ROW + below + ui::ROW_GAP;

            (top, below)
        })
        .collect();

    whole += EDGE - ui::ROW_GAP;

    // another list starts at its top
    let mut turn = DefaultHasher::new();

    (tasks.show == Show::All, &tasks.query).hash(&mut turn);

    let offset = scroll::sight(LIST, turn.finish(), height, whole).offset;

    // only what is in sight is made
    let rows = groups.iter().zip(places).enumerate().filter(|(_, (_, (top, below)))| *top < offset + height && top + ROW + below > offset);

    let rows: Items = rows
        .map(|(index, (group, (top, below)))| {
            let row = program(c, group, (width, below), (cores, most), tasks.opened == group.key, &tasks.asked);

            let row = ui::Ends::ALL.below(index, groups.len()).on(row);

            Box::new(ui::below(top, row)) as Box<dyn Widget>
        })
        .collect();

    ui::scroll(c, LIST, (width + EDGE, height), EDGE, Rectangle::new().width(width).height(whole).child(Stack::new(rows)))
}

/// A share with one digit after the point, or the comma.
fn decimal(share: f32) -> String {
    let share = format!("{share:.1}%");

    if russian() { share.replace('.', ",") } else { share }
}

fn count_text(count: usize) -> String {
    let word = if russian() { plural(count as u64, "процесс", "процесса", "процессов") } else { "processes" };

    format!("{count} {word}")
}

fn program(
    c: &Scheme,
    group: &Program,
    (width, below): (f32, f32),
    (cores, most): (f32, f32),
    opened: bool,
    asked: &Option<(String, Instant)>,
) -> Rectangle {
    let id = format!("process {}", group.key);

    let picture = match &group.icon {
        Some(path) => ui::tint::tile(c, path, PICTURE, ui::tile_corner(PICTURE), 0.0),
        None => ui::stand_in(c, &group.key, PICTURE),
    };

    // the number over a line that shows how much of all it is
    let number = |value: String, share: f32, color: Color| {
        let lively = share > 0.005;

        let ink = if lively { c.on_surface } else { c.on_surface_variant };

        Rectangle::new().width(NUMBER).height(ROW).align_child(End, Center).child(
            Column::new(children![
                Rectangle::new().width(NUMBER - 24.0).height(18.0).align_child(End, Center).child(strong(value, 14.0, ink)),
                meter(share, NUMBER - 24.0, 4.0, color, c.surface_container_highest),
            ])
            .gap(4.0),
        )
    };

    let share = group.cpu / cores;

    let room = width - PAD * 2.0 - INDENT - NUMBER * 2.0 - LAST;

    let count = if group.parts.len() > 1 { count_text(group.parts.len()) } else { String::new() };

    let stubborn = asked.as_ref().is_some_and(|(key, at)| *key == group.key && at.elapsed() > Duration::from_secs(3));

    // it only shows where it can be used, so the list stays calm
    let near = motion::is_hovered(&id) || motion::is_hovered(&format!("{id} end")) || opened || stubborn;

    let amount = glide(format!("{id} near"), if near { 1.0 } else { 0.0 }, QUICK);

    let (key, pids) = (group.key.clone(), group.parts.iter().map(|part| part.pid).collect::<Vec<_>>());

    let look = if stubborn { Look::Filled } else { Look::Plain };

    let finish = ui::icon_button(c, &format!("{id} end"), if stubborn { icons::DANGEROUS } else { icons::CLOSE }, 36.0, look, move || {
        close(&key, &pids, stubborn);
    });

    let line = Row::new(children![
        picture,
        ui::space(INDENT - PICTURE, 1.0),
        Rectangle::new().width(room).height(ROW).align_child(Start, Center).child(ui::two_lines(c, &group.name, &count)),
        number(decimal(share * 100.0), share, if share > 0.5 { c.error } else { c.primary }),
        number(size_text(group.memory as f64), group.memory as f32 / most, c.tertiary),
        Rectangle::new().width(LAST).height(36.0).align_child(Center, Center).opacity(amount).child(finish),
    ])
    .align(Center);

    let line = Rectangle::new().width(width - PAD * 2.0).height(ROW).align_child(Start, Center).child(line);

    let height = ROW + below;

    let mut layers: Items = vec![Box::new(line)];

    if below > 0.0 {
        let parts = group.parts.iter().take(PARTS).map(|process| Box::new(part(c, process, width - PAD * 2.0, cores)) as Box<dyn Widget>);

        layers.push(Box::new(Column::new(parts.collect())));
    }

    let key = group.key.clone();

    let base = surface::inner(if opened { c.surface_container_high } else { c.surface_container });

    ui::tap(
        Rectangle::new()
            .width(width)
            .height(height)
            .clip()
            .fill(lit(&id, base, c.on_surface))
            .padding(Padding { left: PAD, right: PAD, ..Default::default() })
            .align_child(Start, Start)
            .child(Column::new(layers)),
        &id,
        move || {
            let mut tasks = Tasks::write();

            tasks.opened = if tasks.opened == key { String::new() } else { key.clone() };
        },
    )
}

/// One process of a program that was opened up.
fn part(c: &Scheme, process: &Process, width: f32, cores: f32) -> Rectangle {
    const PID: f32 = 72.0;

    let id = format!("process part {}", process.pid);
    let pid = process.pid;

    let number = |value: String| {
        Rectangle::new().width(NUMBER).height(PART).align_child(End, Center).child(text(value, SMALL, c.on_surface_variant))
    };

    let finish = Rectangle::new()
        .width(28.0)
        .height(28.0)
        .radius(ui::squeezed(&id, 14.0, 8.0))
        .fill(lit(&id, alpha(c.on_surface, 0.0), c.on_surface))
        .align_child(Center, Center)
        .child(icon(icons::CLOSE, 16.0, c.on_surface_variant));

    let finish = ui::tap(finish, &id, move || end(pid, false));

    let said = if process.command.is_empty() { process.name.as_str() } else { process.command.as_str() };

    Rectangle::new().width(width).height(PART).align_child(Start, Center).child(
        Row::new(children![
            ui::space(INDENT, 1.0),
            Rectangle::new().width(PID).height(PART).align_child(Start, Center).child(text(pid.to_string(), SMALL, c.on_surface_variant)),
            Rectangle::new()
                .width(width - INDENT - PID - NUMBER * 2.0 - LAST)
                .height(PART)
                .align_child(Start, Center)
                .child(text(said, SMALL, c.on_surface).elide()),
            number(decimal(process.cpu / cores * 100.0)),
            number(size_text(process.memory as f64)),
            Rectangle::new().width(LAST).height(PART).align_child(Center, Center).child(finish),
        ])
        .align(Center),
    )
}

/// Asks a program to close, and ends all of it when it has been asked before.
fn close(key: &str, pids: &[u32], stubborn: bool) {
    // the oldest process is the one that owns the others
    let first = pids.iter().min().copied();

    for pid in pids {
        if stubborn || Some(*pid) == first {
            end(*pid, stubborn);
        }
    }

    Tasks::write().asked = Some((String::from(key), Instant::now()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_of_one_program_add_up() {
        let process = |pid, name: &str, program: &str, cpu, memory| Process {
            pid,
            name: String::from(name),
            program: String::from(program),
            command: String::new(),
            cpu,
            memory,
        };

        let groups = grouped(&[
            process(20, "Isolated Web Co", "web", 0.5, 10),
            process(9, "web", "web", 0.25, 5),
            process(3, "sh", "sh", 0.0, 1),
        ]);

        assert_eq!(groups.len(), 2);
        assert_eq!((groups[0].memory, groups[0].parts.len(), groups[0].cpu), (15, 2, 0.75));
    }
}
