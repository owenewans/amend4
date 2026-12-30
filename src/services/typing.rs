use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, FromRawFd};
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as Manager, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as Board,
};

const PLACES: [std::ops::RangeInclusive<u32>; 4] = [2..=13, 16..=27, 30..=41, 43..=53];
const TAB: u32 = 15;

const REST: Duration = Duration::from_millis(6);

struct Typist;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Typist {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Typist: ignore wl_seat::WlSeat);
delegate_noop!(Typist: Manager);
delegate_noop!(Typist: Board);

pub fn can_type(text: &str) -> bool {
    !text.chars().any(|letter| letter.is_control() && letter != '\t')
}

pub fn type_out(text: &str) -> io::Result<()> {
    if !can_type(text) {
        return Err(io::ErrorKind::InvalidInput.into());
    }

    let connection = Connection::connect_to_env().map_err(io::Error::other)?;

    let (globals, mut queue) = registry_queue_init::<Typist>(&connection).map_err(io::Error::other)?;
    let handle = queue.handle();

    let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ()).map_err(io::Error::other)?;
    let manager: Manager = globals.bind(&handle, 1..=1, ()).map_err(io::Error::other)?;

    let board = manager.create_virtual_keyboard(&seat, &handle, ());
    let begun = Instant::now();

    let mut send = |act: &dyn Fn(u32)| -> io::Result<()> {
        act(begun.elapsed().as_millis() as u32);

        queue.roundtrip(&mut Typist).map_err(io::Error::other)?;

        std::thread::sleep(REST);

        Ok(())
    };

    for (letters, keys) in runs(text) {
        let layout = layout(&letters);
        let file = in_memory(&layout)?;

        send(&|_| board.keymap(1, file.as_fd(), layout.len() as u32 + 1))?;
        send(&|_| board.modifiers(0, 0, 0, 0))?;

        for key in keys {
            send(&|time| board.key(time, key, 1))?;
            send(&|time| board.key(time, key, 0))?;
        }
    }

    send(&|_| board.destroy())
}

fn runs(text: &str) -> Vec<(Vec<char>, Vec<u32>)> {
    let places: Vec<u32> = PLACES.into_iter().flatten().collect();

    let mut runs: Vec<(Vec<char>, Vec<u32>)> = Vec::new();

    for letter in text.chars() {
        let full = runs.last().is_none_or(|(letters, _)| letter != '\t' && letters.len() == places.len() && !letters.contains(&letter));

        if full {
            runs.push(Default::default());
        }

        let Some((letters, keys)) = runs.last_mut() else {
            continue;
        };

        if letter == '\t' {
            keys.push(TAB);

            continue;
        }

        let index = letters.iter().position(|known| *known == letter).unwrap_or_else(|| {
            letters.push(letter);

            letters.len() - 1
        });

        keys.push(places[index]);
    }

    runs
}

fn layout(letters: &[char]) -> String {
    let (mut codes, mut symbols) = (String::new(), String::new());

    let places = PLACES.into_iter().flatten();

    let keys = letters.iter().zip(places).map(|(letter, place)| (place, format!("U{:04X}", u32::from(*letter))));

    for (place, symbol) in keys.chain([(TAB, String::from("Tab"))]) {
        let _ = write!(codes, "<K{place}> = {};", place + 8);
        let _ = write!(symbols, "key <K{place}> {{ [ {symbol} ] }};");
    }

    format!(
        "xkb_keymap {{\n\
         xkb_keycodes \"amend4\" {{ minimum = 8; maximum = 255; {codes} }};\n\
         xkb_types \"amend4\" {{ include \"complete\" }};\n\
         xkb_compatibility \"amend4\" {{ include \"complete\" }};\n\
         xkb_symbols \"amend4\" {{ {symbols} }};\n\
         }};\n"
    )
}

fn in_memory(text: &str) -> io::Result<File> {
    let number = unsafe { libc::memfd_create(c"amend4 keys".as_ptr(), libc::MFD_CLOEXEC) };

    if number < 0 {
        return Err(io::Error::last_os_error());
    }

    let mut file = unsafe { File::from_raw_fd(number) };

    file.write_all(text.as_bytes())?;
    file.write_all(&[0])?;

    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_gets_a_key() {
        let all = runs("aba\tж");

        assert_eq!(all, [(vec!['a', 'b', 'ж'], vec![2, 3, 2, TAB, 4])]);

        let layout = layout(&all[0].0);

        assert!(layout.contains("<K2> = 10;") && layout.contains("key <K4> { [ U0436 ] };") && layout.contains("key <K15> { [ Tab ] };"));
    }

    #[test]
    fn more_letters_than_keys_take_turns() {
        let text: String = ('!'..='~').collect();
        let all = runs(&text);

        assert_eq!(all.len(), 2);
        assert_eq!(all.iter().map(|(_, keys)| keys.len()).sum::<usize>(), text.len());
        assert_eq!(all.iter().flat_map(|(letters, _)| letters).collect::<String>(), text);
    }

    #[test]
    fn nothing_is_sent_by_accident() {
        assert!(can_type("me\tpässword 1"));
        assert!(!can_type("me\nrm -rf"));
        assert!(!can_type("\u{1b}"));
    }
}
