use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::fs::{PermissionsExt, chown};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use crate::services::account;
use crate::services::greet::{DONE, FOLDER, LINK, PROGRAMS, SHOWN, UNIT};
use crate::services::{find, finger, keyring, updates};

const UNITS: &str = "/etc/systemd/system";
const BEFORE: &str = "before";
const USER: &str = "greeter";

const SCRIPT: &str = r#"#!/bin/sh
export HOME=@FOLDER@/home
export XDG_CONFIG_HOME=@FOLDER@/profile
export XDG_STATE_HOME="$HOME/state" XDG_CACHE_HOME="$HOME/cache" XDG_DATA_HOME="$HOME/data"
export XDG_CURRENT_DESKTOP=Hyprland XDG_SESSION_TYPE=wayland

rm -f "$HOME/@SHOWN@" "$HOME/@DONE@" "$HOME/over"

for screen in @SCREENS@; do
    grep -qsx connected /sys/class/drm/card*-"$screen"/status && export AMEND4_SCREENS=known
done

Hyprland --config @PROGRAMS@/greeter.lua > "$HOME/hyprland.log" 2>&1 &
screen=$!

waited=0

while kill -0 "$screen" 2> /dev/null; do
    [ -e "$HOME/@SHOWN@" ] || waited=$((waited + 1))

    if [ -e "$HOME/over" ] || [ "$waited" -gt 150 ]; then
        kill "$screen"
        (sleep 5; kill -9 "$screen" 2> /dev/null) &
        break
    fi

    sleep 0.2
done

wait "$screen"

[ -e "$HOME/@DONE@" ] && exit 0

exec agreety --cmd '@SESSION@'
"#;

const SCREEN: &str = r#"hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })
@MONITORS@
hl.config({
    input = { kb_layout = "@LAYOUT@", kb_variant = "@VARIANT@", kb_options = "@OPTIONS@" },
    misc = {
        disable_hyprland_logo = true,
        disable_splash_rendering = true,
        disable_watchdog_warning = true,
        allow_session_lock_restore = true,
        background_color = 0xff000000,
    },
    animations = { enabled = false },
    ecosystem = { no_update_news = true, no_donation_nag = true },
})

hl.on("hyprland.start", function()
    hl.exec_cmd("@PROGRAMS@/amend4 greet > @FOLDER@/home/amend4.log 2>&1; touch @FOLDER@/home/over")
end)
"#;

const GREETD: &str = r#"[terminal]
vt = 1

[general]
service = "@SERVICE@"

[default_session]
command = "@PROGRAMS@/greeter"
user = "@USER@"
"#;

const SERVICE: &str = r"[Unit]
Description=Login screen of amend4
After=systemd-user-sessions.service plymouth-quit-wait.service getty@tty1.service
Conflicts=getty@tty1.service

[Service]
Type=simple
ExecStart=@GREETD@ --config @PROGRAMS@/greetd.toml
IgnoreSIGPIPE=no
SendSIGHUP=yes
TimeoutStopSec=30s
KeyringMode=shared
Restart=always
RestartSec=1
StartLimitBurst=5
StartLimitInterval=30

[Install]
Alias=display-manager.service
";

pub fn run(words: &[String]) -> ExitCode {
    told(match words.first().map(String::as_str) {
        Some("on") => on(&words[1..]),
        Some("off") => off(),
        _ => Err(String::from("usage: amend4 entrance on|off, as root")),
    })
}

pub fn finger(words: &[String]) -> ExitCode {
    told(match words {
        [word] if word == "on" || word == "off" => confirm(word == "on"),
        _ => Err(String::from("usage: amend4 finger on|off, as root")),
    })
}

pub fn keyring(words: &[String]) -> ExitCode {
    told(match words {
        [word] if word == "on" || word == "off" => keep(word == "on"),
        _ => Err(String::from("usage: amend4 keyring on|off, as root")),
    })
}

