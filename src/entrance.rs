//! Turning the login screen on and off, which only root may do: `amend4 entrance on|off`.
//!
//! greetd runs it, on top of the compositor that was in use when it was turned on. Root writes every
//! file here, and what comes from the user gets into them only after it was looked at. The settings
//! and the wallpaper are copied by the shell itself, into a folder that is its own.

use std::ffi::CString;
use std::fmt::Write;
use std::fs;
use std::io;
use std::os::unix::fs::{PermissionsExt, chown, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

use crate::services::{account, find};

pub const FOLDER: &str = "/var/lib/amend4-greeter";
pub const PROGRAMS: &str = "/usr/local/lib/amend4";

/// The login screen leaves these in its home: it was seen, and somebody has logged in.
pub const SHOWN: &str = "shown";
pub const DONE: &str = "done";

const NAME: &str = "amend4-greeter";
const UNIT: &str = "amend4-greeter.service";
const UNITS: &str = "/etc/systemd/system";
const LINK: &str = "/etc/systemd/system/display-manager.service";

/// What started the computer with a login screen before.
const BEFORE: &str = "before";
/// The start of the computer in which it was turned on.
const SINCE: &str = "since";

/// Other login screens, which would fight over the screen.
const OTHERS: [&str; 10] = ["greetd", "sddm", "lightdm", "gdm", "lxdm", "emptty", "slim", "xdm", "ly", "tbsm"];

/// Starts the compositor, and ends it when somebody has logged in or nothing was seen for too long.
const GREETER: &str = r#"#!/bin/sh
export HOME=@FOLDER@/home
export XDG_CONFIG_HOME=@FOLDER@/profile
export XDG_STATE_HOME="$HOME/state" XDG_CACHE_HOME="$HOME/cache" XDG_DATA_HOME="$HOME/data"
export XDG_CURRENT_DESKTOP=@DESKTOP@ XDG_SESSION_TYPE=wayland

if [ -z "$XDG_RUNTIME_DIR" ]; then
    export XDG_RUNTIME_DIR="$HOME/run"
    rm -rf "$XDG_RUNTIME_DIR"
    mkdir -m 700 "$XDG_RUNTIME_DIR"
fi

rm -f "$HOME/@SHOWN@" "$HOME/@DONE@" "$HOME/over"

# a screen only stays off while one that should be on is plugged in
config=@PROGRAMS@/screen-any.@ENDING@

for screen in @SCREENS@; do
    grep -qsx connected /sys/class/drm/card*-"$screen"/status && config=@PROGRAMS@/screen-known.@ENDING@
done

@START@ "$config" > "$HOME/screen.log" 2>&1 &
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

# plain text is better than a black screen
command -v agreety > /dev/null && exec agreety --cmd '@PROGRAMS@/session @SESSION@'

exit 1
"#;

/// What the compositor runs. Each of them reads a longer command in its own way, so it is a file.
const SCREEN: &str = r#"#!/bin/sh
@PROGRAMS@/amend4 greet > "$HOME/amend4.log" 2>&1
touch "$HOME/over"
"#;

/// Where neither logind nor systemd prepare a session, this gives it what most programs need.
const SESSION: &str = r#"#!/bin/sh
if [ -z "$XDG_RUNTIME_DIR" ]; then
    folder=/tmp/run-$(id -u)
    mkdir -m 700 "$folder" 2> /dev/null

    # somebody else could have made it first
    if [ -O "$folder" ] && [ ! -L "$folder" ]; then
        chmod 700 "$folder"
        export XDG_RUNTIME_DIR="$folder"
    fi
fi

if [ -z "$DBUS_SESSION_BUS_ADDRESS" ] && [ ! -S "$XDG_RUNTIME_DIR/bus" ] && command -v dbus-run-session > /dev/null; then
    exec dbus-run-session -- "$@"
fi

exec "$@"
"#;

const GREETD: &str = r#"[terminal]
vt = @VT@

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

/// runit starts a service as soon as it is there, so this one waits for the next start.
const RUN: &str = r#"#!/bin/sh
exec 2>&1

[ "$(cat /proc/sys/kernel/random/boot_id)" = "$(cat @FOLDER@/@SINCE@)" ] && exec sleep infinity

for service in dbus elogind seatd; do
    [ -e "@SERVICES@/$service" ] || continue
    sv check "@SERVICES@/$service" > /dev/null || exit 1
done

# asked too early, dbus starts a second elogind, and the first one then hides the folder of the session
waited=0

while [ -e "@SERVICES@/elogind" ] && command -v dbus-send > /dev/null && [ "$waited" -lt 50 ]; do
    dbus-send --system --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
        org.freedesktop.DBus.NameHasOwner string:org.freedesktop.login1 2> /dev/null | grep -q true && break

    waited=$((waited + 1))
    sleep 0.2
done

rm -f @FOLDER@/home/@SHOWN@
touch @FOLDER@/started

exec @GREETD@ --config @PROGRAMS@/greetd.toml
"#;

/// The first terminals of runit still ask for a login, so one that shows nothing gives way to them.
const FINISH: &str = r#"#!/bin/sh
[ -e @FOLDER@/started ] || exec sleep 1

rm -f @FOLDER@/started

[ -e @FOLDER@/home/@SHOWN@ ] && exec sleep 1

chvt 1
sv down "@SERVICES@/@NAME@"
"#;

/// What starts and watches the services of a system.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Init {
    Systemd,
    Runit,
}

