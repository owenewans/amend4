//! What stands on the lock screen: the clock, the field for the password, the song that plays and what
//! has happened in the meantime.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use amane::{
    Battery, Center, Color, Column, Full, Image, Lock, Notifications, Parent, Rectangle, Row, Stack, Start, TextInput, Weight, Widget,
    children,
};

use crate::config::{ClockLook, LayoutSign, LockPlace, LockScreen, LockSigns, Settings};
use crate::i18n::t;
use crate::services::account::Account;
use crate::services::clock::Clock;
use crate::services::finger::Finger;
use crate::services::greet::{self, Greeting};
use crate::services::held::held;
use crate::services::layout::{self, Layout};
use crate::services::locking::{Locking, Sign};
use crate::services::player::Media;
use crate::services::session::{Power, power};
use crate::services::track::Track;
use crate::services::weather::{Weather, degrees};
use crate::shell::desktop;
use crate::theme::{Scheme, alpha, mix};
use crate::ui::motion::{self, QUICK, STEADY, glide, spring};
use crate::ui::shapes::{Form, shape};
use crate::ui::{self, BODY, Items, at, icon, icons, squeezed, strong, tap, text, width_of};

use super::{INPUT, Screen, around, form_of};

/// The field, and the shape under the lock in it.
const FIELD: f32 = 64.0;
const BADGE: f32 = 48.0;

/// The same shape once the lock is open.
pub const OPEN: f32 = 108.0;

/// The lock on it, before and after.
const LETTER: f32 = 26.0;
const LETTER_OPEN: f32 = 48.0;

/// The room of one sign, and of as many as can be seen at once.
const SIGN: f32 = 24.0;
const SIGNS: f32 = SIGN * 13.0;

/// How far things stay away from the edges of the screen.
const EDGE: f32 = 40.0;

pub struct Front<'a> {
    pub c: &'a Scheme,
    pub config: &'a LockScreen,
    pub screen: Screen<'a>,
    /// What the clock and the words are drawn with, and what stands out from them.
    pub ink: (Color, Color),
    /// The same for what is in the upper corner.
    pub edge: Color,
    pub stance: super::Stance,
    /// Whether it can be used, and not only looked at.
    pub live: bool,
}

pub struct Drawn {
    pub parts: Items,
    /// Where the lock is, and how far its shape has turned.
    pub middle: (f32, f32),
    pub turn: f32,
    /// The lock without its shape, where that has begun to grow over everything else.
    pub letter: Option<Rectangle>,
}

/// Where the parts go.
struct Plan {
    clock: (f32, f32),
    date: (f32, f32),
    /// The middle of the field, or only of the lock in it where that grows to the right.
    field: (f32, f32),
    player: (f32, f32),
}

const SONG: (f32, f32) = (400.0, 76.0);
const DATE: f32 = 36.0;

/// Who is about to log in: the picture with the name under it.
const AVATAR: f32 = 96.0;
const PERSON: f32 = AVATAR + 12.0 + 32.0;

