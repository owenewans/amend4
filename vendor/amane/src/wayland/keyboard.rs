use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use wayland_client::{
    Connection, Proxy, QueueHandle,
    protocol::{wl_keyboard::WlKeyboard, wl_surface::WlSurface},
};

use crate::input::{KeyPress, focus};
use crate::{Held, Key};

use super::WaylandState;

impl KeyboardHandler for WaylandState {
    // keys only say which keyboard they came from, so the focused window is kept here
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        surface: &WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.keyboard_focus = Some(surface.clone());
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        surface: &WlSurface,
        _: u32,
    ) {
        self.keyboard_focus = None;

        // keys stop arriving, so no text input can stay focused
        focus::leave(surface.id().protocol_id());

        self.request_frame_on(surface);
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        serial: u32,
        event: KeyEvent,
    ) {
        self.key_serial = serial;

        self.type_key(&event, false);
    }

    // for compositors that repeat keys themselves, the others leave it to the timer in seat.rs
    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.type_key(&event, true);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;

        let Some(surface) = self.keyboard_focus.clone() else {
            return;
        };

        let Some(on_held) = self
            .window(&surface)
            .and_then(|window| window.on_held.clone())
        else {
            return;
        };

        on_held(Held {
            shift: modifiers.shift,
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            logo: modifiers.logo,
            caps: modifiers.caps_lock,
        });

        self.request_frame_on(&surface);
    }
}

impl WaylandState {
    // a key that was pressed, or that is held down for longer
    pub fn type_key(&mut self, event: &KeyEvent, repeated: bool) {
        let Some(surface) = self.keyboard_focus.clone() else {
            return;
        };

        let press = to_press(event, self.modifiers);

        // what confirms, leaves or copies something happens once
        let once = matches!(press.key, Key::Enter | Key::Escape)
            || matches!(press.shortcut, Some('a' | 'c' | 'x'));

        if repeated && once {
            return;
        }

        // a focused text input takes the key before the window's on_key sees it
        if focus::send(press) {
            self.exchange_if_asked();

            self.request_frame_on(&surface);

            return;
        }

        // a window only goes on moving through what it shows, anything else is not meant twice
        let moves = matches!(
            press.key,
            Key::Up | Key::Down | Key::Left | Key::Right | Key::Tab | Key::BackTab
        );

        if repeated && !moves {
            return;
        }

        let Some(window) = self.window(&surface) else {
            return;
        };

        match (press.shortcut, &window.on_shortcut, &window.on_key) {
            (Some(letter), Some(on_shortcut), _) => on_shortcut(letter),
            (_, _, Some(on_key)) => on_key(press.key),
            _ => return,
        }

        // a service the handler changed wakes its own readers, this window redraws for the rest
        self.request_frame_on(&surface);
    }
}

fn to_press(event: &KeyEvent, held: Modifiers) -> KeyPress {
    let mut press = KeyPress {
        key: to_key(event),
        shift: held.shift,
        ctrl: held.ctrl,
        shortcut: None,
    };

    // the keys that were for this before ctrl with a letter was
    let older = match event.keysym {
        Keysym::Insert if held.shift => Some('v'),
        Keysym::Insert if held.ctrl => Some('c'),
        Keysym::Delete if held.shift => Some('x'),
        _ => None,
    };

    if older.is_some() {
        press.key = Key::Other;
        press.shortcut = older;

        return press;
    }

    let types = matches!(press.key, Key::Character(_) | Key::Space | Key::Other);

    // with one of these held a key is meant for something else than its letter
    if types && (held.ctrl || held.alt || held.logo) {
        press.key = Key::Other;

        if held.ctrl && !held.alt && !held.logo {
            press.shortcut = latin(event);
        }
    }

    press
}

/*
 * the letter of a shortcut: the one the layout has on the key, and where that is not
 * a latin one, as on a russian layout, the one that is printed there otherwise
 */
