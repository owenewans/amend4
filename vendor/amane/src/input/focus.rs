use std::cell::RefCell;
use std::rc::Rc;

use crate::Key;

use super::KeyPress;

// what a text input can be given: a key, or what was in the clipboard once that has arrived
#[derive(Debug, Clone, PartialEq)]
pub enum Typed {
    Press(KeyPress),
    Paste(String),
}

// returns whether the text input had a use for it
pub type TypedHandler = Rc<dyn Fn(Typed) -> bool>;

// what a text input wants from the clipboard, which only the wayland side can reach
#[derive(Debug, Clone, PartialEq)]
pub enum Exchange {
    Copy(String),

    // the text comes back to the input with this name
    Paste(&'static str),
}

// the text input that typed keys go to, and what it does with them
struct Focus {
    id: &'static str,
    on_typed: TypedHandler,
}

thread_local! {
    // only one text input takes keys at a time
    static FOCUS: RefCell<Option<Focus>> = const { RefCell::new(None) };

    static ASKED: RefCell<Option<Exchange>> = const { RefCell::new(None) };
}

pub fn set(id: &'static str, on_typed: TypedHandler) {
    FOCUS.set(Some(Focus { id, on_typed }));
}

pub fn clear() {
    FOCUS.set(None);
}

pub fn has(id: &'static str) -> bool {
    FOCUS.with_borrow(|focus| matches!(focus, Some(focus) if focus.id == id))
}

pub fn ask(exchange: Exchange) {
    ASKED.set(Some(exchange));
}

// taken after every key, by the side that talks to the compositor
pub fn take_asked() -> Option<Exchange> {
    ASKED.take()
}

// returns whether a text input took the key
pub fn send(press: KeyPress) -> bool {
    // a text input has no use for these, so they go on to the window's on_key
    if matches!(press.key, Key::Up | Key::Down | Key::Tab | Key::BackTab) {
        return false;
    }

    if press.key == Key::Other && press.shortcut.is_none() {
        return false;
    }

    // copied out first, so the handler is free to change the focus itself
    let on_typed = FOCUS.with_borrow(|focus| focus.as_ref().map(|focus| focus.on_typed.clone()));

    let Some(on_typed) = on_typed else {
        return false;
    };

    on_typed(Typed::Press(press))
}

// the focus may have gone elsewhere while the text was on its way
pub fn paste(id: &'static str, text: String) -> bool {
    let on_typed = FOCUS.with_borrow(|focus| {
        focus
            .as_ref()
            .filter(|focus| focus.id == id)
            .map(|focus| focus.on_typed.clone())
    });

    let Some(on_typed) = on_typed else {
        return false;
    };

    on_typed(Typed::Paste(text))
}