impl Init {
    fn find(root: &Path) -> Option<Self> {
        match () {
            () if root.join("run/systemd/system").is_dir() => Some(Self::Systemd),
            () if services(root).is_some() => Some(Self::Runit),
            () => None,
        }
    }
}

/// The folder with a link for every service that runit runs. Void and Artix have different ones.
fn services(root: &Path) -> Option<PathBuf> {
    ["var/service", "run/runit/service"].into_iter().map(|folder| root.join(folder)).find(|folder| folder.is_dir())
}

/// The folder with all services there are.
fn known_services(root: &Path) -> PathBuf {
    ["etc/runit/sv", "etc/sv"].into_iter().map(|folder| root.join(folder)).find(|folder| folder.is_dir()).unwrap_or_else(|| root.join("etc/sv"))
}

/// The compositors the login screen can run on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Base {
    Niri,
    Hyprland,
    Sway,
}

impl Base {
    const ALL: [Self; 3] = [Self::Niri, Self::Hyprland, Self::Sway];

    pub fn name(self) -> &'static str {
        match self {
            Self::Niri => "niri",
            Self::Hyprland => "Hyprland",
            Self::Sway => "sway",
        }
    }

    fn ending(self) -> &'static str {
        match self {
            Self::Niri => "kdl",
            // it tells its two languages apart by this
            Self::Hyprland => "lua",
            Self::Sway => "conf",
        }
    }

    fn start(self) -> &'static str {
        match self {
            Self::Niri => "niri --config",
            Self::Hyprland => "Hyprland --config",
            // on other cards it changes nothing
            Self::Sway => "sway --unsupported-gpu --config",
        }
    }

    /// What agreety starts when this shows nothing.
    fn session(self) -> &'static str {
        match self {
            Self::Niri => "niri --session",
            Self::Hyprland if Path::new("/usr/bin/start-hyprland").is_file() => "start-hyprland",
            Self::Hyprland => "Hyprland",
            Self::Sway => "sway",
        }
    }
}

/// The first of them that is installed.
pub fn any_base() -> Option<Base> {
    Base::ALL.into_iter().find(|base| find(base.name()).is_some())
}

/// A screen and how it is to be used, or that it is not.
#[derive(Clone, PartialEq, Debug)]
struct Output {
    name: String,
    on: Option<Mode>,
}

#[derive(Clone, PartialEq, Debug)]
struct Mode {
    /// Width, height and how many pictures a second, as in 2560x1440@179.998.
    size: String,
    place: (i32, i32),
    scale: f64,
    /// As Wayland counts them: quarters of a turn, and four more when it is mirrored.
    turned: usize,
}

const TURNS: [&str; 8] = ["normal", "90", "180", "270", "flipped", "flipped-90", "flipped-180", "flipped-270"];

