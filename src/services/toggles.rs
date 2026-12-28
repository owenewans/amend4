//! Switches that live outside the shell: staying awake and the power profile.

use std::time::Duration;

use amane::{Argument, Bus, Service};

use super::awake::Awake;
use super::notify::Note;
use super::root;
use crate::i18n::t;
use crate::services::held::shared;
use crate::ui::icons;

/// power-profiles-daemon and the one of TLP both go by this name.
const PROFILES: &str = "org.freedesktop.UPower.PowerProfiles";
const PROFILES_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

/// The profiles of TLP by the numbers it keeps them under.
const TLP: [&str; 3] = ["performance", "balanced", "power-saver"];

/// Which profile TLP has applied last.
const TLP_NOW: &str = "/run/tlp/last_pwr";

#[derive(Default)]
pub struct Toggles {
    /// Empty when nothing on this machine has profiles.
    pub profile: String,
    pub profiles: Vec<String>,

    awake: Option<Awake>,
}

shared!(Toggles);

impl Service for Toggles {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            let (profile, profiles) = by_daemon().or_else(by_tlp).unwrap_or_default();

            let toggles = Self::read();
            let changed = toggles.profile != profile || toggles.profiles != profiles;

            drop(toggles);

            if changed {
                let mut toggles = Self::write();

                toggles.profile = profile;
                toggles.profiles = profiles;
            }

            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

/// The profile in use and all there are, from whichever daemon there is.
fn by_daemon() -> Option<(String, Vec<String>)> {
    let property = |name: &str| Bus::system().property(PROFILES, PROFILES_PATH, PROFILES, name);

    let profile = String::from(property("ActiveProfile").text());

    let profiles = property("Profiles").list().iter().map(|profile| String::from(profile.get("Profile").text())).collect();

    (!profile.is_empty()).then_some((profile, profiles))
}

/// The same from TLP alone, which has a daemon for this only since 1.9.
fn by_tlp() -> Option<(String, Vec<String>)> {
    let count = if tlp_saves()? { TLP.len() } else { 2 };

    let profile = tlp_profile(&std::fs::read_to_string(TLP_NOW).ok()?)?;

    Some((String::from(profile), TLP[..count].iter().copied().map(String::from).collect()))
}

/// Whether TLP knows all three profiles, or nothing when there is no TLP. The older ones have one
/// for the mains and one for the battery.
fn tlp_saves() -> Option<bool> {
    let script = std::fs::read(super::find("tlp")?).ok()?;

    Some(String::from_utf8_lossy(&script).contains(TLP[2]))
}

/// Its file has the number of the profile first, and what the power comes from after that.
fn tlp_profile(text: &str) -> Option<&'static str> {
    TLP.get(text.split_whitespace().next()?.parse::<usize>().ok()?).copied()
}

fn change_tlp(profile: &str) {
    let command = match tlp_saves() {
        Some(true) => profile,
        _ if profile == TLP[0] => "ac",
        _ => "bat",
    };

    if root::run(&["tlp", command]) {
        return;
    }

    let body = t(
        "It takes tlp-pd, or doas or sudo that may run tlp without a password",
        "Нужен tlp-pd, либо doas или sudo должны запускать tlp без пароля",
    );

    Note::new(t("TLP did not change the power mode", "TLP не сменил режим питания"), body).symbol(icons::BALANCE).send();
}

impl Toggles {
    pub fn awake(&self) -> bool {
        self.awake.is_some()
    }
}

pub fn toggle_awake() {
    // the compositor answers before this is through, and drawing does not wait for that
    std::thread::spawn(|| {
        if Toggles::write().awake.take().is_some() {
            return;
        }

        match Awake::new(|| Toggles::write().awake = None) {
            Ok(awake) => Toggles::write().awake = Some(awake),
            Err(problem) => {
                eprintln!("amend4: the screen cannot be kept on: {problem}");

                let title = t("The screen cannot be kept on", "Экран не удержать включённым");

                Note::new(title, t("The compositor does not support it", "Композитор этого не умеет")).symbol(icons::COFFEE).send();
            }
        }
    });
}

/// Moves on to the next power profile.
pub fn next_profile() {
    let mut toggles = Toggles::write();

    let Some(at) = toggles.profiles.iter().position(|profile| *profile == toggles.profile) else {
        return;
    };

    let next = toggles.profiles[(at + 1) % toggles.profiles.len()].clone();

    toggles.profile.clone_from(&next);

    std::thread::spawn(move || {
        if by_daemon().is_some() {
            Bus::system().set_property(PROFILES, PROFILES_PATH, PROFILES, "ActiveProfile", Argument::from(next));
        } else {
            change_tlp(&next);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::tlp_profile;

    #[test]
    fn the_file_of_tlp_starts_with_its_profile() {
        assert_eq!(tlp_profile("0 0\n"), Some("performance"));
        assert_eq!(tlp_profile("2 1"), Some("power-saver"));

        // nothing has been applied yet
        assert_eq!(tlp_profile("255 128"), None);
        assert_eq!(tlp_profile(""), None);
    }
}
