//! The few requests the shell makes, all over HTTPS and all with a size limit.

use std::fs;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use serde_json::Value;
use ureq::Agent;

/// How long something small may take.
pub const SHORT: Duration = Duration::from_secs(20);

/// And a picture of twenty megabytes, also over a slow network.
pub const LONG: Duration = Duration::from_secs(300);

static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    Agent::config_builder()
        .timeout_global(Some(SHORT))
        .https_only(true)
        .user_agent("amend4")
        .build()
        .into()
});

pub fn json(url: &str) -> Option<Value> {
    let mut answer = AGENT.get(url).call().ok()?;

    answer.body_mut().with_config().limit(4 << 20).read_json().ok()
}

/// Downloads a file, replacing the target only once all of it has arrived.
pub fn download(url: &str, target: &Path, patience: Duration) -> bool {
    let request = AGENT.get(url).config().timeout_global(Some(patience)).timeout_connect(Some(SHORT)).build();

    let Ok(mut answer) = request.call() else {
        return false;
    };

    let Ok(bytes) = answer.body_mut().with_config().limit(64 << 20).read_to_vec() else {
        return false;
    };

    let Some(folder) = target.parent() else {
        return false;
    };

    let temporary = target.with_extension("part");

    fs::create_dir_all(folder).is_ok()
        && fs::write(&temporary, bytes).is_ok()
        && fs::rename(&temporary, target).is_ok()
}

pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => String::from(byte as char),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;

    while at < bytes.len() {
        let hex = bytes.get(at + 1..at + 3).and_then(|hex| std::str::from_utf8(hex).ok());

        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) if bytes[at] == b'%' => {
                decoded.push(byte);
                at += 3;
            }
            _ => {
                decoded.push(bytes[at]);
                at += 1;
            }
        }
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_round_trips() {
        assert_eq!(encode("a b/я"), "a%20b%2F%D1%8F");
        assert_eq!(decode(&encode("100% я & co")), "100% я & co");
        assert_eq!(decode("50%"), "50%");
    }
}
