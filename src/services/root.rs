//! Commands that only root may run.

use std::process::{Command, Stdio};

use crate::i18n::t;

/// Runs a command as root, when that is allowed without a password. Whether it went well.
pub fn run(command: &[&str]) -> bool {
    /// Neither may ask for a password, as there is nowhere to type it.
    const WAYS: [&[&str]; 2] = [&["doas", "-n"], &["sudo", "-n"]];

    // SAFETY: only asks for a number
    let is_root = unsafe { libc::geteuid() } == 0;

    if is_root {
        return went_well(command);
    }

    WAYS.into_iter().filter(|way| super::has(way[0])).any(|way| went_well(&[way, command].concat()))
}

pub fn ask(words: &[&str]) -> Result<(), String> {
    let output = Command::new("pkexec")
        .arg(crate::restart::program())
        .args(words)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| if super::has("pkexec") { error.to_string() } else { String::from(t("It takes the package polkit", "Нужен пакет polkit")) })?;

    match output.status.code() {
        Some(0) => Ok(()),
        Some(126 | 127) => Err(String::from(t("Not allowed", "Не разрешено"))),
        _ => Err(String::from(String::from_utf8_lossy(&output.stderr).lines().last().unwrap_or("").trim_start_matches("amend4: "))),
    }
}

fn went_well(words: &[&str]) -> bool {
    let mut command = Command::new(words[0]);

    command.args(&words[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());

    command.status().is_ok_and(|status| status.success())
}
