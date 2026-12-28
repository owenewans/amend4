//! Commands that only root may run.

use std::process::{Command, Stdio};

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

fn went_well(words: &[&str]) -> bool {
    let mut command = Command::new(words[0]);

    command.args(&words[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());

    command.status().is_ok_and(|status| status.success())
}