fn keep(on: bool) -> Result<(), String> {
    if !is_root() {
        return Err(String::from("only root can change what the login opens"));
    }

    if on && !Path::new(keyring::LIBRARY).exists() {
        install(keyring::PACKAGE)?;
    }

    keyring::rules(Path::new("/"), on).iter().try_for_each(|(path, text)| write(path, text, 0o644))
}

fn install(package: &str) -> Result<(), String> {
    if find("pacman").is_none() {
        return Err(format!("install the package {package} first"));
    }

    let output = Command::new("pacman").args(["-S", "--needed", "--noconfirm", package]).stdin(Stdio::null()).output().map_err(says("pacman"))?;

    if output.status.success() {
        return Ok(());
    }

    let said = String::from_utf8_lossy(&output.stderr);

    eprintln!("{said}");

    Err(format!("pacman could not install {package}"))
}

fn confirm(on: bool) -> Result<(), String> {
    const RULES: &str = "/etc/pam.d/polkit-1";

    if !is_root() {
        return Err(String::from("only root can change who may confirm"));
    }

    match finger::let_confirm(Path::new("/"), on)? {
        Some(rules) => write(Path::new(RULES), &rules, 0o644),
        None if Path::new(RULES).exists() => fs::remove_file(RULES).map_err(says(RULES)),
        None => Ok(()),
    }
}

fn told(done: Result<(), String>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("amend4: {error}");

            ExitCode::FAILURE
        }
    }
}

fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

fn asker() -> Option<u32> {
    ["PKEXEC_UID", "SUDO_UID"].iter().find_map(|name| std::env::var(name).ok()?.parse().ok()).filter(|number| *number > 0)
}

fn plain(word: &str) -> Result<&str, String> {
    let is_plain = word.chars().all(|sign| sign.is_ascii_alphanumeric() || "_-,:()+".contains(sign));

    if is_plain { Ok(word) } else { Err(format!("{word} is no keyboard layout")) }
}

fn screens(words: &[String]) -> Result<(String, String), String> {
    let mut names = Vec::new();
    let mut lines = String::new();
    let mut away = String::new();

    let is_number = |text: &str| text.parse::<f64>().is_ok_and(f64::is_finite) && text.chars().all(|sign| sign.is_ascii_digit() || "-.".contains(sign));

    for word in words {
        let wrong = || format!("{word} is no screen");

        let (name, rest) = word.split_once(',').ok_or_else(wrong)?;

        if name.is_empty() || !name.chars().all(|sign| sign.is_ascii_alphanumeric() || sign == '-') {
            return Err(wrong());
        }

        if rest == "off" {
            away.push_str(&format!("    hl.monitor({{ output = \"{name}\", disabled = true }})\n"));

            continue;
        }

        let parts: Vec<&str> = rest.split(',').collect();

        let [mode, place, scale, turned] = parts[..] else {
            return Err(wrong());
        };

        if ![mode, place].iter().all(|part| part.split(['x', '@']).all(is_number)) || !is_number(scale) || !is_number(turned) {
            return Err(wrong());
        }

        names.push(name);

        lines.push_str(&format!(
            "hl.monitor({{ output = \"{name}\", mode = \"{mode}\", position = \"{place}\", scale = {scale}, transform = {turned} }})\n"
        ));
    }

    if !away.is_empty() {
        lines.push_str(&format!("\nif os.getenv(\"AMEND4_SCREENS\") == \"known\" then\n{away}end\n"));
    }

    Ok((names.join(" "), lines))
}

fn filled(text: &str, values: &[(&str, &str)]) -> String {
    let known = [("@FOLDER@", FOLDER), ("@PROGRAMS@", PROGRAMS), ("@SHOWN@", SHOWN), ("@DONE@", DONE), ("@USER@", USER)];

    known.iter().chain(values).fold(String::from(text), |text, (name, value)| text.replace(name, value))
}

fn says(what: &str) -> impl Fn(io::Error) -> String + '_ {
    move |error| format!("{what}: {error}")
}