impl Front<'_> {
    /// Which parts of the screen the clock and the upper corner are about, given in fractions of it.
    pub fn places(place: LockPlace) -> (super::Part, super::Part) {
        let clock = match place {
            LockPlace::Middle => ((0.3, 0.7), (0.2, 0.5)),
            LockPlace::Edges => ((0.3, 0.7), (0.05, 0.4)),
            LockPlace::Corner => ((0.0, 0.35), (0.5, 0.9)),
        };

        (clock, ((0.85, 1.0), (0.0, 0.1)))
    }

    fn plan(&self, (wide, tall): (f32, f32)) -> Plan {
        const ROOM: f32 = 18.0;
        const APART: f32 = 28.0;

        let (width, height) = self.screen.size;

        let date = if self.has_date() { ROOM + DATE } else { 0.0 };

        let middle = (width - wide) / 2.0;

        match self.config.place {
            LockPlace::Middle => {
                let top = (height * 0.35 - (tall + date) / 2.0).max(EDGE);

                let field = (height * 0.7).max(top + tall + date + APART * 2.0 + FIELD / 2.0);

                Plan {
                    clock: (middle, top),
                    date: (width / 2.0, top + tall + ROOM),
                    field: (width / 2.0, field),
                    player: ((width - SONG.0) / 2.0, field + FIELD / 2.0 + APART),
                }
            }
            LockPlace::Edges => {
                let top = (height * 0.09).max(EDGE);
                let field = height - EDGE * 1.6 - FIELD / 2.0;

                Plan {
                    clock: (middle, top),
                    date: (width / 2.0, top + tall + ROOM),
                    field: (width / 2.0, field),
                    player: ((width - SONG.0) / 2.0, field - FIELD / 2.0 - APART - SONG.1),
                }
            }
            LockPlace::Corner => {
                let left = EDGE * 1.6;
                let field = height - EDGE * 1.6 - FIELD / 2.0;

                // the shape under the lock grows out of the field
                let bottom = field - OPEN / 2.0 - APART;

                Plan {
                    clock: (left, bottom - date - tall),
                    date: (left, bottom - DATE),
                    field: (left + FIELD / 2.0, field),
                    player: (width - left - SONG.0, field + FIELD / 2.0 - SONG.1),
                }
            }
        }
    }

    fn has_date(&self) -> bool {
        self.config.clock.date || (self.config.weather && Weather::read().forecast.is_some())
    }

    /// The size of the clock without what is under it.
    fn clock_size(&self) -> (f32, f32) {
        let zoom = f32::from(self.config.size.clamp(50, 160)) / 100.0;

        let size = |wide: f32, tall: f32| (wide * zoom, tall * zoom);

        match self.config.clock.look {
            ClockLook::Font => {
                let (_, tall) = size(0.0, 150.0);

                (desktop::dial_width(&Clock::read().time(), tall), tall)
            }
            ClockLook::Stretch => size(560.0, 220.0),
            ClockLook::Stacked => size(290.0, 360.0),
            ClockLook::Hands => size(280.0, 280.0),
        }
    }

    pub fn drawn(&self) -> Drawn {
        let size = self.clock_size();

        let plan = self.plan(size);

        let mut parts: Items = Vec::new();

        // everything else is gone before the lock has opened, and the clock leaves with it
        let rest = 1.0 - (self.stance.ready * 1.6).min(1.0);
        let leaves = (self.stance.open * 2.6).min(1.0);

        if leaves < 1.0 {
            let clock = desktop::dial(self.c, "lock clock", &self.config.clock, size, self.ink, self.screen.shrunk);

            let clock = at(plan.clock.0, plan.clock.1, Rectangle::new().width(size.0).height(size.1).child(clock));

            let grown = 1.0 + 0.16 * super::way::ease(leaves);

            parts.push(Box::new(clock.scale(grown).opacity(1.0 - leaves)));

            if self.has_date() {
                parts.push(Box::new(self.date(plan.date).opacity(1.0 - leaves)));
            }
        }

        if rest > 0.0 {
            parts.push(Box::new(self.status().opacity(rest)));

            if greet::active() {
                parts.push(Box::new(self.person(&plan).opacity(rest)));
            }

            if self.config.player
                && let Some(song) = self.song()
            {
                parts.push(Box::new(at(plan.player.0, plan.player.1, song).opacity(rest)));
            }
        }

        let (middle, turn) = self.field(plan.field, &mut parts);

        let letter = self.grows().then(|| {
            let fades = (self.stance.open * 5.0).min(1.0);

            around(middle, (OPEN, OPEN), icon(icons::LOCK_OPEN_RIGHT, LETTER_OPEN, self.c.on_primary)).scale(1.0 + 0.5 * fades).opacity(1.0 - fades)
        });

        Drawn { parts, middle, turn, letter }
    }

    /// Where the person is, unless the clock leaves no room between it and the password.
    fn above_field(&self, plan: &Plan) -> Option<f32> {
        const APART: f32 = 28.0;

        let top = plan.field.1 - FIELD / 2.0 - APART - PERSON;

        (self.config.place == LockPlace::Middle && top >= plan.date.1 + DATE + APART).then_some(top)
    }

    /// Whose password is asked for. Large over the field, or small in the corner.
    fn person(&self, plan: &Plan) -> Rectangle {
        const MOST: f32 = 420.0;
        const SMALL: f32 = 44.0;

        let account = Account::read();

        let name = |size: f32, ink: Color| {
            let name = strong(account.shown(), size, ink);

            let wide = width_of(&name).min(MOST);

            (wide, Rectangle::new().width(wide).height(32.0).align_child(Start, Center).child(name.elide()))
        };

        if let Some(top) = self.above_field(plan) {
            let (_, name) = name(24.0, self.ink.0);

            let whole = Column::new(children![ui::avatar(self.c, AVATAR), name]).gap(12.0).align(Center);

            return self.other(Rectangle::new().width(MOST).height(PERSON).translate(plan.field.0 - MOST / 2.0, top).align_child(Center, Start).child(whole));
        }

        let (wide, name) = name(20.0, self.edge);

        let whole = Row::new(children![ui::avatar(self.c, SMALL), name]).gap(12.0).align(Center);

        self.other(Rectangle::new().width(SMALL + 12.0 + wide).height(SMALL).translate(EDGE, EDGE - 10.0).align_child(Start, Center).child(whole))
    }

    /// A touch goes on to somebody else, when there is anybody else.
    fn other(&self, person: Rectangle) -> Rectangle {
        if self.live && Greeting::read().people.len() > 1 { tap(person, "lock person", Greeting::next) } else { person }
    }

    /// Whether the shape under the lock is on its way over the screen, where it is not drawn here.
    fn grows(&self) -> bool {
        self.stance.open > 0.0 && super::way::blooms()
    }

    /// The day and the weather, in the middle of the place or beginning there.
    fn date(&self, (x, y): (f32, f32)) -> Rectangle {
        let (ink, _) = self.ink;

        let mut row: Items = Vec::new();

        if self.config.clock.date {
            row.push(Box::new(text(Clock::read().long_date(), 26.0, ink).weight(Weight::Medium)));
        }

        if self.config.weather
            && let Some(now) = &Weather::read().forecast
        {
            let sign = ui::sky::sky(self.c, now.code, now.day, 32.0);

            row.push(Box::new(Row::new(children![sign, text(degrees(now.temperature), 26.0, ink).weight(Weight::Medium)]).gap(8.0).align(Center)));
        }

        let row = Row::new(row).gap(26.0).align(Center);

        let wide = width_of(&row);

        let left = if self.config.place == LockPlace::Corner { x } else { x - wide / 2.0 };

        Rectangle::new().width(wide).height(DATE).translate(left, y).align_child(Start, Center).child(row)
    }

    /// In the upper corner: who has written, the battery, and what ends the session.
    fn status(&self) -> Rectangle {
        const TALL: f32 = 40.0;

        let ink = self.edge;

        let mut row: Items = Vec::new();

        if self.config.notifications
            && let Some(news) = self.news()
        {
            row.push(Box::new(news));
        }

        let battery = held::<Battery>();

        if self.config.battery && battery.present() {
            row.push(Box::new(
                Row::new(children![
                    icon(ui::battery_icon(battery.percent(), battery.charging()), 24.0, ink),
                    strong(format!("{}%", battery.percent()), 16.0, ink)
                ])
                .gap(4.0)
                .align(Center),
            ));
        }

        if self.config.power {
            row.push(Box::new(self.endings(TALL)));
        }

        let row = Row::new(row).gap(18.0).align(Center);

        let wide = width_of(&row);

        Rectangle::new()
            .width(wide)
            .height(TALL)
            .translate(self.screen.size.0 - EDGE - wide, EDGE - 8.0)
            .align_child(Start, Center)
            .child(row)
    }

    /// The programs that have sent something since it was locked, and how much. What it says stays
    /// behind the lock.
    fn news(&self) -> Option<Rectangle> {
        const PROGRAMS: usize = 4;
        const SIZE: f32 = 28.0;

        let since = Locking::read().since?;

        let notifications = held::<Notifications>();

        let new = notifications.list().iter().filter(|note| note.received() > since);

        let count = new.clone().count();

        if count == 0 {
            return None;
        }

        let mut programs: Vec<&str> = Vec::new();

        for note in new.rev() {
            if !programs.contains(&note.app_name()) && programs.len() < PROGRAMS {
                programs.push(note.app_name());
            }
        }

        let mut row: Items = programs.into_iter().map(|name| Box::new(ui::app(self.c, name, SIZE)) as Box<dyn Widget>).collect();

        row.push(Box::new(strong(count.to_string(), 16.0, self.edge)));

        let row = Row::new(row).gap(6.0).align(Center);

        Some(Rectangle::new().width(width_of(&row)).height(SIZE).child(row))
    }

    /// One button that unfolds into three, so that none of them is hit by accident.
    fn endings(&self, size: f32) -> Rectangle {
        const CHOICES: [(&str, &str, Power); 3] = [
            ("lock sleep", icons::BEDTIME, Power::Sleep),
            ("lock restart", icons::RESTART_ALT, Power::Restart),
            ("lock off", icons::POWER_SETTINGS_NEW, Power::Off),
        ];

        const GAP: f32 = 4.0;

        thread_local! {
            /// When it was unfolded. It folds up again by itself.
            static UNFOLDED: Cell<Option<Instant>> = const { Cell::new(None) };
        }

        const STAYS: Duration = Duration::from_secs(5);

        let unfolded = self.live && UNFOLDED.get().is_some_and(|since| since.elapsed() < STAYS);

        if unfolded {
            motion::once_more();
        }

        let part = if self.live { glide("lock endings", if unfolded { 1.0 } else { 0.0 }, STEADY) } else { 0.0 };

        let ink = self.edge;

        let button = |id: &str, symbol: &str, act: Box<dyn Fn()>| {
            let face = Rectangle::new()
                .width(size)
                .height(size)
                .radius(squeezed(id, size / 2.0, size * 0.26))
                .fill(alpha(ink, 0.16 * motion::hover(id)))
                .align_child(Center, Center)
                .child(icon(symbol, 24.0, ink));

            if self.live { tap(face, id, act) } else { face }
        };

        if part <= 0.0 {
            return button("lock end", icons::POWER_SETTINGS_NEW, Box::new(|| {
                UNFOLDED.set(Some(Instant::now()));

                amane::request_frame();
            }));
        }

        let row: Items = CHOICES
            .into_iter()
            .map(|(id, symbol, choice)| Box::new(button(id, symbol, Box::new(move || power(choice)))) as Box<dyn Widget>)
            .collect();

        let whole = size * 3.0 + GAP * 2.0;

        Rectangle::new().width(size + (whole - size) * part).height(size).radius(Full).clip().align_child(amane::End, Center).child(
            Row::new(row).gap(GAP),
        )
    }

    /// Plays on while it is locked, and can be stopped without the password.
    fn song(&self) -> Option<Rectangle> {
        let c = self.c;

        let media = Media::read();

        if media.title().is_empty() {
            return None;
        }

        let playing = media.playing();

        let track = Track::read();

        const COVER: f32 = 52.0;
        const BUTTON: f32 = 40.0;
        const PAD: f32 = 12.0;

        let cover = Rectangle::new().width(COVER).height(COVER).radius(16.0);

        let cover = match &track.cover {
            Some(path) => cover.fill(Image::cover(path).thumbnail(96, 96)),
            None => cover.fill(c.secondary_container).align_child(Center, Center).child(icon(icons::MUSIC_NOTE, 26.0, c.on_secondary_container)),
        };

        let mut words: Items = vec![Box::new(strong(media.title(), BODY, c.on_surface).elide())];

        if !media.artist().is_empty() {
            words.push(Box::new(text(media.artist(), 13.0, c.on_surface_variant).elide()));
        }

        let square = spring("lock playing", if playing { 1.0 } else { 0.0 });

        let button = |id: &str, symbol: &str, act: fn(), filled: bool| {
            let (fill, ink) = if filled { (c.primary, c.on_primary) } else { (Color::TRANSPARENT, c.on_surface) };

            let radius = if filled { BUTTON / 2.0 - 7.0 * square } else { BUTTON / 2.0 };

            let face = Rectangle::new()
                .width(BUTTON)
                .height(BUTTON)
                .radius(squeezed(id, radius, 8.0))
                .fill(ui::lit(id, fill, ink))
                .align_child(Center, Center)
                .child(icon(symbol, 24.0, ink));

            if self.live { tap(face, id, act) } else { face }
        };

        let buttons = Row::new(children![
            button("lock previous", icons::SKIP_PREVIOUS, Media::previous, false),
            button("lock play", if playing { icons::PAUSE } else { icons::PLAY_ARROW }, Media::play_pause, true),
            button("lock next", icons::SKIP_NEXT, Media::next, false),
        ])
        .gap(2.0);

        let room = SONG.0 - PAD * 2.0 - COVER - 14.0 - 12.0 - BUTTON * 3.0 - 4.0;

        let words = Rectangle::new().width(room).height(COVER).align_child(Start, Center).child(Column::new(words).gap(2.0).width(Parent));

        Some(
            Rectangle::new()
                .width(SONG.0)
                .height(SONG.1)
                .radius(28.0)
                .fill(c.surface_container)
                .padding(PAD)
                .align_child(Start, Center)
                .child(Row::new(children![cover, ui::space(14.0, 1.0), words, ui::space(12.0, 1.0), buttons]).align(Center)),
        )
    }

    /// The field: only the lock at first, and as wide as what is typed. It draws in again and lets the
    /// lock out of it once that opens. Tells where the lock is and how far it has turned.
    fn field(&self, (x, y): (f32, f32), parts: &mut Items) -> ((f32, f32), f32) {
        let c = self.c;

        let locking = Locking::read();
        let lock = held::<Lock>();

        // the window over the desktop knows as much as the lock, but in the settings nothing is typed
        let (checking, failed) = if self.live { (lock.checking(), lock.failed() && locking.signs.iter().all(|sign| sign.went.is_some())) } else { (false, false) };

        let ready = self.stance.ready;

        let inside = 1.0 - super::way::ease((ready * 2.2).min(1.0));

        let mut row: Vec<(f32, Rectangle)> = Vec::new();

        if self.live && self.config.signs != LockSigns::Hidden {
            let letters = letters(c, &locking.signs, self.config.signs);

            row.push((width_of(&letters), letters));
        }

        let wrong = if self.live { motion::present("lock wrong", failed) } else { 0.0 };

        if wrong > 0.0 {
            let words = strong(t("Wrong password", "Неверный пароль"), 16.0, c.error);

            let wide = width_of(&words);

            row.push(((wide + 4.0) * wrong, around((wide / 2.0, FIELD / 2.0), (wide, FIELD), words).opacity(wrong)));
        }

        let caps = if self.live { motion::present("lock caps", locking.caps) } else { 0.0 };

        if caps > 0.0 {
            row.push((30.0 * caps, around((13.0, FIELD / 2.0), (26.0, FIELD), icon(icons::KEYBOARD_CAPSLOCK, 24.0, c.tertiary)).opacity(caps)));
        }

        let finger = Finger::read();

        let reads = if self.live { motion::present("lock finger", finger.waits || finger.note.is_some()) } else { 0.0 };

        if reads > 0.0 {
            let refused = glide("lock finger refused", if finger.note.is_some() { 1.0 } else { 0.0 }, QUICK);
            let ink = mix(c.primary, c.error, refused);

            row.push((32.0 * reads, around((14.0, FIELD / 2.0), (28.0, FIELD), icon(icons::FINGERPRINT, 26.0, ink)).opacity(reads)));

            if let Some((note, _)) = finger.note {
                let words = strong(note, 16.0, c.error);
                let wide = width_of(&words);

                row.push(((wide + 8.0) * refused, around((wide / 2.0 + 2.0, FIELD / 2.0), (wide, FIELD), words).opacity(refused)));
            }
        }

        if let Some(sign) = self.layout() {
            row.push((width_of(&sign), sign));
        }

        let wide: f32 = row.iter().map(|(wide, _)| wide).sum();

        let pad = 20.0 * (wide / 24.0).min(1.0);

        let whole = FIELD + (wide + pad) * inside;

        let shaken = if self.live { shake(failed) } else { 0.0 };

        let left = if self.config.place == LockPlace::Corner { x - FIELD / 2.0 } else { x - whole / 2.0 } + shaken;

        let middle = (left + FIELD / 2.0, y);

        // it is covered by the lock from there on
        if ready < 0.75 {
            let mut across = FIELD;

            let mut inner: Items = Vec::new();

            for (wide, part) in row {
                inner.push(Box::new(Rectangle::new().width(wide.max(1.0)).height(FIELD).translate(across, 0.0).clip().child(part)));

                across += wide;
            }

            if self.live {
                inner.push(Box::new(input()));
            }

            let field = Rectangle::new().width(whole).height(FIELD).radius(Full).clip().fill(mix(c.surface_container, c.error_container, wrong * 0.35));

            parts.push(Box::new(field.translate(left, y - FIELD / 2.0).child(Stack::new(inner).width(whole).height(FIELD))));
        }

        // every key turns it a little further
        let turn = spring("lock turn", (locking.presses % 3600) as f32 * 40.0);

        let grown = motion::spatial(((ready - 0.15) / 0.85).clamp(0.0, 1.0));

        let turn = turn + 120.0 * super::way::ease(ready);

        let size = BADGE + (OPEN - BADGE) * grown;

        let waits = if self.live { glide("lock checks", if checking { 1.0 } else { 0.0 }, QUICK) } else { 0.0 };

        if waits > 0.0 {
            parts.push(Box::new(around(middle, (BADGE, BADGE), ui::loader(BADGE - 4.0, c.primary)).opacity(waits)));
        }

        if waits < 1.0 && !self.grows() {
            let fill = mix(c.primary, c.error, wrong);
            let ink = mix(c.on_primary, c.on_error, wrong);

            let open = ready > 0.3;

            let symbol = if open { icons::LOCK_OPEN_RIGHT } else { icons::LOCK };

            let sign = Stack::new(children![
                shape(form_of(self.config.form), size, turn, fill),
                ui::boxed(size, size, icon(symbol, LETTER + (LETTER_OPEN - LETTER) * grown, ink)),
            ]);

            parts.push(Box::new(around(middle, (size, size), sign).opacity(1.0 - waits)));
        }

        (middle, turn)
    }

    /// The keyboard layout, which matters for what cannot be seen while it is typed.
    fn layout(&self) -> Option<Rectangle> {
        let layout = Layout::read();
        let name = layout.name()?;

        const WIDE: f32 = 38.0;

        let flag = if Settings::read().config.bar.layout == LayoutSign::Flag { ui::flags::of(name) } else { None };

        let sign: Box<dyn Widget> = match flag {
            Some(flag) => Box::new(Rectangle::new().width(24.0).height(18.0).radius(5.0).fill(Image::cover(flag))),
            None => Box::new(strong(layout::short(name), 15.0, self.c.on_surface_variant)),
        };

        let face = around((WIDE / 2.0 + 2.0, FIELD / 2.0), (WIDE, FIELD), Row::new(vec![sign]).align(Center));

        let face = if self.live { tap(face, "lock layout", Layout::next) } else { face };

        Some(Rectangle::new().width(WIDE).height(FIELD).child(face))
    }
}