impl Output {
    /// Reads `DP-1,2560x1440@179.998,0x-200,1.25,1` or `DP-1,off`. Nothing else gets through, as it
    /// ends up in files that are run.
    fn read(word: &str) -> Option<Self> {
        let (name, rest) = word.split_once(',')?;

        if name.is_empty() || !name.chars().all(|sign| sign.is_ascii_alphanumeric() || sign == '-') {
            return None;
        }

        let name = String::from(name);

        if rest == "off" {
            return Some(Self { name, on: None });
        }

        let parts: Vec<&str> = rest.split(',').collect();

        let [size, place, scale, turned] = parts[..] else {
            return None;
        };

        let (width, rest) = size.split_once('x')?;
        let (height, rate) = rest.split_once('@')?;
        let (x, y) = place.split_once('x')?;

        let whole = |text: &str| text.parse::<u32>().ok().filter(|number| *number > 0);
        let fine = |text: &str| text.parse::<f64>().ok().filter(|number| number.is_finite() && *number > 0.0);

        let on = Mode {
            size: format!("{}x{}@{:.3}", whole(width)?, whole(height)?, fine(rate)?),
            place: (x.parse().ok()?, y.parse().ok()?),
            scale: fine(scale)?,
            turned: turned.parse().ok().filter(|turned| *turned < TURNS.len())?,
        };

        Some(Self { name, on: Some(on) })
    }

    fn line(&self, base: Base) -> String {
        let name = &self.name;

        let Some(Mode { size, place: (x, y), scale, turned }) = &self.on else {
            return match base {
                Base::Niri => format!("output \"{name}\" {{ off; }}\n"),
                Base::Hyprland => format!("hl.monitor({{ output = \"{name}\", disabled = true }})\n"),
                Base::Sway => format!("output \"{name}\" disable\n"),
            };
        };

        let turn = TURNS[*turned];

        match base {
            Base::Niri => {
                format!("output \"{name}\" {{ mode \"{size}\"; scale {scale}; transform \"{turn}\"; position x={x} y={y}; }}\n")
            }
            Base::Hyprland => {
                format!("hl.monitor({{ output = \"{name}\", mode = \"{size}\", position = \"{x}x{y}\", scale = {scale}, transform = {turned} }})\n")
            }
            Base::Sway => format!("output \"{name}\" mode {size}Hz position {x} {y} scale {scale} transform {turn}\n"),
        }
    }
}

/// The settings of the compositor: the keyboard, the screens, and the one program it starts.
fn screen(base: Base, [layout, variant, options]: [&str; 3], outputs: &[&Output]) -> String {
    // without one niri takes the layout of the system
    let keyboard = if layout.is_empty() {
        String::new()
    } else {
        format!("input {{ keyboard {{ xkb {{ layout \"{layout}\"; variant \"{variant}\"; options \"{options}\"; }}; }}; }}\n")
    };

    let layout = if layout.is_empty() { "us" } else { layout };

    let run = filled("@PROGRAMS@/screen", &[]);

    let outputs: String = outputs.iter().map(|output| output.line(base)).collect();

    match base {
        Base::Niri => format!(
            "{keyboard}\
             hotkey-overlay {{ skip-at-startup; }}\n\
             animations {{ off; }}\n\
             {outputs}\
             spawn-at-startup \"{run}\"\n"
        ),
        Base::Hyprland => format!(
            "hl.monitor({{ output = \"\", mode = \"preferred\", position = \"auto\", scale = 1 }})\n\
             {outputs}\
             hl.config({{\n    \
                 input = {{ kb_layout = \"{layout}\", kb_variant = \"{variant}\", kb_options = \"{options}\" }},\n    \
                 misc = {{\n        \
                     disable_hyprland_logo = true,\n        \
                     disable_splash_rendering = true,\n        \
                     disable_watchdog_warning = true,\n        \
                     allow_session_lock_restore = true,\n        \
                     background_color = 0xff000000,\n    \
                 }},\n    \
                 animations = {{ enabled = false }},\n    \
                 ecosystem = {{ no_update_news = true, no_donation_nag = true }},\n\
             }})\n\
             hl.on(\"hyprland.start\", function() hl.exec_cmd(\"{run}\") end)\n"
        ),
        Base::Sway => {
            let mut text = format!("input type:keyboard xkb_layout \"{layout}\"\n");

            for (name, value) in [("xkb_variant", variant), ("xkb_options", options)] {
                if !value.is_empty() {
                    let _ = writeln!(text, "input type:keyboard {name} \"{value}\"");
                }
            }

            format!("{text}{outputs}exec {run}\n")
        }
    }
}

pub fn run(words: &[String]) -> ExitCode {
    let done = match words.first().map(String::as_str) {
        _ if !is_root() => Err(String::from("only root can change the login screen")),
        Some("on") => on(&words[1..]),
        Some("off") => off(),
        _ => Err(String::from("usage: amend4 entrance on|off, as root")),
    };

    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("amend4: {error}");

            ExitCode::FAILURE
        }
    }
}

