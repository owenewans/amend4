//! Switches that live outside the shell: staying awake, a warmer screen, the power profile.

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use amane::{Argument, Bus, Service};
use crate::services::held::shared;

const PROFILES: &str = "org.freedesktop.UPower.PowerProfiles";
const PROFILES_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

#[derive(Default)]
pub struct Toggles {
    /// Empty when the power profile service is not running.
    pub profile: String,
    pub profiles: Vec<String>,

    awake: Option<Child>,
    warm: Option<Child>,
}

shared!(Toggles);

impl Service for Toggles {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        loop {
            let bus = Bus::system();

            let property = |name: &str| bus.property(PROFILES, PROFILES_PATH, PROFILES, name);

            let profile = String::from(property("ActiveProfile").text());

            let profiles: Vec<String> =
                property("Profiles").list().iter().map(|profile| String::from(profile.get("Profile").text())).collect();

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

impl Toggles {
    pub fn awake(&self) -> bool {
        self.awake.is_some()
    }

    pub fn warm(&self) -> bool {
        self.warm.is_some()
    }
}

fn flip(child: &mut Option<Child>, mut command: Command) {
    if let Some(mut running) = child.take() {
        let _ = running.kill();
        let _ = running.wait();

        return;
    }

    *child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
}

pub fn toggle_awake() {
    let mut command = Command::new(super::inhibitor());

    command.args(["--what=idle:sleep", "--who=amend4", "--why=Keep awake", "sleep", "infinity"]);

    flip(&mut Toggles::write().awake, command);
}

/// The first installed program that can warm the screen up.
pub fn warm_program() -> Option<(&'static str, &'static [&'static str])> {
    const PROGRAMS: [(&str, &[&str]); 3] = [
        ("hyprsunset", &["-t", "4200"]),
        ("wlsunset", &["-t", "4200", "-T", "4201", "-s", "00:00", "-S", "23:59"]),
        ("gammastep", &["-P", "-O", "4200"]),
    ];

    PROGRAMS.into_iter().find(|(program, _)| super::has(program))
}

pub fn toggle_warm() {
    let Some((program, arguments)) = warm_program() else {
        return;
    };

    let mut command = Command::new(program);

    command.args(arguments);

    flip(&mut Toggles::write().warm, command);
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
        Bus::system().set_property(PROFILES, PROFILES_PATH, PROFILES, "ActiveProfile", Argument::from(next));
    });
}

/// Stops the helpers, so none outlives the shell.
pub fn stop() {
    let mut toggles = Toggles::write();

    for child in [toggles.awake.take(), toggles.warm.take()].into_iter().flatten() {
        let mut child = child;

        let _ = child.kill();
        let _ = child.wait();
    }
}