/// Takes the keys, and shows nothing of them itself.
fn input() -> Rectangle {
    let input = TextInput::new(INPUT)
        .password()
        .focused()
        .color(Color::TRANSPARENT)
        .on_change(|text| Locking::typed(text.chars().count()))
        .on_submit(|password| {
            if !password.is_empty() {
                Lock::unlock(&password);
            }

            TextInput::set_text(INPUT, "");
            Locking::typed(0);
        });

    Rectangle::new().width(1.0).height(24.0).child(input)
}

/// How far to the side the field is while it shakes its head, since the password was found to be wrong.
fn shake(failed: bool) -> f32 {
    const LONG: f32 = 480.0;
    const FAR: f32 = 16.0;

    thread_local! {
        static SINCE: RefCell<Option<Instant>> = const { RefCell::new(None) };
    }

    if !failed {
        SINCE.set(None);

        return 0.0;
    }

    let since = SINCE.with_borrow_mut(|since| *since.get_or_insert_with(Instant::now));

    let part = since.elapsed().as_secs_f32() * 1000.0 / motion::length(LONG).max(0.001);

    if part >= 1.0 {
        return 0.0;
    }

    amane::request_frame();

    (part * std::f32::consts::TAU * 3.0).sin() * FAR * (1.0 - part).powi(2)
}