fn is_root() -> bool {
    // SAFETY: only asks for a number
    unsafe { libc::geteuid() == 0 }
}

/// Whether the login screen comes up when the computer starts.
pub fn stands() -> bool {
    let root = Path::new("/");

    match Init::find(root) {
        Some(Init::Systemd) => fs::read_link(LINK).is_ok_and(|unit| unit.ends_with(UNIT)),
        Some(Init::Runit) => on_runit(root),
        None => false,
    }
}

fn on_runit(root: &Path) -> bool {
    services(root).is_some_and(|services| services.join(NAME).exists() && !services.join(NAME).join("down").exists())
}

/// What is missing here for a login screen.
pub fn missing() -> Option<&'static str> {
    match () {
        () if Init::find(Path::new("/")).is_none() => Some("systemd / runit"),
        () if find("greetd").is_none() => Some("greetd"),
        () if any_base().is_none() => Some("niri / Hyprland / Sway"),
        () => None,
    }
}

/// Whether the login screen is made from another amend4 than this one.
pub fn is_old() -> bool {
    let (kept, own) = (Path::new(PROGRAMS).join("amend4"), crate::restart::program());

    let size = |path: &Path| path.metadata().map(|data| data.len()).ok();

    size(&kept) != size(&own) || fs::read(kept).ok() != fs::read(own).ok()
}

/// The user that asked for it, whose settings the login screen takes.
fn asker() -> Option<u32> {
    let by_number = ["PKEXEC_UID", "SUDO_UID"].iter().find_map(|name| std::env::var(name).ok()?.parse().ok());

    by_number.or_else(|| Some(number(&std::env::var("DOAS_USER").ok()?)?.0)).filter(|number| *number > 0)
}

/// The numbers of a user and of their group.
fn number(user: &str) -> Option<(u32, u32)> {
    let name = CString::new(user).ok()?;

    // SAFETY: nothing else runs here that could ask for another user meanwhile
    let entry = unsafe { libc::getpwnam(name.as_ptr()) };

    // SAFETY: it points to an entry, or to nothing
    if entry.is_null() { None } else { Some(unsafe { ((*entry).pw_uid, (*entry).pw_gid) }) }
}

/// Lets a layout, a variant or options of the keyboard through, and nothing that could end the text
/// they stand in.
fn plain(word: &str) -> Result<&str, String> {
    let is_plain = word.chars().all(|sign| sign.is_ascii_alphanumeric() || "_-,:()+".contains(sign));

    if is_plain { Ok(word) } else { Err(format!("{word} is no keyboard layout")) }
}

fn filled(text: &str, values: &[(&str, &str)]) -> String {
    let known = [("@FOLDER@", FOLDER), ("@PROGRAMS@", PROGRAMS), ("@SHOWN@", SHOWN), ("@DONE@", DONE), ("@SINCE@", SINCE), ("@NAME@", NAME)];

    known.iter().chain(values).fold(String::from(text), |text, (name, value)| text.replace(name, value))
}

fn says(what: &str) -> impl Fn(io::Error) -> String + '_ {
    move |error| format!("{what}: {error}")
}

fn write(path: &Path, text: &str, mode: u32) -> Result<(), String> {
    let part = path.with_added_extension("part");

    fs::write(&part, text)
        .and_then(|()| fs::set_permissions(&part, fs::Permissions::from_mode(mode)))
        .and_then(|()| fs::rename(&part, path))
        .map_err(says(&path.to_string_lossy()))
}

/// Runs a command and gives what it says, or what it complains about.
fn told(program: &str, words: &[&str]) -> Result<String, String> {
    let output = Command::new(program).args(words).stdin(Stdio::null()).output().map_err(says(program))?;

    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }

    Err(String::from_utf8_lossy(&output.stderr).lines().last().unwrap_or(program).to_string())
}

/// The user the login screen runs as. Some packages of greetd bring one along.
fn greeter() -> Result<(&'static str, u32, u32), String> {
    let known = || ["_greeter", "greeter"].into_iter().find_map(|name| number(name).map(|(user, group)| (name, user, group)));

    if let Some(known) = known() {
        return Ok(known);
    }

    told("useradd", &["--system", "--user-group", "--home-dir", "/", "--shell", "/usr/bin/nologin", "greeter"])?;

    known().ok_or_else(|| String::from("the user greeter could not be made"))
}

