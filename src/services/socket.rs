//! Asks the compositor on its own socket. The programs that come with it do the same, but
//! starting one of them for every new title of a window is far more work than the answer.

use std::env;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// Nobody waits longer than this for something to be done.
const PATIENCE: Duration = Duration::from_millis(400);

/// What Sway and i3 call the things they can be asked for.
#[derive(Clone, Copy)]
pub enum Sway {
    Command = 0,
    Subscribe = 2,
    Outputs = 3,
    Tree = 4,
    Config = 9,
    Inputs = 100,
}

/// One thing niri tells, like `Windows`. Null when it does not answer.
pub fn niri(what: &str) -> Value {
    let answer = || {
        let mut line = String::new();

        to_niri(&format!("\"{what}\""))?.read_line(&mut line).ok()?;

        let mut answer: Value = serde_json::from_str(&line).ok()?;

        // a request that only returns one thing says its name again
        Some(answer["Ok"][what].take())
    };

    answer().unwrap_or_default()
}

/// Everything that happens in niri, a line each. The first ones say how things are.
pub fn niri_events() -> impl Iterator<Item = String> {
    to_niri("\"EventStream\"").into_iter().flat_map(|stream| stream.lines().map_while(Result::ok))
}

/// Has niri do something and waits until it has.
pub fn niri_do(action: &Value) {
    let done = || {
        let mut stream = to_niri(&serde_json::json!({ "Action": action }).to_string())?;

        stream.get_ref().set_read_timeout(Some(PATIENCE)).ok()?;

        stream.read_line(&mut String::new()).ok()
    };

    done();
}

fn to_niri(request: &str) -> Option<BufReader<UnixStream>> {
    let mut stream = UnixStream::connect(env::var_os("NIRI_SOCKET")?).ok()?;

    stream.write_all(format!("{request}\n").as_bytes()).ok()?;

    Some(BufReader::new(stream))
}

/// Null when it does not answer.
pub fn sway(what: Sway) -> Value {
    let answer = || {
        let mut stream = to_sway(what, "")?;

        serde_json::from_slice(&from_sway(&mut stream)?).ok()
    };

    answer().unwrap_or_default()
}

/// Has Sway do something and waits until it has.
pub fn sway_do(command: &str) {
    let done = || {
        let mut stream = to_sway(Sway::Command, command)?;

        stream.set_read_timeout(Some(PATIENCE)).ok()?;

        from_sway(&mut stream)
    };

    done();
}

/// Says each time that something of these kinds has happened.
pub fn sway_events(kinds: &str) -> impl Iterator<Item = ()> {
    let mut stream = to_sway(Sway::Subscribe, kinds);

    // the first message only says that it listens
    if let Some(open) = &mut stream
        && from_sway(open).is_none()
    {
        stream = None;
    }

    std::iter::from_fn(move || from_sway(stream.as_mut()?).map(|_| ()))
}

const MAGIC: &[u8] = b"i3-ipc";

fn to_sway(what: Sway, text: &str) -> Option<UnixStream> {
    let mut stream = UnixStream::connect(env::var_os("SWAYSOCK")?).ok()?;

    let head = [text.len() as u32, what as u32].map(u32::to_ne_bytes).concat();

    stream.write_all(&[MAGIC, &head, text.as_bytes()].concat()).ok()?;

    Some(stream)
}

fn from_sway(stream: &mut impl Read) -> Option<Vec<u8>> {
    let mut head = [0; MAGIC.len() + 8];

    stream.read_exact(&mut head).ok()?;

    let length = head[MAGIC.len()..].first_chunk().map(|bytes| u32::from_ne_bytes(*bytes))?;

    let mut text = vec![0; length as usize];

    stream.read_exact(&mut text).ok()?;

    Some(text)
}

/// One thing Hyprland tells, like `clients`. Null when it does not answer.
pub fn hyprland(what: &str) -> Value {
    let answer = || {
        let mut stream = UnixStream::connect(in_hyprland(".socket.sock")).ok()?;

        stream.write_all(format!("j/{what}").as_bytes()).ok()?;

        let mut text = Vec::new();

        stream.read_to_end(&mut text).ok()?;

        serde_json::from_slice(&text).ok()
    };

    answer().unwrap_or_default()
}

/// Everything that happens in Hyprland, a line each.
pub fn hyprland_events() -> impl Iterator<Item = String> {
    let stream = UnixStream::connect(in_hyprland(".socket2.sock")).ok();

    stream.into_iter().flat_map(|stream| BufReader::new(stream).lines().map_while(Result::ok))
}

fn in_hyprland(name: &str) -> PathBuf {
    PathBuf::from(env::var_os("XDG_RUNTIME_DIR").unwrap_or_default())
        .join("hypr")
        .join(env::var_os("HYPRLAND_INSTANCE_SIGNATURE").unwrap_or_default())
        .join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_of_sway_is_as_long_as_it_says() {
        let message = [MAGIC, &5_u32.to_ne_bytes(), &4_u32.to_ne_bytes(), b"{\"a\"}rest"].concat();

        assert_eq!(from_sway(&mut message.as_slice()).unwrap(), b"{\"a\"}");
        assert_eq!(from_sway(&mut &message[..16]), None);
    }
}
