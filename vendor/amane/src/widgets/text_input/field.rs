use std::ops::Range;

use crate::Key;
use crate::input::KeyPress;

// more than anybody types, and still quick to draw
const MOST_LETTERS: usize = 100_000;

// what a text input holds: its text, where the cursor sits in it, and what is selected
#[derive(Clone, Default)]
pub struct Field {
    pub text: String,

    // counts letters, not bytes
    pub cursor: usize,

    // the other end of the selection, the cursor is one of its ends
    pub anchor: Option<usize>,

    // how far the text has gone to the left, so the cursor stays in sight
    pub scroll: f32,
}

// what is left to do after a key
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outcome {
    // moving the cursor alone does not count
    pub changed: bool,

    pub copied: Option<String>,

    pub paste: bool,
}

impl Field {
    pub fn new(text: &str) -> Self {
        Self {
            text: String::from(text),
            cursor: text.chars().count(),
            ..Self::default()
        }
    }

    // a secret is never copied, and does not show where its words end
    pub fn apply(&mut self, press: KeyPress, secret: bool) -> Outcome {
        if let Some(letter) = press.shortcut {
            return self.shortcut(letter, secret);
        }

        let step = if secret { usize::MAX } else { 0 };

        let changed = match press.key {
            Key::Character(letter) => self.insert(&letter.to_string()),
            Key::Space => self.insert(" "),

            Key::Backspace if self.selected().is_some() => self.erase_selected(),
            Key::Delete if self.selected().is_some() => self.erase_selected(),

            Key::Backspace => {
                let from = if press.ctrl { self.word_before().saturating_sub(step) } else { self.cursor.saturating_sub(1) };

                self.erase(from..self.cursor)
            }

            Key::Delete => {
                let to = if press.ctrl { self.word_after().saturating_add(step) } else { self.cursor + 1 };

                self.erase(self.cursor..to)
            }

            Key::Left | Key::Right | Key::Home | Key::End => {
                let to = self.destination(press, step);

                self.go(to, press.shift);

                false
            }

            _ => false,
        };

        Outcome {
            changed,
            ..Outcome::default()
        }
    }

    fn shortcut(&mut self, letter: char, secret: bool) -> Outcome {
        let copied = || (!secret).then(|| self.selected_text()).flatten();

        match letter {
            'a' => {
                self.select(0..self.length());

                Outcome::default()
            }

            'c' => Outcome {
                copied: copied(),
                ..Outcome::default()
            },

            'x' => {
                let copied = copied();

                Outcome {
                    changed: copied.is_some() && self.erase_selected(),
                    copied,
                    paste: false,
                }
            }

            'v' => Outcome {
                paste: true,
                ..Outcome::default()
            },

            _ => Outcome::default(),
        }
    }

    fn destination(&self, press: KeyPress, step: usize) -> usize {
        // without shift the arrows leave the selection at the side they point to
        let left_of = self.selected().filter(|_| !press.shift && !press.ctrl);

        match (press.key, left_of) {
            (Key::Left, Some(selected)) => selected.start,
            (Key::Right, Some(selected)) => selected.end,

            (Key::Left, None) if press.ctrl => self.word_before().saturating_sub(step),
            (Key::Right, None) if press.ctrl => self.word_after().saturating_add(step),

            (Key::Left, None) => self.cursor.saturating_sub(1),
            (Key::Right, None) => self.cursor + 1,

            (Key::Home, _) => 0,

            _ => self.length(),
        }
    }

    // puts the text in place of what is selected; a line break has no room in one line
    pub fn insert(&mut self, text: &str) -> bool {
        let clean: String = text
            .trim_end_matches(['\n', '\r'])
            .chars()
            .map(|letter| if matches!(letter, '\n' | '\r' | '\t') { ' ' } else { letter })
            .filter(|letter| !letter.is_control())
            .take(MOST_LETTERS.saturating_sub(self.length()))
            .collect();

        if clean.is_empty() {
            return false;
        }

        self.erase_selected();

        self.text.insert_str(self.byte_index(self.cursor), &clean);
        self.cursor += clean.chars().count();

        true
    }

    // the letters that are selected, none when both ends are at the same place
    pub fn selected(&self) -> Option<Range<usize>> {
        let anchor = self.anchor?.min(self.length());

        let range = anchor.min(self.cursor)..anchor.max(self.cursor);

        (!range.is_empty()).then_some(range)
    }

    pub fn selected_text(&self) -> Option<String> {
        let range = self.selected()?;

        Some(String::from(&self.text[self.byte_index(range.start)..self.byte_index(range.end)]))
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.anchor = Some(range.start.min(self.length()));
        self.cursor = range.end.min(self.length());
    }

    // moves the cursor, and takes the end of the selection along
    pub fn go(&mut self, to: usize, selecting: bool) {
        if !selecting {
            self.anchor = None;
        } else if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }

