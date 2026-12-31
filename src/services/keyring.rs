use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;

use super::chooser::{self, Filter, Wish};
use super::held::shared;
use super::latch::{self, Latch};
use super::{find, ini, keepass, quote, root, vaults};
use crate::config::{Settings, write_atomically, write_privately};
use crate::i18n::t;
use crate::paths;

const SERVICE: &str = "dbus-1/services/org.freedesktop.secrets.service";
const MARK: &str = "# written by amend4";
const SHUT: &str = "# turned off by amend4";

const RULES: [(&str, &[&str]); 3] = [
    ("login", &["-auth      optional     pam_gnome_keyring.so", "-session   optional     pam_gnome_keyring.so auto_start"]),
    ("greetd", &["-auth      optional     pam_gnome_keyring.so", "-session   optional     pam_gnome_keyring.so auto_start"]),
    ("passwd", &["-password  optional     pam_gnome_keyring.so"]),
];

const MODULE: &str = "pam_gnome_keyring.so";
const OURS: &str = " # amend4";

pub const LIBRARY: &str = "/usr/lib/security/pam_gnome_keyring.so";
pub const PACKAGE: &str = "gnome-keyring";

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Keeper {
    #[default]
    Nobody,
    Login,
    Keepass,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum State {
    #[default]
    Nobody,
    Missing,
    Other,
    Sleeping,
    Hidden,
    Locked,
    Open,
    Later,
    Shut,
    Opened,
}

#[derive(Default)]
pub struct Keyring {
    pub state: State,
    pub keeper: Keeper,
    pub base: Option<PathBuf>,
    pub latch: Latch,
    pub is_open_to_all: bool,
    pub busy: bool,
    pub told: String,
}

shared!(Keyring);

impl Service for Keyring {
    fn new() -> Self {
        Self { keeper: keeper(), latch: latch::now(), ..Self::default() }
    }

    fn listen() {
        refresh();
    }
}

impl Keyring {
    pub fn about(&self) -> &str {
        match () {
            () if self.busy => t("One moment", "Секунду"),
            () if !self.told.is_empty() => &self.told,
            () => match self.state {
                State::Nobody => t("Discord and others have nowhere to keep the login", "Discord и другим негде хранить вход"),
                State::Missing => t("It takes the package keepassxc", "Нужен пакет keepassxc"),
                State::Other => t("Another keyring is running", "Уже работает другое хранилище"),
                State::Sleeping => t("KeePassXC starts when a password is needed", "KeePassXC запустится, когда понадобится пароль"),
                State::Hidden => t("Choose in KeePassXC what programs may see", "Выберите в KeePassXC, что видно программам"),
                State::Locked => t("Works, the database is locked", "Работает, база заблокирована"),
                State::Open => t("Works, the database is open", "Работает, база открыта"),
                State::Later => t("Works after the next login", "Заработает после следующего входа в систему"),
                State::Shut => t("Locked, log in again with the password", "Закрыто, войдите в систему заново с паролем"),
                State::Opened => t("Works, the login opens it", "Работает, открывается при входе"),
            },
        }
    }
}

fn service() -> PathBuf {
    paths::data(SERVICE)
}

fn config() -> PathBuf {
    paths::settings("keepassxc/keepassxc.ini")
}

fn is_on() -> bool {
    fs::read_to_string(service()).is_ok_and(|text| text.starts_with(MARK))
}

fn keeper() -> Keeper {
    match () {
        () if is_on() => Keeper::Keepass,
        () if is_let_in(Path::new("/")) => Keeper::Login,
        () => Keeper::Nobody,
    }
}

fn is_let_in(root: &Path) -> bool {
    let rules = |name: &str| fs::read_to_string(root.join("etc/pam.d").join(name)).unwrap_or_default();

    root.join(LIBRARY.trim_start_matches('/')).exists() && RULES.iter().take(2).any(|(name, _)| has_rule(&rules(name)))
}

fn has_rule(text: &str) -> bool {
    text.lines().any(|line| !line.trim_start().starts_with('#') && line.contains(MODULE))
}

pub fn rules(root: &Path, on: bool) -> Vec<(PathBuf, String)> {
    let changed = |(name, lines): &(&str, &[&str])| {
        let path = root.join("etc/pam.d").join(name);
        let text = fs::read_to_string(&path).ok()?;

        let mut wanted: String = text.lines().filter(|line| !(line.contains(MODULE) && line.ends_with(OURS))).map(|line| format!("{line}\n")).collect();

        if on && !has_rule(&wanted) {
            wanted.extend(lines.iter().map(|line| format!("{line}{OURS}\n")));
        }

        (wanted != text).then_some((path, wanted))
    };

    RULES.iter().filter_map(changed).collect()
}

fn state(keeper: Keeper) -> State {
    if keeper != Keeper::Keepass
        && let Some(open) = keepass::login_keyring()
    {
        return if open { State::Opened } else { State::Shut };
    }

    match keepass::standing() {
        _ if keeper == Keeper::Login => State::Later,
        keepass::Standing::Nobody if keeper == Keeper::Nobody => State::Nobody,
        keepass::Standing::Nobody if find("keepassxc").is_none() => State::Missing,
        keepass::Standing::Nobody => State::Sleeping,
        keepass::Standing::Other => State::Other,
        keepass::Standing::Empty => State::Hidden,
        keepass::Standing::Locked => State::Locked,
        keepass::Standing::Open => State::Open,
    }
}

pub fn refresh() {
    thread::spawn(|| {
        let keeper = keeper();
        let state = state(keeper);

        let base = led_base();
        let is_open_to_all = ini::get(&fs::read_to_string(config()).unwrap_or_default(), "FdoSecrets", "ConfirmAccessItem").as_deref() == Some("false");

        let mut keyring = Keyring::write();

        (keyring.state, keyring.keeper, keyring.base, keyring.is_open_to_all) = (state, keeper, base, is_open_to_all);
    });
}

fn watch() {
    const STEP: Duration = Duration::from_secs(2);
    const LONG: Duration = Duration::from_secs(300);

    let begun = Instant::now();

    while begun.elapsed() < LONG {
        thread::sleep(STEP);

        let state = state(Keeper::Keepass);

        if std::mem::replace(&mut Keyring::write().state, state) != state {
            vaults::refresh();
        }

        if state == State::Open {
            break;
        }
    }
}

pub fn set(wanted: Keeper) {
    thread::spawn(move || {
        {
            let mut keyring = Keyring::write();

            if std::mem::replace(&mut keyring.busy, true) {
                return;
            }

            keyring.told.clear();
        }

        let done = hand_over(wanted);

        let keeper = keeper();
        let state = state(keeper);

        {
            let mut keyring = Keyring::write();

            keyring.busy = false;
            keyring.told = done.err().unwrap_or_default();
            (keyring.state, keyring.keeper, keyring.base) = (state, keeper, led_base());
        }

        vaults::refresh();

        if keeper == Keeper::Keepass {
            watch();
        }
    });
}

pub fn ask_first(on: bool) {
    if std::mem::replace(&mut Keyring::write().busy, true) {
        return;
    }

    thread::spawn(move || {
        let known = fs::read_to_string(config()).unwrap_or_default();
        let wanted = ini::with(&known, "FdoSecrets", "ConfirmAccessItem", Some(if on { "true" } else { "false" }));

        let done = match write_privately(&config(), &wanted) {
            Err(error) => Err(error.to_string()),
            Ok(()) if keepass::is_ours() && !keepass::leave() => Err(String::from(t("Restart KeePassXC for it", "Перезапустите KeePassXC, чтобы заработало"))),
            Ok(()) => Ok(()),
        };

        wake();

        {
            let mut keyring = Keyring::write();

            keyring.busy = false;
            keyring.told = done.err().unwrap_or_default();
        }

        refresh();
    });
}

pub fn use_keepass(on: bool) {
    let keeper = {
        let keyring = Keyring::read();

        if keyring.busy {
            return;
        }

        keyring.keeper
    };

    Settings::change(|config| config.polkit.keepass = on);

    if !on && keeper == Keeper::Keepass { set(Keeper::Nobody) } else { vaults::refresh() }
}

fn hand_over(wanted: Keeper) -> Result<(), String> {
    if wanted != Keeper::Keepass {
        latch::forget();
        turn_off()?;
    }

    match wanted {
        Keeper::Login if is_let_in(Path::new("/")) => Ok(()),
        Keeper::Login => root::ask(&["keyring", "on"]).map_err(|error| {
            if Path::new(LIBRARY).exists() || error == t("Not allowed", "Не разрешено") {
                return error;
            }

            String::from(t("Update the system and install gnome-keyring", "Обновите систему и установите gnome-keyring"))
        }),
        _ => {
            if !rules(Path::new("/"), false).is_empty() {
                root::ask(&["keyring", "off"])?;
            }

            if wanted == Keeper::Keepass { turn_on() } else { shut() }
        }
    }
}

pub fn show() {
    thread::spawn(|| {
        let base = led_base().or_else(database).map_or_else(String::new, |file| quote(&file.to_string_lossy()));

        super::start(&format!("keepassxc {base}"));

        watch();
    });
}

pub fn choose_base() {
    thread::spawn(|| {
        let folder = led_base().and_then(|base| base.parent().map(Path::to_path_buf)).filter(|folder| folder.is_dir());

        let wish = Wish {
            app: String::from("KeePassXC"),
            title: String::from(t("Database of passwords", "База паролей")),
            folder,
            filters: vec![Filter { name: String::from(t("Databases of KeePassXC", "Базы KeePassXC")), rules: vec![(0, String::from("*.kdbx"))] }],
            ..Wish::default()
        };

        let Some(base) = chooser::ask(wish, || false).and_then(|answer| answer.paths.into_iter().next()) else {
            return;
        };

        if led_base().as_ref() != Some(&base) {
            latch::forget_base();
        }

        let done = lead_to(&base);

        Keyring::write().told = done.err().unwrap_or_default();

        refresh();
        watch();
    });
}

fn lead_to(base: &Path) -> Result<(), String> {
    let program = find("keepassxc").ok_or_else(|| String::from(t("It takes the package keepassxc", "Нужен пакет keepassxc")))?;

    write_atomically(&service(), &unit(&program, Some(base))).map_err(|error| error.to_string())?;

    reload_bus();

    if keepass::is_running() {
        keepass::show_base(base);
    } else {
        keepass::wake();
    }

    Ok(())
}

pub fn led_base() -> Option<PathBuf> {
    base_of(&fs::read_to_string(service()).ok()?)
}

fn base_of(unit: &str) -> Option<PathBuf> {
    let (_, base) = unit.strip_prefix(MARK)?.lines().find(|line| line.starts_with("Exec="))?.split_once(" --minimized '")?;

    Some(PathBuf::from(base.strip_suffix('\'')?.replace(r"'\''", "'")))
}

fn reload_bus() {
    let _ = Command::new("busctl")
        .args(["--user", "call", "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ReloadConfig"])
        .stdout(Stdio::null())
        .status();
}

fn turn_on() -> Result<(), String> {
    let program = find("keepassxc").ok_or_else(|| String::from(t("It takes the package keepassxc", "Нужен пакет keepassxc")))?;

    let say = |error: io::Error| error.to_string();

    let file = config();
    let known = fs::read_to_string(&file).unwrap_or_default();

    write_privately(&file, &enabled(&known)).map_err(say)?;
    write_atomically(&service(), &unit(&program, database().as_deref())).map_err(say)?;

    reload_bus();

    keepass::end_login_keyring();

    if keepass::standing() == keepass::Standing::Other {
        return Err(String::from(t("Another program holds the passwords already", "Пароли уже хранит другая программа")));
    }

    if keepass::is_running() && !keepass::is_ours() {
        if !keepass::leave() {
            return Err(String::from(t("Restart KeePassXC for it", "Перезапустите KeePassXC, чтобы заработало")));
        }

        let known = fs::read_to_string(&file).unwrap_or_default();

        write_privately(&file, &enabled(&known)).map_err(say)?;
    }

    keepass::wake();

    Ok(())
}

fn turn_off() -> Result<(), String> {
    if fs::read_to_string(service()).is_ok_and(|text| [MARK, SHUT].iter().any(|mark| text.starts_with(mark))) {
        fs::remove_file(service()).map_err(|error| error.to_string())?;

        reload_bus();
    }

    let is_gone = !keepass::is_ours() || keepass::leave();

    let file = config();
    let known = fs::read_to_string(&file).unwrap_or_default();

    if ini::get(&known, "FdoSecrets", "Enabled").as_deref() == Some("true") {
        write_privately(&file, &ini::with(&known, "FdoSecrets", "Enabled", Some("false"))).map_err(|error| error.to_string())?;
    }

    if is_gone { Ok(()) } else { Err(String::from(t("Close KeePassXC, it still asks", "Закройте KeePassXC, он ещё спрашивает"))) }
}

fn shut() -> Result<(), String> {
    if service().exists() {
        return Ok(());
    }

    write_atomically(&service(), &refusal()).map_err(|error| error.to_string())?;

    reload_bus();

    Ok(())
}

fn refusal() -> String {
    format!("{SHUT}\n[D-BUS Service]\nName=org.freedesktop.secrets\nExec=/usr/bin/false\n")
}

fn enabled(text: &str) -> String {
    let text = ini::with(text, "FdoSecrets", "Enabled", Some("true"));

    ["ShowTrayIcon", "MinimizeOnClose"]
        .into_iter()
        .fold(text, |text, key| if ini::get(&text, "GUI", key).is_some() { text } else { ini::with(&text, "GUI", key, Some("true")) })
}

pub fn wake() {
    if keepass::is_running() {
        return;
    }

    let file = config();
    let known = fs::read_to_string(&file).unwrap_or_default();
    let wanted = enabled(&known);

    if wanted != known && let Err(error) = write_privately(&file, &wanted) {
        eprintln!("amend4: could not change the settings of KeePassXC: {error}");
    }

    keepass::wake();
}

fn unit(program: &Path, database: Option<&Path>) -> String {
    let database = database.map_or_else(String::new, |file| format!(" {}", quote(&file.to_string_lossy())));

    format!("{MARK}\n[D-BUS Service]\nName=org.freedesktop.secrets\nExec=/usr/bin/env QT_QPA_PLATFORMTHEME=gtk3 {} --minimized{database}\n", program.display())
}

fn database() -> Option<PathBuf> {
    let places = [paths::stated("keepassxc/keepassxc.ini"), paths::cached("keepassxc/keepassxc.ini")];

    places.iter().filter_map(|place| fs::read_to_string(place).ok()).find_map(|known| last_base(&known)).or_else(|| {
        let mut found = bases(&[paths::home(), paths::home().join("Documents")]);

        if found.len() == 1 { found.pop() } else { None }
    })
}

fn last_base(known: &str) -> Option<PathBuf> {
    ["LastActiveDatabase", "LastOpenedDatabases", "LastDatabases"]
        .iter()
        .filter_map(|key| ini::get(known, "General", key))
        .find_map(|value| value.split(", ").map(|path| PathBuf::from(path.trim_matches('"'))).find(|path| path.is_file() && path.file_stem().is_none_or(|name| name != keepass::STORE)))
}

fn bases(folders: &[PathBuf]) -> Vec<PathBuf> {
    folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("kdbx")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_opens_it_and_other_rules_stay() {
        const LOGIN: &str = "#%PAM-1.0\n\nauth       include      system-local-login\nsession    include      system-local-login\n";
        const THEIRS: &str = "auth include system-auth\n-auth optional pam_gnome_keyring.so\n";

        let root = std::env::temp_dir().join(format!("amend4-keyring-{}", std::process::id()));
        let folder = root.join("etc/pam.d");

        let _ = fs::remove_dir_all(&root);

        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(root.join("usr/lib/security")).unwrap();
        fs::write(root.join("usr/lib/security").join(MODULE), "").unwrap();
        fs::write(folder.join("login"), LOGIN).unwrap();
        fs::write(folder.join("greetd"), THEIRS).unwrap();

        assert!(rules(&root, false).is_empty());

        let added = rules(&root, true);

        assert_eq!(added.len(), 1);
        assert_eq!(added[0].0, folder.join("login"));
        assert!(added[0].1.starts_with(LOGIN) && added[0].1.lines().filter(|line| line.contains(MODULE)).count() == 2);

        fs::write(folder.join("greetd"), LOGIN).unwrap();
        assert!(!is_let_in(&root));

        fs::write(&added[0].0, &added[0].1).unwrap();
        assert!(is_let_in(&root));
        assert_eq!(rules(&root, true).len(), 1);
        assert_eq!(rules(&root, false), [(folder.join("login"), String::from(LOGIN))]);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_bus_can_start_it() {
        let unit = unit(Path::new("/usr/bin/keepassxc"), Some(Path::new("/home/me/My passwords.kdbx")));

        assert!(unit.starts_with(MARK));
        assert!(unit.ends_with("gtk3 /usr/bin/keepassxc --minimized '/home/me/My passwords.kdbx'\n"));
    }

    #[test]
    fn a_refusal_is_not_taken_for_keepassxc() {
        assert!(!refusal().starts_with(MARK));
        assert_eq!(base_of(&refusal()), None);
    }

    #[test]
    fn the_chosen_base_is_read_back() {
        for base in ["/home/me/My passwords.kdbx", "/run/media/me/Новый том/моя база.kdbx", "/home/me/it's mine.kdbx"] {
            assert_eq!(base_of(&unit(Path::new("/usr/bin/keepassxc"), Some(Path::new(base)))).as_deref(), Some(Path::new(base)));
        }

        assert_eq!(base_of(&unit(Path::new("/usr/bin/keepassxc"), None)), None);
        assert_eq!(base_of("[D-BUS Service]\nExec=/usr/bin/keepassxc --minimized '/a.kdbx'\n"), None);
    }

    #[test]
    fn the_last_base_comes_first() {
        let folder = std::env::temp_dir().join(format!("amend4-bases-{}", std::process::id()));

        fs::create_dir_all(&folder).unwrap();

        let (first, second) = (folder.join("Первая.kdbx"), folder.join("Вторая база.kdbx"));

        fs::write(&first, "").unwrap();
        fs::write(&second, "").unwrap();

        let all = format!("LastDatabases={}, {}", first.display(), second.display());

        assert_eq!(last_base(&format!("[General]\nLastActiveDatabase={}\n{all}\n", second.display())), Some(second));
        assert_eq!(last_base(&format!("[General]\nLastActiveDatabase=/gone.kdbx\n{all}\n")), Some(first));
        assert_eq!(last_base("[General]\n"), None);

        let store = folder.join(keepass::STORE).with_extension("kdbx");

        fs::write(&store, "").unwrap();

        assert_eq!(last_base(&format!("[General]\nLastActiveDatabase={}\n{all}\n", store.display())), Some(folder.join("Первая.kdbx")));

        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_settings_of_keepassxc_stay() {
        let text = enabled("[General]\nConfigVersion=2\n\n[GUI]\nCompactMode=true\n");

        assert_eq!(text, "[General]\nConfigVersion=2\n\n[GUI]\nCompactMode=true\nShowTrayIcon=true\nMinimizeOnClose=true\n\n[FdoSecrets]\nEnabled=true\n");
        assert_eq!(enabled(&text), text);
        assert!(enabled("[GUI]\nShowTrayIcon=false\n").contains("ShowTrayIcon=false"));
        assert!(enabled("[GUI]\nMinimizeOnClose=false\n").contains("MinimizeOnClose=false"));
    }
}