fn on(words: &[String]) -> Result<(), String> {
    let root = Path::new("/");

    let init = Init::find(root).ok_or("the login screen takes systemd or runit")?;

    let owner = asker().ok_or("nobody has asked for it, start it with doas, sudo or pkexec")?;

    account::entry(owner).ok_or("who asked for it is not known here")?;

    let greetd = find("greetd").ok_or("greetd is not installed")?;

    let base = match words.first() {
        Some(wanted) => Base::ALL.into_iter().find(|base| base.name() == wanted).ok_or_else(|| format!("it cannot run on {wanted}"))?,
        None => any_base().ok_or("it takes niri, Hyprland or Sway")?,
    };

    if find(base.name()).is_none() {
        return Err(format!("{} is not installed for all users", base.name()));
    }

    let word = |place: usize| plain(words.get(place).map_or("", String::as_str));

    let keyboard = [word(1)?, word(2)?, word(3)?];

    let read = |word: &String| Output::read(word).ok_or_else(|| format!("{word} is no screen"));

    let outputs: Vec<Output> = words.get(4..).unwrap_or_default().iter().map(read).collect::<Result<_, _>>()?;

    if init == Init::Systemd && told("systemctl", &["get-default"])? != "graphical.target" {
        return Err(String::from("this system starts without a login screen"));
    }

    if init == Init::Runit
        && let Some(other) = other_screen(root)
    {
        return Err(format!("{other} is the login screen now, turn it off first"));
    }

    let (user, number, group) = greeter()?;

    let (programs, folder) = (Path::new(PROGRAMS), Path::new(FOLDER));

    for (path, owner, group, mode) in [
        (programs.to_path_buf(), 0, 0, 0o755),
        (folder.to_path_buf(), 0, 0, 0o755),
        (folder.join("home"), number, group, 0o700),
        (folder.join("profile"), owner, group, 0o755),
    ] {
        fs::create_dir_all(&path)
            .and_then(|()| chown(&path, Some(owner), Some(group)))
            .and_then(|()| fs::set_permissions(&path, fs::Permissions::from_mode(mode)))
            .map_err(says(&path.to_string_lossy()))?;
    }

    let part = programs.join("amend4.part");

    // the one that runs now, so the user cannot put another one in its place meanwhile
    fs::copy("/proc/self/exe", &part)
        .and_then(|_| fs::set_permissions(&part, fs::Permissions::from_mode(0o755)))
        .and_then(|()| fs::rename(&part, programs.join("amend4")))
        .map_err(says("amend4"))?;

    for (name, text, mode) in files(base, keyboard, &outputs) {
        write(&programs.join(name), &text, mode)?;
    }

    if base == Base::Niri {
        for name in ["screen-any.kdl", "screen-known.kdl"] {
            told(base.name(), &["validate", "--config", &programs.join(name).to_string_lossy()])?;
        }
    }

    let service = if Path::new("/etc/pam.d/greetd").is_file() { "greetd" } else { "login" };
    // the first terminal is where systemd puts a login screen, and runit has six that ask for a login
    let terminal = if init == Init::Systemd { "1" } else { "7" };

    write(&programs.join("greetd.toml"), &filled(GREETD, &[("@VT@", terminal), ("@SERVICE@", service), ("@USER@", user)]), 0o644)?;

    match init {
        Init::Systemd => enable_systemd(&greetd),
        Init::Runit => {
            // without logind these open the way to the screen and to the graphics card
            for group in ["_seatd", "seat", "video", "render"] {
                if told("getent", &["group", group]).is_ok() {
                    told("usermod", &["-aG", group, user])?;
                }
            }

            enable_runit(root, &greetd, &fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default())
        }
    }
}

/// Everything the login screen is made of, apart from amend4 itself.
fn files(base: Base, keyboard: [&str; 3], outputs: &[Output]) -> Vec<(String, String, u32)> {
    let used: Vec<&Output> = outputs.iter().filter(|output| output.on.is_some()).collect();

    let names = used.iter().map(|output| output.name.as_str()).collect::<Vec<_>>().join(" ");

    let greeter = [
        ("@SCREENS@", names.as_str()),
        ("@START@", base.start()),
        ("@SESSION@", base.session()),
        ("@DESKTOP@", base.name()),
        ("@ENDING@", base.ending()),
    ];

    vec![
        (String::from("greeter"), filled(GREETER, &greeter), 0o755),
        (String::from("screen"), filled(SCREEN, &[]), 0o755),
        (String::from("session"), String::from(SESSION), 0o755),
        (format!("screen-any.{}", base.ending()), screen(base, keyboard, &used), 0o644),
        (format!("screen-known.{}", base.ending()), screen(base, keyboard, &outputs.iter().collect::<Vec<_>>()), 0o644),
    ]
}