fn latin(event: &KeyEvent) -> Option<char> {
    if let Some(letter) = event
        .keysym
        .key_char()
        .map(|letter| letter.to_ascii_lowercase())
        && letter.is_ascii_alphabetic()
    {
        return Some(letter);
    }

    // the numbers linux gives the keys
    match event.raw_code {
        30 => Some('a'),
        45 => Some('x'),
        46 => Some('c'),
        47 => Some('v'),
        _ => None,
    }
}

fn to_key(event: &KeyEvent) -> Key {
    match event.keysym {
        Keysym::Return | Keysym::KP_Enter => Key::Enter,
        Keysym::Escape => Key::Escape,
        Keysym::Tab => Key::Tab,
        Keysym::ISO_Left_Tab => Key::BackTab,
        Keysym::BackSpace => Key::Backspace,
        Keysym::Delete | Keysym::KP_Delete => Key::Delete,
        Keysym::space => Key::Space,
        Keysym::Up | Keysym::KP_Up => Key::Up,
        Keysym::Down | Keysym::KP_Down => Key::Down,
        Keysym::Left | Keysym::KP_Left => Key::Left,
        Keysym::Right | Keysym::KP_Right => Key::Right,
        Keysym::Home | Keysym::KP_Home => Key::Home,
        Keysym::End | Keysym::KP_End => Key::End,
        _ => character(event),
    }
}

// the text a key types already has shift and the keyboard layout applied
fn character(event: &KeyEvent) -> Key {
    let Some(text) = &event.utf8 else {
        return Key::Other;
    };

    let mut letters = text.chars();

    // a key that types more than one character has no single letter to give
    let (Some(letter), None) = (letters.next(), letters.next()) else {
        return Key::Other;
    };

    // with ctrl held, keys type invisible control characters
    if letter.is_control() {
        return Key::Other;
    }

    Key::Character(letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(keysym: Keysym, raw_code: u32, utf8: Option<&str>) -> KeyEvent {
        KeyEvent {
            time: 0,
            raw_code,
            keysym,
            utf8: utf8.map(String::from),
        }
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn shortcuts_are_the_same_on_every_layout() {
        let latin = to_press(&event(Keysym::v, 47, Some("\u{16}")), ctrl());
        let russian = to_press(&event(Keysym::Cyrillic_em, 47, Some("м")), ctrl());
        let dvorak = to_press(&event(Keysym::v, 52, Some("\u{16}")), ctrl());

        for press in [latin, russian, dvorak] {
            assert_eq!((press.key, press.shortcut), (Key::Other, Some('v')));
        }

        let held = Modifiers {
            ctrl: true,
            logo: true,
            ..Modifiers::default()
        };

        assert_eq!(to_press(&event(Keysym::v, 47, None), held).shortcut, None);
    }

    #[test]
    fn letters_are_only_typed_on_their_own() {
        let plain = to_press(
            &event(Keysym::Cyrillic_em, 47, Some("м")),
            Modifiers::default(),
        );

        assert_eq!((plain.key, plain.shortcut), (Key::Character('м'), None));

        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };

        assert_eq!(
            to_press(&event(Keysym::f, 33, Some("f")), alt).key,
            Key::Other
        );

        // other keys keep their meaning
        assert_eq!(
            to_press(&event(Keysym::Left, 105, None), ctrl()).key,
            Key::Left
        );
    }

    #[test]
    fn the_older_keys_still_do_it() {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };

        assert_eq!(
            to_press(&event(Keysym::Insert, 110, None), shift).shortcut,
            Some('v')
        );
        assert_eq!(
            to_press(&event(Keysym::Insert, 110, None), ctrl()).shortcut,
            Some('c')
        );
        assert_eq!(
            to_press(&event(Keysym::Delete, 111, None), shift).shortcut,
            Some('x')
        );
        assert_eq!(
            to_press(&event(Keysym::Delete, 111, None), Modifiers::default()).key,
            Key::Delete
        );
    }
}
