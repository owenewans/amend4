//! Where the shell keeps its files, following the XDG variables.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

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

/// Moves a file or a folder to the trash, where file managers can bring it back from.
pub fn trash(path: &Path) -> io::Result<()> {
    let trash = base("XDG_DATA_HOME", ".local/share").join("Trash");

    let (files, info) = (trash.join("files"), trash.join("info"));

    fs::create_dir_all(&files)?;
    fs::create_dir_all(&info)?;

    let name = path.file_name().unwrap_or_default().to_string_lossy();

    let free = (1..).map(|count| if count == 1 { name.to_string() } else { format!("{count} {name}") });

    let name = free.into_iter().find(|name| files.join(name).symlink_metadata().is_err()).unwrap_or_default();

    let about = info.join(format!("{name}.trashinfo"));

    // whatever is no plain letter is written as a number, as the trash wants it
    let from: String = path
        .to_string_lossy()
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect();

    let time = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");

    fs::write(&about, format!("[Trash Info]\nPath={from}\nDeletionDate={time}\n"))?;

    fs::rename(path, files.join(&name)).inspect_err(|_| drop(fs::remove_file(&about)))
}

/// Turns a leading `~` into the home folder.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) => home().join(rest.trim_start_matches('/')),
        None => PathBuf::from(path),
    }
}