fn enable_systemd(greetd: &Path) -> Result<(), String> {
    write(&Path::new(UNITS).join(UNIT), &filled(SERVICE, &[("@GREETD@", &greetd.to_string_lossy())]), 0o644)?;

    let before = fs::read_link(LINK).ok().and_then(|unit| Some(unit.file_name()?.to_str()?.to_string())).unwrap_or_default();

    if before != UNIT {
        write(&Path::new(FOLDER).join(BEFORE), &before, 0o644)?;
    }

    told("systemctl", &["daemon-reload"])?;

    let enabled = told("systemctl", &["enable", "--force", UNIT]);

    if enabled.is_err() && !before.is_empty() && before != UNIT {
        let _ = told("systemctl", &["enable", "--force", &before]);
    }

    enabled.map(drop)
}

/// Another login screen that runit starts.
fn other_screen(root: &Path) -> Option<&'static str> {
    let services = services(root)?;

    OTHERS.into_iter().find(|name| services.join(name).exists() && !services.join(name).join("down").exists())
}

fn enable_runit(root: &Path, greetd: &Path, boot: &str) -> Result<(), String> {
    let services = services(root).ok_or("the services of runit are not where they should be")?;
    let folder = known_services(root).join(NAME);

    fs::create_dir_all(&folder).map_err(says(&folder.to_string_lossy()))?;

    let values = [("@GREETD@", &*greetd.to_string_lossy()), ("@SERVICES@", &*services.to_string_lossy())];

    write(&folder.join("run"), &filled(RUN, &values), 0o755)?;
    write(&folder.join("finish"), &filled(FINISH, &values), 0o755)?;

    let link = services.join(NAME);

    // one that is there already may be what this very session runs under
    if !link.exists() {
        write(&at(root, FOLDER).join(SINCE), boot, 0o644)?;

        symlink(&folder, &link).map_err(says(&link.to_string_lossy()))?;
    }

    match fs::remove_file(folder.join("down")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(says("down")(error)),
        _ => Ok(()),
    }
}

