//! The music players. Amane has a service for them as well, but it asks every player once a second
//! and nobody can read it until all of them have answered. This one listens, never waits while it
//! is being read, and shows a pressed button at once.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::{Argument, Bus, Service, Value};
use crate::services::held::shared;

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PREFIX: &str = "org.mpris.MediaPlayer2.";

/// Mirrors the player in use, which would then be there twice.
const PROXY: &str = "org.mpris.MediaPlayer2.playerctld";

/// How long a player has for an answer before the others go on without it.
const PATIENCE: Duration = Duration::from_millis(600);

/// How long a button that was pressed counts for more than what the player says.
const TRUST: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Off,
    One,
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    name: String,
    pub identity: String,
    title: String,
    artist: String,
    album: String,
    art: String,
    playing: bool,
    length: Duration,
    /// None when the player cannot do it.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
}

#[derive(Default)]
pub struct Media {
    pub players: Vec<Player>,
    /// The bus name of the one that is shown and controlled.
    active: String,
}

/// Where the song in use is. It is kept apart, since it changes all the time and nothing that
/// shows a title has to be drawn again for it.
#[derive(Clone, Copy)]
struct Head {
    reported: Duration,
    at: Instant,
    rate: f32,
    moving: bool,
}

static HEADS: LazyLock<Mutex<HashMap<String, Head>>> = LazyLock::new(Mutex::default);

/// What was asked of a player that it has not confirmed yet.
static PROMISED: Mutex<Option<(String, bool, Instant)>> = Mutex::new(None);

static WAKE: LazyLock<Mutex<Option<Sender<()>>>> = LazyLock::new(Mutex::default);

fn heads() -> std::sync::MutexGuard<'static, HashMap<String, Head>> {
    HEADS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks for the players to be looked at again now.
fn wake() {
    if let Some(wake) = &*WAKE.lock().unwrap_or_else(PoisonError::into_inner) {
        let _ = wake.send(());
    }
}

shared!(Media);

impl Service for Media {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let (sender, woken) = mpsc::channel();

        *WAKE.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);

        std::thread::spawn(|| {
            for signal in Bus::session().signals("org.freedesktop.DBus.Properties", "PropertiesChanged") {
                if signal.path() == PATH {
                    wake();
                }
            }
        });

        std::thread::spawn(|| {
            for _ in Bus::session().signals(PLAYER, "Seeked") {
                wake();
            }
        });

        std::thread::spawn(|| {
            for signal in Bus::session().signals("org.freedesktop.DBus", "NameOwnerChanged") {
                if signal.arguments().first().is_some_and(|name| name.text().starts_with(PREFIX)) {
                    wake();
                }
            }
        });

        loop {
            Self::look();

            // the position is only told to those who ask
            let wait = Duration::from_millis(if Self::read().playing() { 1000 } else { 4000 });

            if woken.recv_timeout(wait) == Err(RecvTimeoutError::Disconnected) {
                return;
            }

            // a new song comes as several signals in a row
            std::thread::sleep(Duration::from_millis(30));

            while woken.try_recv().is_ok() {}
        }
    }
}

impl Media {
    /// Asks all players at once, and changes only what is new.
    fn look() {
        let known = Self::read().players.clone();

        let (sender, answers) = mpsc::channel();

        let names = names();

        for name in names.clone() {
            let sender = sender.clone();

            std::thread::spawn(move || {
                let _ = sender.send(ask(&name));
            });
        }

        drop(sender);

        let until = Instant::now() + PATIENCE;

        let mut fresh: Vec<Player> = Vec::new();

        while let Ok((player, head)) = answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
            place(&player.name, head);

            fresh.push(player);
        }

        // one that is slow today is still there
        for name in &names {
            if !fresh.iter().any(|player| player.name == *name) {
                fresh.extend(known.iter().find(|player| player.name == *name).cloned());
            }
        }

        fresh.sort_by(|one, other| one.name.cmp(&other.name));

        heads().retain(|name, _| names.contains(name));

        keep_promise(&mut fresh);

        let active = choose(&fresh, &Self::read().active);

        let same = {
            let media = Self::read();

            media.players == fresh && media.active == active
        };

