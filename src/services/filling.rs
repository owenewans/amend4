use std::sync::Arc;
use std::time::Duration;

use amane::{Animation, Service};

use super::held::shared;
use super::notify::Note;
use super::typing;
use super::vaults::{self, Entry, Trouble};
use super::windows::{Window, Windows, are_listed};
use crate::config::Source;
use crate::i18n::t;
use crate::state::Panels;
use crate::ui::{icons, motion};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum What {
    #[default]
    Both,
    Name,
    Password,
}

#[derive(Default)]
pub struct Pick {
    pub entries: Vec<Arc<Entry>>,
    pub window: Option<Window>,
    pub source: Source,
    pub busy: bool,
    pub aside: bool,
    pub trouble: Option<Trouble>,
    pub query: String,
    pub chosen: usize,
}

impl Pick {
    pub fn found(&self) -> Vec<Arc<Entry>> {
        let title = self.window.as_ref().map(|window| format!("{} {}", window.title, window.app).to_lowercase()).unwrap_or_default();

        let query = self.query.to_lowercase();

        let mut found: Vec<Arc<Entry>> = self.entries.iter().filter(|entry| fits(entry, &query)).cloned().collect();

        found.sort_by_key(|entry| !belongs(entry, &title));

        found
    }
}

fn fits(entry: &Entry, query: &str) -> bool {
    let words = format!("{} {} {}", entry.title, entry.user, entry.address).to_lowercase();

    query.split_whitespace().all(|word| words.contains(word))
}

fn belongs(entry: &Entry, window: &str) -> bool {
    let name = entry.title.trim().to_lowercase();

    [name.as_str(), site(&entry.address.to_lowercase())].iter().any(|word| word.chars().count() > 2 && window.contains(word))
}

fn site(address: &str) -> &str {
    let host = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = host.split(['/', ':', '?', '#']).next().unwrap_or_default();

    host.rsplit('.').nth(1).unwrap_or(host)
}

pub struct Filling {
    pub pick: Option<Pick>,
    pub what: What,
    pub turn: u64,
    shown: Animation,
}

shared!(Filling);

impl Service for Filling {
    fn new() -> Self {
        Self { pick: None, what: What::default(), turn: 0, shown: motion::animation(0) }
    }

    fn listen() {}
}

impl Filling {
    pub fn progress(&self) -> f32 {
        self.shown.value()
    }
}

fn change(turn: u64, change: impl FnOnce(&mut Pick)) -> bool {
    let mut filling = Filling::write();

    if filling.turn != turn {
        return false;
    }

    filling.pick.as_mut().map(change).is_some()
}

pub fn toggle() {
    if Filling::read().pick.is_some() {
        close();
    } else {
        std::thread::spawn(open);
    }
}

pub fn close() {
    Filling::write().pick = None;
}

fn open() {
    Panels::close();

    let window = front();
    let source = vaults::source();

    let turn = {
        let mut filling = Filling::write();

        filling.turn += 1;
        filling.shown = motion::animation(260);
        filling.shown.to(1.0);
        filling.pick = Some(Pick { window, source, busy: true, ..Pick::default() });

        filling.turn
    };

    let entries = vaults::entries(source, &|| { change(turn, |pick| pick.aside = true); });

    change(turn, |pick| {
        pick.busy = false;
        pick.aside = false;

        match entries {
            Ok(entries) => pick.entries = entries.into_iter().map(Arc::new).collect(),
            Err(trouble) => pick.trouble = Some(trouble),
        }
    });
}

fn front() -> Option<Window> {
    Windows::refresh();

    Windows::read().focused().cloned()
}

pub fn search(query: String) {
    if let Some(pick) = &mut Filling::write().pick {
        pick.query = query;
        pick.chosen = 0;
    }
}

pub fn step(by: isize) -> usize {
    let mut filling = Filling::write();

    let Some(pick) = &mut filling.pick else {
        return 0;
    };

    let last = pick.found().len().saturating_sub(1);

    pick.chosen = pick.chosen.saturating_add_signed(by).min(last);

    pick.chosen
}

pub fn set_what(what: What) {
    Filling::write().what = what;
}

pub fn take_chosen() {
    let entry = Filling::read().pick.as_ref().and_then(|pick| pick.found().get(pick.chosen).cloned());

    if let Some(entry) = entry {
        take(entry);
    }
}

pub fn take(entry: Arc<Entry>) {
    let (turn, what) = {
        let mut filling = Filling::write();

        let (turn, what) = (filling.turn, filling.what);

        match &mut filling.pick {
            Some(pick) if !pick.busy => {
                pick.busy = true;
                pick.trouble = None;
            }
            _ => return,
        }

        (turn, what)
    };

    std::thread::spawn(move || {
        let aside = || { change(turn, |pick| pick.aside = true); };

        let secret = match what {
            What::Name => vaults::name_of(&entry, &aside),
            _ => vaults::secret_of(&entry, &aside),
        };

        let secret = match secret {
            Ok(secret) => secret,
            Err(trouble) => {
                change(turn, |pick| {
                    pick.busy = false;
                    pick.aside = false;
                    pick.trouble = Some(trouble);
                });

                return;
            }
        };

        let mut window = None;

        if !change(turn, |pick| window = pick.window.take()) {
            return;
        }

        close();

        if let Some(problem) = write(window.as_ref(), &text(what, &secret.user, &secret.password)) {
            Note::new(t("Nothing was typed", "Ничего не введено"), problem).symbol(icons::KEY).send();
        }
    });
}

fn text(what: What, name: &str, password: &str) -> String {
    match what {
        What::Name => String::from(name),
        What::Password => String::from(password),
        What::Both if name.is_empty() => String::from(password),
        What::Both => format!("{name}\t{password}"),
    }
}

fn write(window: Option<&Window>, text: &str) -> Option<&'static str> {
    const PATIENCE: u32 = 20;
    const REST: Duration = Duration::from_millis(100);

    if text.is_empty() {
        return Some(t("The entry is empty", "Запись пустая"));
    }

    if !typing::can_type(text) || text.matches('\t').count() > 1 {
        return Some(t("The entry has signs that cannot be typed", "В записи есть символы, которые нельзя ввести"));
    }

    std::thread::sleep(REST * 2);

    if are_listed() {
        let Some(window) = window else {
            return Some(t("No window was in front", "Не было активного окна"));
        };

        if !(0..PATIENCE).any(|_| front().is_some_and(|now| now.id == window.id) || { std::thread::sleep(REST); false }) {
            return Some(t("Another window came to the front", "Впереди оказалось другое окно"));
        }
    }

    typing::type_out(text).err().map(|error| {
        eprintln!("amend4: typing: {error}");

        t("The compositor does not let programs type", "Композитор не даёт программам печатать")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_have_a_short_name() {
        assert_eq!(site("https://www.github.com/login?a=b"), "github");
        assert_eq!(site("mail.example.org:8080"), "example");
        assert_eq!(site("localhost"), "localhost");
        assert_eq!(site(""), "");
    }

    #[test]
    fn only_what_was_asked_for_is_typed() {
        assert_eq!(text(What::Both, "me", "secret"), "me\tsecret");
        assert_eq!(text(What::Both, "", "secret"), "secret");
        assert_eq!(text(What::Name, "me", ""), "me");
        assert_eq!(text(What::Password, "me", "secret"), "secret");
    }
}
