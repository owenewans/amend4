use std::cell::{Cell, RefCell};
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
    window: u32,
    on_typed: TypedHandler,
}

thread_local! {
    // the window whose widgets are being gathered
    static DRAWN: Cell<u32> = const { Cell::new(0) };

    // only one text input takes keys at a time
    static FOCUS: RefCell<Option<Focus>> = const { RefCell::new(None) };

    static ASKED: RefCell<Option<Exchange>> = const { RefCell::new(None) };
}

pub fn draw(window: u32) {
    DRAWN.set(window);
}

pub fn drawn() -> u32 {
    DRAWN.get()
}

pub fn set(id: &'static str, window: u32, on_typed: TypedHandler) {
    FOCUS.set(Some(Focus {
        id,
        window,
        on_typed,
    }));
}

// the same input was drawn again and brings new handlers
pub fn renew(id: &'static str, on_typed: TypedHandler) {
    FOCUS.with_borrow_mut(|focus| {
        if let Some(focus) = focus.as_mut().filter(|focus| focus.id == id) {
            focus.on_typed = on_typed;
        }
    });
}

// a window that lost the keyboard takes its own input along, and not one in another window
pub fn leave(window: u32) {
    if FOCUS.with_borrow(|focus| matches!(focus, Some(focus) if focus.window == window)) {
        clear();
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: u32 = 1;
    const NEW: u32 = 2;

    fn nothing() -> TypedHandler {
        Rc::new(|_| true)
    }

    #[test]
    fn a_new_window_keeps_the_focus_it_took_from_the_old_one() {
        set("field", OLD, nothing());
        set("search", NEW, nothing());
        leave(OLD);

        assert!(has("search"));
    }

    #[test]
    fn a_window_that_is_left_loses_the_focus() {
        set("search", NEW, nothing());
        renew("search", nothing());
        leave(NEW);

        assert!(!has("search"));

        renew("search", nothing());

        assert!(!has("search"));
    }
}
