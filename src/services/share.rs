//! Asking what a program may show of the screen.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::Service;

use super::windows::Windows;
use crate::services::held::shared;
use crate::state::{Panel, Panels, focused_output};

#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    /// A monitor by its name.
    Screen(String),
    /// A window by the id the compositor gives it.
    Window(String),
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Page {
    #[default]
    Screens,
    Windows,
}

/// What a program wants.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Ask {
    /// The program, by the id its windows carry. Empty when that is not known.
    pub app: String,
    pub screens: bool,
    pub windows: bool,
    /// It can show more than one thing.
    pub several: bool,
    /// It would like to get the same the next time without asking.
    pub keeps: bool,
    /// The only windows it can show, by their ids. All of them when there is nothing here.
    pub only: Option<Vec<String>>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Answer {
    pub sources: Vec<Source>,
    pub keep: bool,
}

#[derive(Default)]
pub struct Share {
    pub ask: Ask,
    pub page: Page,
    /// Which one is large, on each page.
    pub index: [usize; 2],
    /// The windows as they were when this came up.
    pub windows: Vec<String>,
    /// What was marked, when there can be several.
    pub marked: Vec<Source>,
    pub keep: bool,
    /// Counts how often it came up.
    pub times: u32,
    since: Option<Instant>,
    answer: Option<Answer>,
}

shared!(Share);

impl Service for Share {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

/// Who asks waits here for those before it.
static LINE: Mutex<()> = Mutex::new(());

/// Shows what there is and waits for the choice. Nothing is what the user has chosen by closing it,
/// and also when `gone` says that nobody waits for it any more.
pub fn ask(ask: Ask, gone: impl Fn() -> bool) -> Option<Answer> {
    const LOOK: Duration = Duration::from_millis(30);

    let _line = LINE.lock().unwrap_or_else(PoisonError::into_inner);

    if gone() || !(ask.screens || ask.windows) {
        return None;
    }

    {
        let possible = |id: &String| ask.only.as_ref().is_none_or(|only| only.contains(id));

        let windows = Windows::read().list.iter().map(|window| window.id.clone()).filter(possible).collect();

        let mut share = Share::write();

        *share = Share {
            page: if ask.screens { Page::Screens } else { Page::Windows },
            keep: ask.keeps,
            ask,
            windows,
            times: share.times.wrapping_add(1),
            since: Some(Instant::now()),
            ..Share::default()
        };
    }

    // what is open would be in the pictures
    if Panels::read().open() {
        Panels::clear();
    }

    Panels::show(Panel::Share, &focused_output());

    loop {
        std::thread::sleep(LOOK);

        if Share::read().answer.is_some() {
            return Share::write().answer.take();
        }

        // Escape, a click beside it and every other panel close it
        if !Panels::read().is_open(Panel::Share) {
            return None;
        }

        if gone() {
            Panels::close();

            return None;
        }
    }
}

impl Share {
    fn is_sudden(&self) -> bool {
        const MOMENT: Duration = Duration::from_millis(600);

        self.since.is_none_or(|since| since.elapsed() < MOMENT)
    }

    /// Whoever is typing while this comes up does not say yes with it. Their keys go nowhere, until
    /// they stop for a moment and look.
    pub fn is_missed() -> bool {
        let sudden = Self::read().is_sudden();

        if sudden {
            // another third of a second
            Self::write().since = Instant::now().checked_sub(Duration::from_millis(300));
        }

        sudden
    }

    /// Lets the program have what is chosen.
    pub fn allow(large: Option<Source>) {
        let mut share = Self::write();

        if share.is_sudden() {
            return;
        }

        let sources = if share.marked.is_empty() { large.into_iter().collect() } else { share.marked.clone() };

        if sources.is_empty() {
            return;
        }

        share.answer = Some(Answer { sources, keep: share.keep });

        drop(share);

        Panels::close();
    }

    /// Marks something, or takes the mark away.
    pub fn mark(source: Source) {
        let mut share = Self::write();

        match share.marked.iter().position(|marked| *marked == source) {
            Some(place) => {
                share.marked.remove(place);
            }
            None => share.marked.push(source),
        }
    }
}
