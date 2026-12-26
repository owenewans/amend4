//! The task manager: what is running, and how busy the machine is.

use std::cmp::Ordering;
use std::time::{Duration, Instant};

use amane::{
    Center, Column, End, Key, Padding, Parent, Rectangle, Row, ScrollArea, Service, Start, TextInput, Widget, Window,
    children, close_window, open_window, window_size,
};

use crate::i18n::t;
use crate::panels::resources::{charts, charts_height};
use crate::services::processes::{Process, Processes, end, keep_watching};
use crate::services::stats::{Stats, size_text};
use crate::theme::{Scheme, Theme};
use crate::ui::{self, BODY, Items, Look, SMALL, icons, meter, segmented, strong, text};

const NAME: &str = "tasks";

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Programs,
    Load,
}

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Processor,
    Memory,
    Name,
}

pub struct Tasks {
    page: Page,
    order: Order,
    query: String,
    selected: Option<u32>,
    /// A program that was asked to close, and when, so it can be ended for good if it does not.
    asked: Option<(u32, Instant)>,
}

impl Service for Tasks {
    fn new() -> Self {
        Self { page: Page::Programs, order: Order::Processor, query: String::new(), selected: None, asked: None }
    }

    fn listen() {}
}

pub fn open() {
    TextInput::set_text("tasks search", "");

    Tasks::write().query.clear();

    open_window(NAME, view);
}

pub fn view() -> Window {
    keep_watching();

    let c = Theme::colors();
    let page = Tasks::read().page;

    let (width, height) = match window_size() {
        (width, height) if width > 1.0 => (width, height),
        _ => (860.0, 620.0),
    };

    // on a wide window a name would end up too far from its numbers
    let inside = (width - 48.0).min(1000.0);

    let tabs = segmented(
        &c,
        "tasks page",
        &[
            (Page::Programs, String::from(t("Programs", "Программы"))),
            (Page::Load, String::from(t("Load", "Нагрузка"))),
        ],
        page,
        |page| Tasks::write().page = page,
    );

    let body: Rectangle = match page {
        Page::Programs => programs(&c, inside, height - 40.0 - 16.0 - 48.0),
        Page::Load => load(&c, inside, height - 40.0 - 16.0 - 48.0),
    };

    let search: Box<dyn Widget> = if page == Page::Programs {
        Box::new(ui::field(
            &c,
            Some(icons::SEARCH),
            260.0,
            40.0,
            TextInput::new("tasks search")
                .placeholder(t("Search", "Поиск"))
                .on_change(|query| Tasks::write().query = query.to_lowercase()),
        ))
    } else {
        Box::new(ui::space(1.0, 40.0))
    };

    Window::new()
        .title(t("Task manager", "Диспетчер задач"))
        .size(860.0, 620.0)
        .resizable(true)
        .on_key(|key| {
            if key == Key::Escape {
                close_window(NAME);
            }
        })
        .child(
            Rectangle::new().width(Parent).height(Parent).fill(c.surface).padding(24.0).align_child(Center, Start).child(
                Rectangle::new().width(inside).height(Parent).child(
                    Column::new(vec![Box::new(ui::spread(tabs, Row::new(vec![search]))), Box::new(body)]).gap(16.0).width(Parent),
                ),
            ),
        )
}

/// A share with one digit after the point, or the comma.
fn decimal(share: f32) -> String {
    let share = format!("{share:.1}%");

    if crate::i18n::russian() { share.replace('.', ",") } else { share }
}

/// Programs with several processes count as one, like a browser and its tabs.
fn grouped(list: &[Process]) -> Vec<(Process, usize)> {
    let mut groups: Vec<(Process, usize)> = Vec::new();

    for process in list {
        match groups.iter_mut().find(|(known, _)| known.name == process.name) {
            Some((known, count)) => {
                known.cpu += process.cpu;
                known.memory += process.memory;
                // the oldest process is the one that owns the others
                known.pid = known.pid.min(process.pid);

                *count += 1;
            }
            None => groups.push((process.clone(), 1)),
        }
    }

    groups
}