fn write(path: &Path, text: &str, mode: u32) -> Result<(), String> {
    let what = path.to_string_lossy();

    let part = path.with_extension("part");

    fs::write(&part, text)
        .and_then(|()| fs::set_permissions(&part, fs::Permissions::from_mode(mode)))
        .and_then(|()| fs::rename(&part, path))
        .map_err(says(&what))
}

fn systemctl(words: &[&str]) -> Result<String, String> {
    let output = Command::new("systemctl").args(words).stdin(Stdio::null()).output().map_err(says("systemctl"))?;

    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }

    Err(String::from_utf8_lossy(&output.stderr).lines().last().unwrap_or("systemctl failed").to_string())
}

fn number(user: &str) -> Option<(u32, u32)> {
    let name = CString::new(user).ok()?;

    let entry = unsafe { libc::getpwnam(name.as_ptr()) };

    if entry.is_null() { None } else { Some(unsafe { ((*entry).pw_uid, (*entry).pw_gid) }) }
}

fn on(words: &[String]) -> Result<(), String> {
    if !is_root() {
        return Err(String::from("only root can change the login screen"));
    }

    let owner = asker().ok_or("nobody has asked for it, start it with pkexec")?;

    account::entry(owner).ok_or("who asked for it is not known here")?;

    let word = |place: usize| plain(words.get(place).map_or("", String::as_str));

    let layout = [("@LAYOUT@", word(0)?), ("@VARIANT@", word(1)?), ("@OPTIONS@", word(2)?)];

    let layout = layout.map(|(name, value)| (name, if name == "@LAYOUT@" && value.is_empty() { "us" } else { value }));

    let (names, monitors) = screens(words.get(3..).unwrap_or_default())?;

    let greetd = find("greetd").ok_or("greetd is not installed")?;

    for program in ["Hyprland", "agreety"] {
        find(program).ok_or_else(|| format!("{program} is not installed"))?;
    }

    if systemctl(&["get-default"])? != "graphical.target" {
        return Err(String::from("this system starts without a login screen"));
    }

    let (greeter, group) = match number(USER) {
        Some(known) => known,
        None => {
            let made = Command::new("useradd").args(["--system", "--user-group", "--home-dir", "/", "--shell", "/usr/bin/nologin", USER]).status();

            if !made.is_ok_and(|status| status.success()) {
                return Err(String::from("the user greeter could not be made"));
            }

            number(USER).ok_or("the user greeter could not be made")?
        }
    };

    let programs = Path::new(PROGRAMS);
    let folder = Path::new(FOLDER);

    for (path, owner, group, mode) in [
        (programs.to_path_buf(), 0, 0, 0o755),
        (folder.to_path_buf(), 0, 0, 0o755),
        (folder.join("home"), greeter, group, 0o700),
        (folder.join("profile"), owner, group, 0o755),
    ] {
        fs::create_dir_all(&path)
            .and_then(|()| chown(&path, Some(owner), Some(group)))
            .and_then(|()| fs::set_permissions(&path, fs::Permissions::from_mode(mode)))
            .map_err(says(&path.to_string_lossy()))?;
    }

    let part = programs.join("amend4.part");

    fs::copy("/proc/self/exe", &part)
        .and_then(|_| fs::set_permissions(&part, fs::Permissions::from_mode(0o755)))
        .and_then(|()| fs::rename(&part, programs.join("amend4")))
        .map_err(says("amend4"))?;

    let session = if Path::new("/usr/bin/start-hyprland").is_file() { "start-hyprland" } else { "Hyprland" };
    let service = if Path::new("/etc/pam.d/greetd").is_file() { "greetd" } else { "login" };

    write(&programs.join("greeter"), &filled(SCRIPT, &[("@SESSION@", session), ("@SCREENS@", &names)]), 0o755)?;
    write(&programs.join("greeter.lua"), &filled(&filled(SCREEN, &layout), &[("@MONITORS@", &monitors)]), 0o644)?;
    write(&programs.join("greetd.toml"), &filled(GREETD, &[("@SERVICE@", service)]), 0o644)?;
    write(&Path::new(UNITS).join(UNIT), &filled(SERVICE, &[("@GREETD@", &greetd.to_string_lossy())]), 0o644)?;

    let before = fs::read_link(LINK).ok().and_then(|unit| Some(unit.file_name()?.to_str()?.to_string())).unwrap_or_default();

    if before != UNIT {
        write(&folder.join(BEFORE), &before, 0o644)?;
    }

    systemctl(&["daemon-reload"])?;

    if let Err(error) = systemctl(&["enable", "--force", UNIT]) {
        if !before.is_empty() && before != UNIT {
            let _ = systemctl(&["enable", "--force", &before]);
        }

        return Err(error);
    }

    write(&programs.join("version"), &updates::version(), 0o644)
}