        self.cursor = to.min(self.length());
    }

    // the word around a letter, or what is between two words
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let letters: Vec<char> = self.text.chars().collect();

        let Some(last) = letters.len().checked_sub(1) else {
            return 0..0;
        };

        let at = at.min(last);
        let kind = is_word(letters[at]);

        let start = letters[..at].iter().rposition(|letter| is_word(*letter) != kind).map_or(0, |found| found + 1);
        let end = letters[at..].iter().position(|letter| is_word(*letter) != kind).map_or(letters.len(), |found| at + found);

        start..end
    }

    fn word_before(&self) -> usize {
        let letters: Vec<char> = self.text.chars().take(self.cursor).collect();

        let Some(end) = letters.iter().rposition(|letter| is_word(*letter)) else {
            return 0;
        };

        letters[..end].iter().rposition(|letter| !is_word(*letter)).map_or(0, |found| found + 1)
    }

    fn word_after(&self) -> usize {
        let letters: Vec<char> = self.text.chars().skip(self.cursor).collect();

        let Some(start) = letters.iter().position(|letter| is_word(*letter)) else {
            return self.length();
        };

        let end = letters[start..].iter().position(|letter| !is_word(*letter)).map_or(letters.len(), |found| start + found);

        self.cursor + end
    }

    fn erase_selected(&mut self) -> bool {
        let Some(range) = self.selected() else {
            self.anchor = None;

            return false;
        };

        self.erase(range)
    }

    fn erase(&mut self, range: Range<usize>) -> bool {
        let (start, end) = (range.start, range.end.min(self.length()));

        self.anchor = None;

        if start >= end {
            return false;
        }

        let bytes = self.byte_index(start)..self.byte_index(end);

        self.text.replace_range(bytes, "");
        self.cursor = start;

        true
    }

    pub fn length(&self) -> usize {
        self.text.chars().count()
    }

    // a String is indexed by bytes, and one letter can take several
    fn byte_index(&self, letter: usize) -> usize {
        match self.text.char_indices().nth(letter) {
            Some((index, _)) => index,
            None => self.text.len(),
        }
    }
}

fn is_word(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(field: &mut Field, key: Key) -> bool {
        field.apply(key.into(), false).changed
    }

    fn with(key: Key, shift: bool, ctrl: bool) -> KeyPress {
        KeyPress {
            shift,
            ctrl,
            ..key.into()
        }
    }

    fn shortcut(letter: char) -> KeyPress {
        KeyPress {
            ctrl: true,
            shortcut: Some(letter),
            ..Key::Other.into()
        }
    }

    #[test]
    fn edits_by_letter_not_by_byte() {
        let mut field = Field::default();

        for letter in "héllo".chars() {
            press(&mut field, Key::Character(letter));
        }

        for _ in 0..3 {
            press(&mut field, Key::Left);
        }

        // the cursor sits after "hé", two letters but three bytes
        assert!(press(&mut field, Key::Backspace));
        assert_eq!(field.text, "hllo");

        assert!(press(&mut field, Key::Delete));
        assert_eq!(field.text, "hlo");

        assert!(!press(&mut field, Key::Home));
        assert!(!press(&mut field, Key::Backspace));

        press(&mut field, Key::End);
        press(&mut field, Key::Space);

        assert!(!press(&mut field, Key::Delete));
        assert_eq!(field.text, "hlo ");
        assert_eq!(field.cursor, 4);
    }

    #[test]
    fn whole_words_go_at_once() {
        let mut field = Field::new("один два, three");

        field.apply(with(Key::Backspace, false, true), false);
        assert_eq!(field.text, "один два, ");

        field.apply(with(Key::Left, false, true), false);
        assert_eq!(field.cursor, 5);

        field.apply(with(Key::Delete, false, true), false);
        assert_eq!(field.text, "один , ");

        assert_eq!(Field::new("a_b cd").word_at(1), 0..3);
        assert_eq!(Field::new("a_b cd").word_at(9), 4..6);
        assert_eq!(Field::default().word_at(3), 0..0);
    }

    #[test]
    fn what_is_selected_is_replaced_copied_and_left() {
        let mut field = Field::new("привет мир");

        for _ in 0..3 {
            field.apply(with(Key::Left, true, false), false);
        }

        assert_eq!(field.selected(), Some(7..10));
        assert_eq!(field.apply(shortcut('c'), false).copied.as_deref(), Some("мир"));

        // an arrow only leaves the selection
        press(&mut field, Key::Left);
        assert_eq!((field.cursor, field.selected()), (7, None));

        field.select(7..10);

        assert!(field.insert("all\n"));
        assert_eq!((field.text.as_str(), field.cursor), ("привет all", 10));

        let cut = {
            field.apply(shortcut('a'), false);
            field.apply(shortcut('x'), false)
        };

        assert!(cut.changed);
        assert_eq!(cut.copied.as_deref(), Some("привет all"));
        assert_eq!((field.text.as_str(), field.cursor), ("", 0));

        // nothing is selected any more, so nothing can be copied
        assert_eq!(field.apply(shortcut('c'), false), Outcome::default());
        assert!(field.apply(shortcut('v'), false).paste);
    }

    #[test]
    fn a_secret_stays_one() {
        let mut field = Field::new("two words");

        field.apply(shortcut('a'), true);

        assert_eq!(field.apply(shortcut('c'), true), Outcome::default());
        assert_eq!(field.apply(shortcut('x'), true), Outcome::default());

        press(&mut field, Key::End);
        field.apply(with(Key::Backspace, false, true), true);

        assert_eq!(field.text, "");
    }

    #[test]
    fn pasted_lines_become_one() {
        let mut field = Field::default();

        assert!(field.insert("a\r\nb\tc\u{7}\n\n"));
        assert_eq!(field.text, "a  b c");
        assert!(!field.insert("\n"));

        field.insert(&"x".repeat(MOST_LETTERS * 2));
        assert_eq!(field.length(), MOST_LETTERS);
    }
}