fn programs(c: &Scheme, width: f32, height: f32) -> Rectangle {
    let tasks = Tasks::read();
    let processes = Processes::read();
    let stats = Stats::read();

    let cores = stats.cores.len().max(1) as f32;

    let mut groups = grouped(&processes.list);

    if !tasks.query.is_empty() {
        groups.retain(|(process, _)| {
            process.name.to_lowercase().contains(&tasks.query) || process.command.to_lowercase().contains(&tasks.query)
        });
    }

    groups.sort_by(|(first, _), (second, _)| {
        let order = match tasks.order {
            Order::Processor => second.cpu.partial_cmp(&first.cpu).unwrap_or(Ordering::Equal),
            Order::Memory => second.memory.cmp(&first.memory),
            Order::Name => Ordering::Equal,
        };

        order.then_with(|| first.name.to_lowercase().cmp(&second.name.to_lowercase()))
    });

    const NUMBER: f32 = 130.0;

    let column = |order: Order, label: &str, size: Option<f32>| {
        let id = format!("tasks order {label}");

        let chosen = tasks.order == order;

        let label = strong(label, SMALL, if chosen { c.primary } else { c.on_surface_variant });

        // the arrow says which column the list is sorted by
        let label: Box<dyn Widget> = if chosen {
            Box::new(Row::new(children![label, ui::icon(icons::ARROW_DOWNWARD, 16.0, c.primary)]).gap(2.0).align(Center))
        } else {
            Box::new(label)
        };

        let cell = match size {
            Some(size) => Rectangle::new().width(size).height(36.0).align_child(End, Center),
            None => ui::fill_width(36.0).align_child(Start, Center),
        };

        ui::tap(cell.child(Row::new(vec![label])), &id, move || Tasks::write().order = order)
    };

    let header = Row::new(children![
        ui::space(14.0, 1.0),
        column(Order::Name, t("Name", "Название"), None),
        column(Order::Processor, t("Processor", "Процессор"), Some(NUMBER)),
        column(Order::Memory, t("Memory", "Память"), Some(NUMBER)),
        ui::space(14.0, 1.0),
    ])
    .width(Parent);

    let mut rows: Items = Vec::new();

    let selected = tasks.selected.and_then(|pid| groups.iter().find(|(process, _)| process.pid == pid));

    for (process, count) in groups.iter().take(200) {
        let pid = process.pid;

        let share = process.cpu / cores * 100.0;

        let number = |text: String, strong: bool| {
            Rectangle::new().width(NUMBER).height(24.0).align_child(End, Center).child(ui::text(
                text,
                BODY,
                if strong { c.on_surface } else { c.on_surface_variant },
            ))
        };

        let name = if *count > 1 { format!("{} ({count})", process.name) } else { process.name.clone() };

        let row = Row::new(children![
            ui::fill_width(24.0).align_child(Start, Center).child(text(name, BODY, c.on_surface).elide()),
            number(decimal(share), share > 5.0),
            number(size_text(process.memory as f64), process.memory > 1 << 30),
        ])
        .width(Parent);

        rows.push(Box::new(ui::list_row(c, &format!("process {pid}"), tasks.selected == Some(pid), 42.0, row, move |_| {
            let mut tasks = Tasks::write();

            tasks.selected = if tasks.selected == Some(pid) { None } else { Some(pid) };
        })));
    }

    let footer: Option<Rectangle> = selected.map(|(process, _)| {
            let pid = process.pid;
            let name = process.name.clone();

            // a program that ignored the first request can be ended without asking
            let stubborn = tasks.asked.is_some_and(|(asked, at)| asked == pid && at.elapsed() > Duration::from_secs(2));

            let label = if stubborn { t("End without saving", "Завершить без сохранения") } else { t("End task", "Завершить") };

            let finish = ui::button(c, "tasks end", None, label, Look::Filled, move || {
                for process in Processes::read().list.iter().filter(|process| process.name == name) {
                    if stubborn || process.pid == pid {
                        end(process.pid, stubborn);
                    }
                }

                Tasks::write().asked = Some((pid, Instant::now()));
            });

            ui::fill_width(ui::BUTTON).child(ui::spread(
                Rectangle::new()
                    .width(width - ui::width_of(&finish) - 20.0)
                    .height(ui::BUTTON)
                    .align_child(Start, Center)
                    .child(text(process.command.as_str(), SMALL, c.on_surface_variant).elide()),
                finish,
            ))
    });

    // the card ends with its last row, and gives way to the button when a program is chosen
    let most = height - if footer.is_some() { ui::BUTTON + 12.0 } else { 0.0 };

    let table = if rows.is_empty() { 240.0 } else { 6.0 + 36.0 + rows.len() as f32 * 42.0 + 8.0 }.min(most);

    let list: Box<dyn Widget> = if rows.is_empty() {
        Box::new(ui::empty(c, icons::SEARCH, t("Nothing found", "Ничего не найдено"), ""))
    } else {
        Box::new(ScrollArea::new("processes", Column::new(rows).width(Parent)))
    };

    let table = Rectangle::new()
        .width(width)
        .height(table)
        .radius(24.0)
        .fill(ui::surface::inner(c.surface_container))
        .clip()
        .padding(Padding { top: 6.0, right: 8.0, bottom: 0.0, left: 8.0 })
        .child(
            Column::new(vec![
                Box::new(header),
                Box::new(
                    Rectangle::new()
                        .width(Parent)
                        .height(table - 6.0 - 36.0)
                        .child(Column::new(vec![list]).width(Parent).height(Parent)),
                ),
            ])
            .width(Parent),
        );

    let mut parts: Items = vec![Box::new(table)];

    if let Some(footer) = footer {
        parts.push(Box::new(footer));
    }

    Rectangle::new().width(width).height(height).child(Column::new(parts).gap(12.0).width(Parent))
}