/// A shape for each letter. They come in with a bounce, and the last ones are always in sight.
fn letters(c: &Scheme, signs: &[Sign], look: LockSigns) -> Rectangle {
    const FORMS: [Form; 9] = [
        Form::Cookie(4),
        Form::Sunny(8),
        Form::Clover(4),
        Form::Polygon(5),
        Form::Circle,
        Form::Cookie(7),
        Form::Pill,
        Form::Polygon(3),
        Form::Clover(8),
    ];

    const COMES: f32 = 320.0;

    let part = |since: Instant, long: f32| {
        let part = since.elapsed().as_secs_f32() * 1000.0 / motion::length(long).max(0.001);

        if part < 1.0 {
            amane::request_frame();
        }

        part.min(1.0)
    };

    let mut x = 0.0;

    let mut parts: Items = Vec::new();

    for sign in signs {
        let here = motion::spatial(part(sign.came, COMES)) * sign.went.map_or(1.0, |went| 1.0 - part(went, Locking::LEAVES));

        if here <= 0.0 {
            continue;
        }

        let number = sign.serial as usize;

        let (form, size) = match look {
            LockSigns::Shapes => (FORMS[number * 5 % FORMS.len()], 19.0),
            LockSigns::Dots | LockSigns::Hidden => (Form::Circle, 11.0),
        };

        let color = if look == LockSigns::Shapes { [c.primary, c.tertiary, c.on_surface_variant][number * 7 % 3] } else { c.on_surface };

        let place = SIGN * here.min(1.0);

        let size = size * here;

        parts.push(Box::new(around((x + place / 2.0, FIELD / 2.0), (size, size), shape(form, size, 90.0 * (1.0 - here), color))));

        x += place;
    }

    let room = x.min(SIGNS);

    let shift = room - x;

    let pad = 6.0 * (x / SIGN).min(1.0);

    Rectangle::new().width(room + pad).height(FIELD).child(Rectangle::new().width(x.max(1.0)).height(FIELD).translate(shift + pad / 2.0, 0.0).child(Stack::new(parts)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plans(place: LockPlace, size: (f32, f32), look: ClockLook) -> (Plan, (f32, f32)) {
        let c = crate::theme::ready_made("nord", crate::config::Mode::Dark).expect("the scheme is there");

        let config = LockScreen { place, clock: crate::config::ClockFace { look, ..Default::default() }, ..Default::default() };

        let front =
            Front { c: &c, config: &config, screen: Screen { name: "", size, shrunk: 1.0 }, ink: (Color::WHITE, Color::WHITE), edge: Color::WHITE, stance: super::super::Stance::RESTS, live: false };

        let clock = front.clock_size();

        (front.plan(clock), clock)
    }

    #[test]
    fn nothing_lies_on_anything_else() {
        for size in [(1366.0, 768.0), (1920.0, 1080.0), (2560.0, 1440.0), (1080.0, 1920.0)] {
            for place in [LockPlace::Middle, LockPlace::Edges, LockPlace::Corner] {
                for look in [ClockLook::Font, ClockLook::Stretch, ClockLook::Stacked, ClockLook::Hands] {
                    let (plan, (_, tall)) = plans(place, size, look);

                    let about = format!("{size:?} {place:?} {look:?}");

                    assert!(plan.clock.1 >= 0.0, "{about}");
                    assert!(plan.clock.1 + tall <= plan.date.1 + 0.01, "{about}");
                    assert!(plan.date.1 + DATE < plan.field.1 - FIELD / 2.0, "{about}");
                    assert!(plan.field.1 + FIELD / 2.0 < size.1, "{about}");
                    assert!(plan.player.1 + SONG.1 <= size.1, "{about}");
                }
            }
        }
    }
}