fn off() -> Result<(), String> {
    if !is_root() {
        return Err(String::from("only root can change the login screen"));
    }

    let before = fs::read_to_string(Path::new(FOLDER).join(BEFORE)).unwrap_or_default();

    let is_unit = before.ends_with(".service") && !before.contains('/') && before != UNIT;

    systemctl(&["disable", UNIT])?;

    if is_unit {
        systemctl(&["enable", "--force", &before])?;
    }

    if systemctl(&["is-active", "--quiet", UNIT]).is_ok() {
        return fs::remove_dir_all(Path::new(FOLDER).join("profile")).map_err(says(FOLDER));
    }

    fs::remove_file(Path::new(UNITS).join(UNIT)).map_err(says(UNIT))?;

    for folder in [PROGRAMS, FOLDER] {
        fs::remove_dir_all(folder).map_err(says(folder))?;
    }

    systemctl(&["daemon-reload"]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_but_a_layout_gets_into_the_settings() {
        for word in ["us,ru", "grp:alt_shift_toggle", "phonetic,", "", "us(intl)"] {
            assert_eq!(plain(word), Ok(word));
        }

        for word in ["us\" })", "us\nhl.exec_cmd", "a b", "$(id)", "\\"] {
            assert!(plain(word).is_err(), "{word}");
        }
    }

    #[test]
    fn screens_stay_where_they_are() {
        let words = |list: &[&str]| list.iter().map(|word| String::from(*word)).collect::<Vec<_>>();

        let (names, lines) = screens(&words(&["DVI-D-1,off", "DP-1,2560x1440@179.998,0x-200,1.2500,1"])).unwrap();

        assert_eq!(names, "DP-1");
        assert!(lines.starts_with("hl.monitor({ output = \"DP-1\", mode = \"2560x1440@179.998\", position = \"0x-200\", scale = 1.2500, transform = 1 })\n"));
        assert!(lines.contains("== \"known\" then\n    hl.monitor({ output = \"DVI-D-1\", disabled = true })\nend"));

        for word in ["DP-1", "D\" })os.exit(),off", "DP-1,1x1,0x0,1", "DP-1,1x1,0x0,os.exit(),0", "$(id),off", "DP-1,inf,0x0,1,0", ",off"] {
            assert!(screens(&words(&[word])).is_err(), "{word}");
        }

        assert_eq!(screens(&[]).unwrap(), (String::new(), String::new()));
    }

    #[test]
    fn nothing_is_left_to_fill_in() {
        let layout = [("@LAYOUT@", "us,ru"), ("@VARIANT@", ""), ("@OPTIONS@", "grp:alt_shift_toggle")];

        for text in [
            filled(SCRIPT, &[("@SESSION@", "start-hyprland"), ("@SCREENS@", "DP-1")]),
            filled(&filled(SCREEN, &layout), &[("@MONITORS@", "")]),
            filled(GREETD, &[("@SERVICE@", "greetd")]),
            filled(SERVICE, &[("@GREETD@", "/usr/bin/greetd")]).replace("getty@tty1.service", ""),
        ] {
            assert!(!text.contains('@'), "{text}");
        }
    }
}