        if !same {
            let mut media = Self::write();

            media.players = fresh;
            media.active = active;
        }
    }

    /// The one that is shown and controlled.
    pub fn active(&self) -> Option<&Player> {
        self.players.iter().find(|player| player.name == self.active)
    }

    pub fn title(&self) -> &str {
        self.active().map_or("", |player| &player.title)
    }

    pub fn artist(&self) -> &str {
        self.active().map_or("", |player| &player.artist)
    }

    pub fn album(&self) -> &str {
        self.active().map_or("", |player| &player.album)
    }

    /// Usually a file:// or https:// link to the cover.
    pub fn art_url(&self) -> &str {
        self.active().map_or("", |player| &player.art)
    }

    pub fn playing(&self) -> bool {
        self.active().is_some_and(|player| player.playing)
    }

    pub fn length(&self) -> Duration {
        self.active().map_or(Duration::ZERO, |player| player.length)
    }

    /// Where the song is right now, worked out from the last time the player said it.
    pub fn position(&self) -> Duration {
        let Some(head) = heads().get(&self.active).copied() else {
            return Duration::ZERO;
        };

        let moved = if head.moving { head.at.elapsed().mul_f32(head.rate) } else { Duration::ZERO };

        let position = head.reported + moved;

        if self.length().is_zero() { position } else { position.min(self.length()) }
    }

    /// Shows and controls another player.
    pub fn pick(name: &str) {
        Self::write().active = String::from(name);
    }

    pub fn play_pause() {
        let promised = {
            let mut media = Self::write();

            let active = media.active.clone();

            let Some(player) = media.players.iter_mut().find(|player| player.name == active) else {
                return;
            };

            player.playing = !player.playing;

            (active, player.playing, Instant::now())
        };

        // the song stops or goes on from where it is now
        if let Some(head) = heads().get_mut(&promised.0) {
            if head.moving {
                head.reported += head.at.elapsed().mul_f32(head.rate);
            }

            head.at = Instant::now();
            head.moving = promised.1;
        }

        *PROMISED.lock().unwrap_or_else(PoisonError::into_inner) = Some(promised);

        // asked for by name, since a second press may come before the player has done the first
        Self::send("PlayPause");
    }

    pub fn next() {
        Self::send("Next");
    }

    pub fn previous() {
        Self::send("Previous");
    }

    pub fn shuffle(on: bool) {
        Self::set("Shuffle", Argument::Bool(on), move |player| player.shuffle = Some(on));
    }

    pub fn repeat(repeat: Repeat) {
        let name = match repeat {
            Repeat::Off => "None",
            Repeat::One => "Track",
            Repeat::All => "Playlist",
        };

        Self::set("LoopStatus", Argument::from(name), move |player| player.repeat = Some(repeat));
    }

    /// Jumps to a part of the song, from 0 to 1.
    pub fn seek(part: f32) {
        let (name, length, now) = {
            let media = Self::read();

            (media.active.clone(), media.length(), media.position())
        };

        let target = length.mul_f32(part.clamp(0.0, 1.0));

        if let Some(head) = heads().get_mut(&name) {
            (head.reported, head.at) = (target, Instant::now());
        }

        std::thread::spawn(move || {
            let by = target.as_micros() as i64 - now.as_micros() as i64;

            Bus::session().call(&name, PATH, PLAYER, "Seek", &[Argument::Long(by)]);

            wake();
        });
    }

    fn send(method: &'static str) {
        let name = Self::read().active.clone();

        if name.is_empty() {
            return;
        }

        // one after the other, so that two quick presses arrive in their order
        static ORDER: Mutex<()> = Mutex::new(());

        std::thread::spawn(move || {
            let order = ORDER.lock().unwrap_or_else(PoisonError::into_inner);

            Bus::session().call(&name, PATH, PLAYER, method, &[]);

            drop(order);

            wake();
        });
    }

    fn set(property: &'static str, value: Argument, show: impl FnOnce(&mut Player)) {
        let mut media = Self::write();

        let name = media.active.clone();

        if let Some(player) = media.players.iter_mut().find(|player| player.name == name) {
            show(player);
        }

        drop(media);

        std::thread::spawn(move || {
            Bus::session().set_property(&name, PATH, PLAYER, property, value);

            wake();
        });
    }
}

impl Player {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> &str {
        &self.title
    }
}

