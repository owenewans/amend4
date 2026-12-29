use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::field::Field;

// two presses closer together than this are a double click
const DOUBLE: Duration = Duration::from_millis(400);

#[derive(Clone, Copy)]
struct Press {
    id: &'static str,
    at: usize,
    when: Instant,
    count: u8,
}

thread_local! {
    // what each text input holds, kept apart from the widgets that are rebuilt each redraw
    static FIELDS: RefCell<HashMap<&'static str, Field>> = RefCell::new(HashMap::new());

    static LAST_PRESS: Cell<Option<Press>> = const { Cell::new(None) };
}

pub fn get(id: &'static str) -> Field {
    FIELDS.with_borrow(|fields| fields.get(id).cloned().unwrap_or_default())
}

pub fn set(id: &'static str, field: Field) {
    FIELDS.with_borrow_mut(|fields| {
        fields.insert(id, field);
    });
}

pub fn change<T>(id: &'static str, change: impl FnOnce(&mut Field) -> T) -> T {
    FIELDS.with_borrow_mut(|fields| change(fields.entry(id).or_default()))
}

// how often the pointer has been pressed at this letter in a row, from 1 to 3
pub fn count_press(id: &'static str, at: usize) -> u8 {
    let before = LAST_PRESS.get();

    let count = match before {
        Some(press) if press.id == id && press.at.abs_diff(at) <= 1 && press.when.elapsed() < DOUBLE => press.count % 3 + 1,
        _ => 1,
    };

    LAST_PRESS.set(Some(Press {
        id,
        at,
        when: Instant::now(),
        count,
    }));

    count
}
