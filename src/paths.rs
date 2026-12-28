//! Where the shell keeps its files, following the XDG variables.

use std::env;
use std::path::PathBuf;

const NAME: &str = "amend4";

fn base(variable: &str, fallback: &str) -> PathBuf {
    match env::var_os(variable) {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => home().join(fallback),
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

pub fn config_file() -> PathBuf {
    base("XDG_CONFIG_HOME", ".config").join(NAME).join("config.json")
}

pub fn state(name: &str) -> PathBuf {
    base("XDG_STATE_HOME", ".local/state").join(NAME).join(name)
}

pub fn cache(name: &str) -> PathBuf {
    base("XDG_CACHE_HOME", ".cache").join(NAME).join(name)
}

/// Files that are gone with the session, and that nobody else can read.
pub fn runtime(name: &str) -> PathBuf {
    match env::var_os("XDG_RUNTIME_DIR") {
        Some(path) if !path.is_empty() => PathBuf::from(path).join(NAME).join(name),
        _ => cache(name),
    }
}

pub fn fonts() -> PathBuf {
    base("XDG_DATA_HOME", ".local/share").join("fonts").join(NAME)
}

/// Turns a leading `~` into the home folder.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) => home().join(rest.trim_start_matches('/')),
        None => PathBuf::from(path),
    }
}