fn load(c: &Scheme, width: f32, height: f32) -> Rectangle {
    const PADDING: f32 = 16.0;
    const CORE: f32 = 28.0;
    const GAP: f32 = 24.0;

    let stats = Stats::read();

    let columns = if width > 700.0 { 4 } else { 2 };

    let inside = width - PADDING * 2.0;
    let column_width = ((inside - GAP * (columns - 1) as f32) / columns as f32).floor();

    let mut rows: Items = Vec::new();

    for (row_index, chunk) in stats.cores.chunks(columns).enumerate() {
        let mut row: Items = Vec::new();

        for (index, load) in chunk.iter().enumerate() {
            let number = row_index * columns + index + 1;

            let load_text = text(format!("{:.0}%", load * 100.0), SMALL, c.on_surface);

            row.push(Box::new(
                Row::new(children![
                    Rectangle::new().width(24.0).height(CORE).align_child(Start, Center).child(text(
                        number.to_string(),
                        SMALL,
                        c.on_surface_variant
                    )),
                    meter(*load, column_width - 24.0 - 40.0, 6.0, c.primary, c.surface_container_highest),
                    Rectangle::new().width(40.0).height(CORE).align_child(End, Center).child(load_text),
                ])
                .align(Center),
            ));
        }

        rows.push(Box::new(Row::new(row).gap(GAP)));
    }

    let cores = PADDING * 2.0 + 20.0 + 8.0 + rows.len() as f32 * CORE;

    // the charts share what the cores leave
    let graph = ((height - cores - 8.0 - charts_height(0.0)) / 3.0).max(48.0);

    let title = format!("{}: {}", t("Threads", "Потоки"), stats.cores.len());

    let cores = ui::group(c, width, cores, PADDING).child(
        Column::new(children![
            ui::fill_width(20.0).child(strong(title, BODY, c.on_surface)),
            Column::new(rows),
        ])
        .gap(8.0),
    );

    Rectangle::new().width(width).height(height).child(ScrollArea::new(
        "load",
        Column::new(children![charts(c, width, graph), cores]).gap(8.0).width(Parent),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_of_one_program_add_up() {
        let process = |pid, name: &str, cpu, memory| Process {
            pid,
            name: String::from(name),
            command: String::new(),
            cpu,
            memory,
        };

        let groups = grouped(&[process(20, "web", 0.5, 10), process(9, "web", 0.25, 5), process(3, "sh", 0.0, 1)]);

        assert_eq!(groups.len(), 2);
        assert_eq!((groups[0].0.pid, groups[0].0.memory, groups[0].1), (9, 15, 2));
    }
}
