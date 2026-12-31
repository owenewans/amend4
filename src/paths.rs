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

/// The settings of other programs.
pub fn settings(name: &str) -> PathBuf {
    base("XDG_CONFIG_HOME", ".config").join(name)
}

pub fn data(name: &str) -> PathBuf {
    base("XDG_DATA_HOME", ".local/share").join(name)
}

/// The folders in this variable, or the usual ones.
pub fn folders(variable: &str, usual: &str) -> Vec<PathBuf> {
    let set = env::var(variable).unwrap_or_default();

    (if set.is_empty() { usual } else { &set }).split(':').map(PathBuf::from).collect()
}

pub fn state(name: &str) -> PathBuf {
    base("XDG_STATE_HOME", ".local/state").join(NAME).join(name)
}

pub fn cache(name: &str) -> PathBuf {
    base("XDG_CACHE_HOME", ".cache").join(NAME).join(name)
}

pub fn stated(name: &str) -> PathBuf {
    base("XDG_STATE_HOME", ".local/state").join(name)
}

pub fn cached(name: &str) -> PathBuf {
    base("XDG_CACHE_HOME", ".cache").join(name)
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

/// Where flatpak puts what its programs show to the system.
pub fn flatpaks() -> [PathBuf; 2] {
    [base("XDG_DATA_HOME", ".local/share").join("flatpak/exports/share"), PathBuf::from("/var/lib/flatpak/exports/share")]
}

/// The folders with the programs and icons of the system, with those of flatpak in them.
///
/// Flatpak adds them itself in a script for login shells. Where the session is started by something
/// else, or by a shell that does not read that script, its programs would not be found.
fn with_flatpaks(known: &str, flatpaks: &[PathBuf]) -> String {
    let known = if known.is_empty() { "/usr/local/share:/usr/share" } else { known };

    let has = |folder: &Path| known.split(':').any(|known| Path::new(known) == folder);

    let missing = flatpaks.iter().filter(|folder| !has(folder)).map(|folder| folder.to_string_lossy().into_owned());

    missing.chain([String::from(known)]).collect::<Vec<_>>().join(":")
}

/// Has to run before there is a second thread.
pub fn find_flatpaks() {
    let folders = with_flatpaks(&env::var("XDG_DATA_DIRS").unwrap_or_default(), &flatpaks());

    // SAFETY: the first thing the shell does, so nobody else reads the variables now
    unsafe { env::set_var("XDG_DATA_DIRS", folders) }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatpaks_are_added_once() {
        let flatpaks = [PathBuf::from("/home/me/flatpak/share"), PathBuf::from("/var/flatpak/share")];

        assert_eq!(with_flatpaks("", &flatpaks), "/home/me/flatpak/share:/var/flatpak/share:/usr/local/share:/usr/share");
        assert_eq!(with_flatpaks("/usr/share:/var/flatpak/share/", &flatpaks), "/home/me/flatpak/share:/usr/share:/var/flatpak/share/");
    }
}
