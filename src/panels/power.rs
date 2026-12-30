//! Ending the session, or only the shell. The arrow keys and Enter work as well.

use std::time::Duration;

use amane::{Center, Column, Key, Rectangle, Row, Service, children};

use crate::i18n::t;
use crate::restart;
use crate::services::held::shared;
use crate::services::password;
use crate::services::session::{Power, power};
use crate::services::windows::log_out;
use crate::state::Panels;
use crate::theme::{Scheme, mix};
use crate::ui::motion::{QUICK, glide, spring};
use crate::ui::{self, BODY, Items, icon, icons, joined, line_icon, lit, squeezed, strong, tap};

#[derive(Default)]
pub struct Chosen {
    index: usize,
}

shared!(Chosen);

impl Service for Chosen {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

struct Choice {
    symbol: &'static str,
    name: (&'static str, &'static str),
    act: fn(),
}

const CHOICES: [Choice; 6] = [
    Choice { symbol: icons::LOCK, name: ("Lock", "Блокировка"), act: password::lock },
    Choice {
        symbol: icons::BEDTIME,
        name: ("Sleep", "Сон"),
        act: || {
            std::thread::spawn(|| {
                if password::lock_now(false) {
                    // the lock screen has to be there before the picture freezes
                    std::thread::sleep(Duration::from_secs(1));
                }

                power(Power::Sleep);
            });
        },
    },
    Choice { symbol: icons::REFRESH, name: ("Restart shell", "Оболочка"), act: restart::again },
    Choice { symbol: icons::LOGOUT, name: ("Log out", "Выход"), act: log_out },
    Choice { symbol: icons::RESTART_ALT, name: ("Restart", "Перезапуск"), act: || power(Power::Restart) },
    Choice {
        symbol: icons::POWER_SETTINGS_NEW,
        name: ("Shut down", "Выключение"),
        act: || power(Power::Off),
    },
];

pub fn reset() {
    Chosen::write().index = 0;
}

fn run(index: usize) {
    Panels::close();

    (CHOICES[index].act)();
}

pub fn key(key: Key) {
    let index = Chosen::read().index;

    let count = CHOICES.len();

    match key {
        Key::Right | Key::Tab | Key::Down => Chosen::write().index = (index + 1) % count,
        Key::Left | Key::Up | Key::BackTab => Chosen::write().index = (index + count - 1) % count,
        Key::Enter | Key::Space => run(index),
        _ => {}
    }
}

pub fn view(c: &Scheme) -> Rectangle {
    const TILE: f32 = 124.0;
    const WIDE: f32 = 160.0;
    const TALL: f32 = 124.0;
    const ROUND: f32 = 34.0;
    const GAP: f32 = ui::ROW_GAP;

    let padding = super::inset();
    let chosen = Chosen::read().index;

    let count = CHOICES.len();
    let inside = TILE * (count - 1) as f32 + WIDE + GAP * (count - 1) as f32;

    let mut row: Items = Vec::new();

    for (index, choice) in CHOICES.iter().enumerate() {
        let id = format!("power {index}");

        let target = if index == chosen { 1.0 } else { 0.0 };

        let amount = glide(format!("{id} fill"), target, QUICK);
        let grown = spring(format!("{id} shape"), target);

        // ending things looks different from pausing them
        let (fill, on_fill) = if index < 3 { (c.primary, c.on_primary) } else { (c.error, c.on_error) };

        let fill = mix(c.surface_container_highest, fill, amount);
        let ink = mix(c.on_surface, on_fill, amount);

        let symbol = if index == chosen { icon(choice.symbol, 36.0, ink) } else { line_icon(choice.symbol, 36.0, ink) };

        // the chosen one rounds up on all sides
        let round = |rest: f32| squeezed(&id, rest + (ROUND - rest) * grown, 8.0);

        let (outer, inner) = (round(ui::corner()), round(ui::INNER));

        let tile = Rectangle::new()
            .width(TILE + (WIDE - TILE) * grown)
            .height(TALL)
            .fill(lit(&id, fill, ink))
            .align_child(Center, Center)
            .child(
                Column::new(children![symbol, strong(t(choice.name.0, choice.name.1), BODY, ink)]).gap(10.0).align(Center),
            );

        row.push(Box::new(tap(joined(tile, (index == 0, index + 1 == count), outer, inner), &id, move || run(index))));
    }

    ui::sheet(c, inside + padding * 2.0, TALL + padding * 2.0, padding)
        .child(ui::fill_width(TALL).align_child(Center, Center).child(Row::new(row).gap(GAP)))
}