fn names() -> Vec<String> {
    let names = Bus::session().call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames", &[]);

    names.list().iter().map(Value::text).filter(|name| name.starts_with(PREFIX) && *name != PROXY).map(String::from).collect()
}

fn ask(name: &str) -> (Player, Head) {
    let all = |interface: &str| {
        Bus::session().call(name, PATH, "org.freedesktop.DBus.Properties", "GetAll", &[Argument::from(interface)])
    };

    let (about, identity) = (all(PLAYER), all("org.mpris.MediaPlayer2"));

    let song = about.get("Metadata");

    let time = |value: &Value| Duration::from_micros(value.number().max(0.0) as u64);

    let playing = about.get("PlaybackStatus").text() == "Playing";

    let rate = about.get("Rate").number() as f32;

    let player = Player {
        name: String::from(name),
        identity: String::from(identity.get("Identity").text()),
        title: String::from(song.get("xesam:title").text()),
        artist: song.get("xesam:artist").list().iter().map(Value::text).filter(|name| !name.is_empty()).collect::<Vec<_>>().join(", "),
        album: String::from(song.get("xesam:album").text()),
        art: String::from(song.get("mpris:artUrl").text()),
        playing,
        length: time(song.get("mpris:length")),
        shuffle: match about.get("Shuffle") {
            Value::Bool(on) => Some(*on),
            _ => None,
        },
        repeat: match about.get("LoopStatus").text() {
            "None" => Some(Repeat::Off),
            "Track" => Some(Repeat::One),
            "Playlist" => Some(Repeat::All),
            _ => None,
        },
    };

    let head = Head {
        reported: time(about.get("Position")),
        at: Instant::now(),
        rate: if (0.1..=4.0).contains(&rate) { rate } else { 1.0 },
        moving: playing,
    };

    (player, head)
}

/// Some players say where they are only now and then, and give the same answer in between.
fn place(name: &str, head: Head) {
    let mut heads = heads();

    let stuck = heads.get(name).is_some_and(|known| known.moving && head.moving && known.reported == head.reported);

    if !stuck {
        heads.insert(String::from(name), head);
    }
}

/// A button that was just pressed is right, and the player that has not caught up yet is not.
fn keep_promise(players: &mut [Player]) {
    let mut promised = PROMISED.lock().unwrap_or_else(PoisonError::into_inner);

    let Some((name, playing, since)) = &*promised else {
        return;
    };

    let Some(player) = players.iter_mut().find(|player| player.name == *name) else {
        *promised = None;

        return;
    };

    if player.playing == *playing || since.elapsed() > TRUST {
        *promised = None;
    } else {
        player.playing = *playing;
    }
}

/// The one shown before, unless it is silent while another one plays, or has nothing to show.
fn choose(players: &[Player], before: &str) -> String {
    let rank = |player: &Player| {
        let titled = !player.title.is_empty();

        (titled && player.playing, titled, player.name == before)
    };

    // a paused one stays, so that a pause does not bring up some other player
    let paused = players.iter().find(|player| player.name == before && !player.title.is_empty());

    if let Some(player) = paused
        && !players.iter().any(|other| other.playing && !other.title.is_empty())
    {
        return player.name.clone();
    }

    players.iter().max_by_key(|player| rank(player)).map(|player| player.name.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(name: &str, title: &str, playing: bool) -> Player {
        Player {
            name: String::from(name),
            identity: String::new(),
            title: String::from(title),
            artist: String::new(),
            album: String::new(),
            art: String::new(),
            playing,
            length: Duration::ZERO,
            shuffle: None,
            repeat: None,
        }
    }

    #[test]
    fn a_pause_keeps_the_player() {
        let players = [player("a", "Song", false), player("b", "Other", false)];

        assert_eq!(choose(&players, "b"), "b");
        assert_eq!(choose(&players, "gone"), "b");
    }

    #[test]
    fn the_one_that_plays_is_shown() {
        let players = [player("a", "Song", true), player("b", "Other", false), player("c", "", true)];

        assert_eq!(choose(&players, "b"), "a");
        assert_eq!(choose(&players, "c"), "a");

        let both = [player("a", "Song", true), player("b", "Other", true)];

        assert_eq!(choose(&both, "a"), "a");
    }
}
