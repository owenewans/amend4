//! What is playing, with its cover on disk, synced lyrics and a smooth position.

use std::path::{Path, PathBuf};
use std::time::Duration;

use amane::Service;
use serde_json::Value;

use crate::config::Settings;
use crate::paths;
use crate::services::held::shared;
use crate::theme::Scheme;

use super::player::Media;
use super::web;

#[derive(Clone, PartialEq, Default)]
pub struct Line {
    pub at: Duration,
    pub text: String,
}

#[derive(Default)]
pub struct Track {
    pub cover: Option<PathBuf>,
    /// The dark and the light palette that is in the cover.
    pub colors: Option<(Scheme, Scheme)>,
    pub lyrics: Vec<Line>,
}

#[derive(Clone, PartialEq, Default)]
struct Song {
    title: String,
    artist: String,
    album: String,
    seconds: u64,
    art: String,
}

shared!(Track, Playhead);

impl Service for Track {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let mut last = Song::default();
        let mut lyrics_wanted = true;

        loop {
            std::thread::sleep(Duration::from_millis(400));

            let media = Media::read();

            let song = Song {
                title: String::from(media.title()),
                artist: String::from(media.artist()),
                album: String::from(media.album()),
                seconds: media.length().as_secs(),
                art: String::from(media.art_url()),
            };

            drop(media);

            let lyrics = Settings::read().config.lyrics;

            if song == last && lyrics == lyrics_wanted {
                continue;
            }

            let same_song = (&song.title, &song.artist) == (&last.title, &last.artist) && lyrics == lyrics_wanted;

            if song.art != last.art {
                let cover = fetch_cover(&song.art);

                let colors = cover.as_deref().map(crate::theme::of_picture);

                let mut track = Self::write();

                (track.cover, track.colors) = (cover, colors);
            }

            // players often fill in the length or the cover a moment after the title
            if !same_song || (song.seconds != last.seconds && Self::read().lyrics.is_empty()) {
                Self::write().lyrics.clear();

                let found = if lyrics { fetch_lyrics(&song) } else { None };

                Self::write().lyrics = found.unwrap_or_default();
            }

            last = song;
            lyrics_wanted = lyrics;
        }
    }
}

fn fetch_cover(url: &str) -> Option<PathBuf> {
    if let Some(path) = url.strip_prefix("file://") {
        return Some(PathBuf::from(web::decode(path))).filter(|path| path.is_file());
    }

    if !url.starts_with("https://") {
        return None;
    }

    let target = paths::cache("covers").join(format!("{:016x}", hash(url)));

    (target.is_file() || web::download(url, &target, web::SHORT)).then_some(target)
}

// FNV-1a, which stays the same between runs unlike the standard hasher promises
pub fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

fn fetch_lyrics(song: &Song) -> Option<Vec<Line>> {
    if song.title.is_empty() || song.artist.is_empty() {
        return None;
    }

    let name = format!("{}\n{}\n{}", song.artist, song.title, song.seconds);
    let kept = paths::cache("lyrics").join(format!("{:016x}.lrc", hash(&name)));

    if let Ok(text) = std::fs::read_to_string(&kept) {
        return Some(parse_lyrics(&text));
    }

    let (artist, title) = (web::encode(&song.artist), web::encode(&song.title));

    let exact = web::json(&format!(
        "https://lrclib.net/api/get?artist_name={artist}&track_name={title}&album_name={}&duration={}",
        web::encode(&song.album),
        song.seconds
    ));

    let synced = |answer: &Value| answer["syncedLyrics"].as_str().filter(|text| !text.is_empty()).map(String::from);

    let text = exact.as_ref().and_then(synced).or_else(|| {
        let results = web::json(&format!("https://lrclib.net/api/search?artist_name={artist}&track_name={title}"))?;

        // another recording of the song would drift away from the music
        results.as_array()?.iter().find_map(|result| {
            let close = song.seconds == 0 || (result["duration"].as_f64()? - song.seconds as f64).abs() < 4.0;

            close.then(|| synced(result)).flatten()
        })
    })?;

    save(&kept, &text);

    Some(parse_lyrics(&text))
}

fn save(path: &Path, text: &str) {
    if let Err(error) = crate::config::write_atomically(path, text) {
        eprintln!("amend4: could not keep lyrics: {error}");
    }
}

/// Reads LRC: one or more "[01:23.45]" stamps, then the words sung there.
fn parse_lyrics(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();

    for line in text.lines() {
        let mut rest = line.trim();
        let mut stamps = Vec::new();

        while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|inside| inside.split_once(']')) {
            let Some(at) = parse_stamp(stamp) else {
                break;
            };

            stamps.push(at);

            rest = after.trim_start();
        }

        lines.extend(stamps.into_iter().map(|at| Line { at, text: String::from(rest) }));
    }

    lines.sort_by_key(|line| line.at);

    lines
}

fn parse_stamp(stamp: &str) -> Option<Duration> {
    let (minutes, seconds) = stamp.split_once(':')?;

    let seconds = minutes.parse::<u32>().ok()? as f32 * 60.0 + seconds.parse::<f32>().ok()?;

    Duration::try_from_secs_f32(seconds).ok()
}

/// Where the song is, as far as it can be told on a clock, and the lyric being sung.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Playhead {
    pub position: Duration,
    pub length: Duration,
    pub line: Option<usize>,
}

impl Service for Playhead {
    fn new() -> Self {
        Self::default()
    }

    fn interval() -> Duration {
        Duration::from_millis(80)
    }

    fn update(&mut self) -> bool {
        let media = Media::read();

        let position = media.position();

        let now = Self {
            position: Duration::from_secs(position.as_secs()),
            length: media.length(),
            line: Track::read().lyrics.partition_point(|line| line.at <= position).checked_sub(1),
        };

        std::mem::replace(self, now) != now
    }
}

pub fn time_text(time: Duration) -> String {
    let seconds = time.as_secs();

    if seconds >= 3600 {
        return format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    }

    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_are_sorted_and_repeated() {
        let lines = parse_lyrics("[ar:Someone]\n[00:12.50][01:02.00] chorus\n[00:01.00]first\nno stamp");

        let read: Vec<(u128, &str)> = lines.iter().map(|line| (line.at.as_millis(), line.text.as_str())).collect();

        assert_eq!(read, [(1000, "first"), (12_500, "chorus"), (62_000, "chorus")]);
    }

    #[test]
    fn long_tracks_show_hours() {
        assert_eq!(time_text(Duration::from_secs(91)), "1:31");
        assert_eq!(time_text(Duration::from_secs(3723)), "1:02:03");
    }
}