/// A path as it is in this root.
fn at(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

fn off() -> Result<(), String> {
    let root = Path::new("/");

    let is_running = match Init::find(root).ok_or("the login screen takes systemd or runit")? {
        Init::Systemd => disable_systemd()?,
        Init::Runit => disable_runit(root, &fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default())?,
    };

    // the session that runs now was started by it, and would end with its files
    let gone: &[&str] = if is_running { &["profile"] } else { &["", PROGRAMS] };

    for folder in gone {
        match fs::remove_dir_all(Path::new(FOLDER).join(folder)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(says(folder)(error)),
            _ => {}
        }
    }

    Ok(())
}

/// Turns it off, and tells whether it is what this session runs under.
fn disable_systemd() -> Result<bool, String> {
    let before = fs::read_to_string(Path::new(FOLDER).join(BEFORE)).unwrap_or_default();

    told("systemctl", &["disable", UNIT])?;

    if before.ends_with(".service") && !before.contains('/') && before != UNIT {
        told("systemctl", &["enable", "--force", &before])?;
    }

    if told("systemctl", &["is-active", "--quiet", UNIT]).is_ok() {
        return Ok(true);
    }

    fs::remove_file(Path::new(UNITS).join(UNIT)).map_err(says(UNIT))?;

    told("systemctl", &["daemon-reload"]).map(|_| false)
}

fn disable_runit(root: &Path, boot: &str) -> Result<bool, String> {
    let folder = known_services(root).join(NAME);

    if !folder.exists() {
        return Ok(false);
    }

    let link = services(root).unwrap_or_default().join(NAME);

    let is_down = told("sv", &["status", &link.to_string_lossy()]).is_ok_and(|status| status.starts_with("down"));

    // runit would end a service without its link, and with it the session it has started
    if !is_down && fs::read_to_string(at(root, FOLDER).join(SINCE)).unwrap_or_default() != boot {
        return write(&folder.join("down"), "", 0o644).map(|()| true);
    }

    match fs::remove_file(&link) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(says(&link.to_string_lossy())(error)),
        _ => {}
    }

    let _ = told("sv", &["exit", &folder.to_string_lossy()]);

    // what watched the service writes here until it has ended
    for _ in 0..50 {
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => thread::sleep(Duration::from_millis(100)),
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(says(&folder.to_string_lossy())(error)),
            _ => return Ok(false),
        }
    }

    Err(format!("{}: still in use", folder.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESK: &str = "DP-1,2560x1440@179.998,0x-200,1.2500,1";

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
        let desk = Output::read(DESK).unwrap();
        let away = Output::read("DVI-D-1,off").unwrap();

        assert_eq!(desk.line(Base::Niri), "output \"DP-1\" { mode \"2560x1440@179.998\"; scale 1.25; transform \"90\"; position x=0 y=-200; }\n");
        assert_eq!(desk.line(Base::Sway), "output \"DP-1\" mode 2560x1440@179.998Hz position 0 -200 scale 1.25 transform 90\n");
        assert_eq!(
            desk.line(Base::Hyprland),
            "hl.monitor({ output = \"DP-1\", mode = \"2560x1440@179.998\", position = \"0x-200\", scale = 1.25, transform = 1 })\n"
        );

        let files = files(Base::Niri, ["us", "", ""], &[away, desk]);

        let text = |name: &str| files.iter().find(|(known, ..)| known == name).map(|(_, text, _)| text.as_str()).unwrap();

        assert!(text("greeter").contains("for screen in DP-1; do"));
        assert!(text("screen-known.kdl").contains("output \"DVI-D-1\" { off; }") && !text("screen-any.kdl").contains("DVI-D-1"));

        for word in [
            "DP-1",
            "D\" })os.exit(),off",
            "DP-1,1x1,0x0,1",
            "DP-1,1x1@1,0x0,os.exit(),0",
            "$(id),off",
            "DP-1,1x1@inf,0x0,1,0",
            "DP-1,0x1@60,0x0,1,0",
            "DP-1,1x1@60,0x0,1,8",
            ",off",
        ] {
            assert_eq!(Output::read(word), None, "{word}");
        }
    }

    #[test]
    fn nothing_is_left_to_fill_in() {
        let desk = Output::read(DESK).unwrap();

        let values = [
            ("@GREETD@", "/usr/bin/greetd"),
            ("@SERVICES@", "/var/service"),
            ("@VT@", "7"),
            ("@SERVICE@", "greetd"),
            ("@USER@", "greeter"),
        ];

        let mut texts: Vec<String> = [GREETD, SERVICE, RUN, FINISH].iter().map(|text| filled(text, &values)).collect();

        for base in Base::ALL {
            texts.extend(files(base, ["us,ru", "", "grp:caps_toggle"], std::slice::from_ref(&desk)).into_iter().map(|(_, text, _)| text));
        }

        for text in texts {
            let text = text.replace("getty@tty1.service", "").replace("$@", "").replace("1440@179", "");

            assert!(!text.contains('@'), "{text}");
        }
    }

    #[test]
    fn runit_gets_it_for_the_next_start() {
        let root = std::env::temp_dir().join(format!("amend4-entrance-{}", std::process::id()));

        for folder in ["etc/sv", "var/service", "var/lib/amend4-greeter"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }

        assert_eq!((Init::find(&root), on_runit(&root), other_screen(&root)), (Some(Init::Runit), false, None));

        symlink("/", root.join("var/service/sddm")).unwrap();

        assert_eq!(other_screen(&root), Some("sddm"));

        let service = root.join("etc/sv").join(NAME);
        let since = || fs::read_to_string(root.join("var/lib/amend4-greeter/since")).unwrap();

        enable_runit(&root, Path::new("/usr/bin/greetd"), "first").unwrap();

        assert!(on_runit(&root) && service.join("run").is_file());
        assert_eq!(since(), "first");

        // in a later start it may be what the session runs under, so only the one after that changes
        assert_eq!(disable_runit(&root, "second"), Ok(true));
        assert!(!on_runit(&root) && root.join("var/service").join(NAME).exists());

        enable_runit(&root, Path::new("/usr/bin/greetd"), "second").unwrap();

        assert!(on_runit(&root));
        assert_eq!(since(), "first");

        assert_eq!(disable_runit(&root, "first"), Ok(false));
        assert!(!on_runit(&root) && !service.exists());

        fs::remove_dir_all(root).unwrap();
    }
}
