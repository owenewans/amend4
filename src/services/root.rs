//! Commands that only root may run.

use std::fs;
use std::process::{Command, Stdio};

use super::{find, has, quote};
use crate::i18n::t;
use crate::paths;

/// Neither may ask for a password, as there is nowhere to type it.
const WAYS: [&[&str]; 2] = [&["doas", "-n"], &["sudo", "-n"]];

/// Runs a command as root, when that is allowed without a password. Whether it went well.
pub fn run(command: &[&str]) -> bool {
    // SAFETY: only asks for a number
    let is_root = unsafe { libc::geteuid() } == 0;

    if is_root {
        return went_well(command);
    }

    WAYS.into_iter().filter(|way| has(way[0])).any(|way| went_well(&[way, command].concat()))
}

/// Runs amend4 itself as root and waits for the end. Where a password is needed, it is asked for by
/// the agent of polkit, or else in a terminal. What went wrong comes back.
pub fn ask(words: &[&str]) -> Result<(), String> {
    let program = crate::restart::program().to_string_lossy().into_owned();

    let whole = [&[program.as_str()], words].concat();

    for way in WAYS.into_iter().filter(|way| has(way[0])) {
        if let Some(result) = tried(&[way, &whole].concat(), |_, said| !said.starts_with(&format!("{}:", way[0]))) {
            return result;
        }
    }

    // without an agent it would ask in the terminal the shell was started from, where nobody looks
    let by_polkit = ["pkexec", "--disable-internal-agent"];

    if has("pkexec")
        && let Some(result) = tried(&[&by_polkit, whole.as_slice()].concat(), |code, _| code != 127)
    {
        return result;
    }

    in_terminal(&whole)
}

/// None when it was not even allowed to run, which the code or the words at the end tell.
fn tried(words: &[&str], has_run: impl Fn(i32, &str) -> bool) -> Option<Result<(), String>> {
    let output = Command::new(words[0]).args(&words[1..]).stdin(Stdio::null()).output().ok()?;

    let code = output.status.code().unwrap_or(1);
    let said = last_line(&output.stderr);

    if code == 0 {
        return Some(Ok(()));
    }

    if !has_run(code, &said) {
        return None;
    }

    Some(Err(if words[0] == "pkexec" && code == 126 { String::from(t("Not allowed", "Не разрешено")) } else { said }))
}

fn last_line(words: &[u8]) -> String {
    String::from(String::from_utf8_lossy(words).lines().last().unwrap_or("").trim_start_matches("amend4: "))
}

/// Opens a terminal where doas or sudo ask for the password.
fn in_terminal(words: &[&str]) -> Result<(), String> {
    /// How each of them is told what to run.
    const TERMINALS: [(&str, &[&str]); 8] = [
        ("kitty", &[]),
        ("alacritty", &["-e"]),
        ("foot", &[]),
        ("ghostty", &["-e"]),
        ("wezterm", &["start", "--always-new-process", "--"]),
        ("konsole", &["-e"]),
        ("gnome-terminal", &["--wait", "--"]),
        ("xterm", &["-e"]),
    ];

    let command = words.iter().map(|word| quote(word)).collect::<Vec<_>>().join(" ");

    let way = ["doas", "sudo"].into_iter().find(|way| has(way));
    let terminal = TERMINALS.into_iter().find(|(name, _)| find(name).is_some());

    let (Some(way), Some((terminal, options))) = (way, terminal) else {
        return Err(format!("{}: {command}", t("Run this as root", "Выполните от root")));
    };

    let (said, done) = (paths::runtime("root-said"), paths::runtime("root-done"));

    if let Some(folder) = said.parent() {
        let _ = fs::create_dir_all(folder);
    }

    let _ = fs::remove_file(&done);

    // what it asks goes to the terminal, and what it complains about comes back here
    let script = format!("{way} {command} 2> {} && : > {}", quote(&said.to_string_lossy()), quote(&done.to_string_lossy()));

    let ended = Command::new(terminal).args(options).args(["sh", "-c", &script]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();

    let went_well = ended.is_ok() && done.is_file();
    let words = fs::read(&said).unwrap_or_default();

    let _ = fs::remove_file(said);
    let _ = fs::remove_file(done);

    if went_well {
        return Ok(());
    }

    let words = last_line(&words);

    Err(if words.is_empty() || words.starts_with(way) { String::from(t("Not allowed", "Не разрешено")) } else { words })
}

fn went_well(words: &[&str]) -> bool {
    let mut command = Command::new(words[0]);

    command.args(&words[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());

    command.status().is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_told_from_an_error() {
        let refused = |_: i32, said: &str| !said.starts_with("doas:");

        assert_eq!(tried(&["true"], refused), Some(Ok(())));
        assert_eq!(tried(&["sh", "-c", "echo 'doas: Authentication required' >&2; exit 1"], refused), None);
        assert_eq!(tried(&["sh", "-c", "echo one >&2; echo 'amend4: no greetd' >&2; exit 1"], refused), Some(Err(String::from("no greetd"))));
        assert_eq!(tried(&["/does/not/exist"], refused), None);
    }
}
