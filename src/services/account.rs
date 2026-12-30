use std::collections::HashMap;
use std::ffi::CStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use amane::Service;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{MatchRule, Message};

use super::frames::Frame;
use super::held::shared;
use super::password::{self, Changed};
use super::track::hash;
use super::{greet, has, web};
use crate::i18n::t;
use crate::paths;
use crate::picture::decode;

const ACCOUNTS: &str = "org.freedesktop.Accounts";
const USER: &str = "org.freedesktop.Accounts.User";

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";

const SIDE: usize = 400;

const LONGEST: usize = 64;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum About {
    Name,
    Picture,
    Password,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Told {
    pub about: About,
    pub text: String,
    pub wrong: bool,
}

pub struct Account {
    pub login: String,
    pub name: String,
    pub picture: Option<PathBuf>,
    pub able: bool,
    pub changing: bool,
    pub told: Option<Told>,
}

shared!(Account);

static BUS: LazyLock<Option<Connection>> = LazyLock::new(|| Connection::system().ok());

static ONE: Mutex<()> = Mutex::new(());

impl Service for Account {
    fn new() -> Self {
        if let Some(person) = greet::person() {
            return Self { login: person.login, name: person.name, picture: greet::face(), able: false, changing: false, told: None };
        }

        let (login, name) = entry(unsafe { libc::getuid() }).unwrap_or_default();

        let login = if login.is_empty() { std::env::var("USER").unwrap_or_default() } else { login };

        Self { login, name, picture: None, able: false, changing: false, told: None }
    }

    fn listen() {
        const AGAIN: Duration = Duration::from_secs(30);

        if greet::active() {
            return;
        }

        loop {
            let changes = BUS.as_ref().and_then(changes);

            refresh();

            for _ in changes.into_iter().flatten().flatten() {
                refresh();
            }

            std::thread::sleep(AGAIN);
        }
    }
}

impl Account {
    pub fn shown(&self) -> &str {
        if self.name.is_empty() { &self.login } else { &self.name }
    }

    pub fn told(&self, about: About) -> Option<&Told> {
        self.told.as_ref().filter(|told| told.about == about)
    }

    pub fn forget() {
        if Self::read().told.is_some() {
            Self::write().told = None;
        }
    }
}

pub fn entry(number: u32) -> Option<(String, String)> {
    let mut room = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();

    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };

    let answer = unsafe { libc::getpwuid_r(number, &raw mut entry, room.as_mut_ptr(), room.len(), &raw mut found) };

    if answer != 0 || found.is_null() {
        return None;
    }

    let text = |from: *const libc::c_char| {
        if from.is_null() { String::new() } else { unsafe { CStr::from_ptr(from) }.to_string_lossy().into_owned() }
    };

    let about = text(entry.pw_gecos);

    Some((text(entry.pw_name), String::from(about.split(',').next().unwrap_or("").trim())))
}

fn lock() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn place(bus: &Connection) -> zbus::Result<OwnedObjectPath> {
    let number = i64::from(unsafe { libc::getuid() });

    bus.call_method(Some(ACCOUNTS), "/org/freedesktop/Accounts", Some(ACCOUNTS), "FindUserById", &number)?.body().deserialize()
}

fn changes(bus: &Connection) -> Option<MessageIterator> {
    let place = place(bus).ok()?;

    let rule = MatchRule::builder().msg_type(Type::Signal).sender(ACCOUNTS).ok()?.path(place.as_str()).ok()?.build();

    MessageIterator::for_match_rule(rule, bus, None).ok()
}

fn refresh() {
    let _one = lock();

    let known = BUS.as_ref().and_then(|bus| {
        let answer = bus.call_method(Some(ACCOUNTS), &place(bus).ok()?, Some("org.freedesktop.DBus.Properties"), "GetAll", &USER).ok()?;

        answer.body().deserialize::<HashMap<String, OwnedValue>>().ok()
    });

    let text = |name: &str| -> Option<String> { known.as_ref()?.get(name)?.try_clone().ok()?.try_into().ok() };

    let icon = text("IconFile").map_or_else(|| paths::home().join(".face"), PathBuf::from);

    let picture = copy(&icon);

    let mut account = Account::write();

    if let Some(name) = text("RealName") {
        account.name = name;
    }

    account.able = known.is_some();
    account.picture = picture;
}

fn folder() -> PathBuf {
    paths::runtime("account")
}

fn copy(icon: &Path) -> Option<PathBuf> {
    let changed = icon.metadata().ok().filter(fs::Metadata::is_file)?.modified().ok()?;

    let copy = folder().join(format!("{:016x}.png", hash(&format!("{} {changed:?}", icon.display()))));

    if !copy.is_file() {
        for old in fs::read_dir(folder()).into_iter().flatten().flatten() {
            let _ = fs::remove_file(old.path());
        }

        square(icon, &copy)?;
    }

    Some(copy)
}

fn square(from: &Path, to: &Path) -> Option<()> {
    fs::create_dir_all(to.parent()?).ok()?;

    let part = to.with_extension("part.png");

    let made = (has("ffmpeg") && by_ffmpeg(from, &part)) || by_hand(from, &part).is_some();

    if !made {
        let _ = fs::remove_file(&part);

        return None;
    }

    fs::rename(&part, to).ok()
}

fn by_ffmpeg(from: &Path, to: &Path) -> bool {
    let filter = format!("crop='min(iw,ih)':'min(iw,ih)',scale={SIDE}:{SIDE}:flags=area,format=rgba");

    let mut address = std::ffi::OsString::from("file:");

    address.push(from);

    Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(address)
        .args(["-frames:v", "1", "-update", "1", "-vf", &filter])
        .arg(to)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
        && to.metadata().is_ok_and(|data| data.len() > 0)
}

fn by_hand(from: &Path, to: &Path) -> Option<()> {
    let (width, height, channels, pixels) = decode(from).filter(|(width, height, ..)| width * height > 0)?;

    let pixels = match channels {
        1 | 2 => pixels.chunks_exact(channels).flat_map(|pixel| [pixel[0]; 3]).collect(),
        _ => pixels.chunks_exact(channels).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect(),
    };

    let side = width.min(height);

    let frame = Frame { width, height, pixels }.crop(((width - side) / 2, (height - side) / 2, side, side));

    frame.shrunk(SIDE, SIDE).save(to, false).ok()
}

fn tell(about: About, text: impl Into<String>, wrong: bool) {
    Account::write().told = Some(Told { about, text: text.into(), wrong });
}

fn set(member: &str, value: &str) -> Result<(), String> {
    let missing = || String::from(t("The package accountsservice is needed", "Нужен пакет accountsservice"));

    let bus = BUS.as_ref().ok_or_else(missing)?;
    let place = place(bus).map_err(|_| missing())?;

    bus.call_method(Some(ACCOUNTS), &place, Some(USER), member, &value).map(drop).map_err(|error| match error {
        zbus::Error::MethodError(_, Some(text), _) => text,
        error => error.to_string(),
    })
}

fn cleaned(name: &str) -> String {
    let name: String = name.chars().filter(|sign| !sign.is_control() && !matches!(sign, ':' | ',')).take(LONGEST).collect();

    String::from(name.trim())
}

pub fn rename(name: &str) {
    let name = cleaned(name);

    std::thread::spawn(move || {
        match set("SetRealName", &name) {
            Ok(()) => tell(About::Name, t("Saved", "Сохранено"), false),
            Err(error) => tell(About::Name, error, true),
        }

        refresh();
    });
}

pub fn set_picture(path: PathBuf) {
    std::thread::spawn(move || {
        let ready = paths::runtime("account-new.png");

        let done = match square(&path, &ready) {
            Some(()) => set("SetIconFile", &ready.to_string_lossy()),
            None => Err(String::from(t("This picture cannot be read", "Эту картинку не прочитать"))),
        };

        let _ = fs::remove_file(ready);

        match done {
            Ok(()) => Account::forget(),
            Err(error) => tell(About::Picture, error, true),
        }

        refresh();
    });
}

pub fn remove_picture() {
    std::thread::spawn(|| {
        match set("SetIconFile", "") {
            Ok(()) => Account::forget(),
            Err(error) => tell(About::Picture, error, true),
        }

        refresh();
    });
}

pub fn choose_picture() {
    static OPEN: AtomicBool = AtomicBool::new(false);

    if OPEN.swap(true, Ordering::Relaxed) {
        return;
    }

    std::thread::spawn(|| {
        let chosen = ask_for_file();

        OPEN.store(false, Ordering::Relaxed);

        match chosen {
            Ok(Some(path)) => set_picture(path),
            Ok(None) => {}
            Err(_) => tell(About::Picture, t("The file dialog did not open", "Не удалось открыть выбор файла"), true),
        }
    });
}

fn ask_for_file() -> zbus::Result<Option<PathBuf>> {
    const PATIENCE: Duration = Duration::from_secs(600);
    const TOKEN: &str = "amend4_picture";

    let bus = Connection::session()?;

    let own = bus.unique_name().map(|name| name.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
    let request = format!("/org/freedesktop/portal/desktop/request/{own}/{TOKEN}");

    let rule = MatchRule::builder().msg_type(Type::Signal).path(request.as_str())?.interface(REQUEST)?.member("Response")?.build();

    let mut answers = MessageIterator::for_match_rule(rule, &bus, None)?;

    let kinds = vec![(t("Pictures", "Картинки"), vec![(1_u32, "image/*")])];

    let options = HashMap::from([("handle_token", Value::from(TOKEN)), ("filters", Value::from(kinds))]);

    bus.call_method(
        Some(PORTAL),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.FileChooser"),
        "OpenFile",
        &("", t("Choose a picture", "Выберите аватарку"), options),
    )?;

    let (send, sent) = channel();

    std::thread::spawn(move || {
        let _ = send.send(answers.next().and_then(Result::ok).and_then(|answer| file_in(&answer)));
    });

    if let Ok(path) = sent.recv_timeout(PATIENCE) {
        return Ok(path);
    }

    let _ = bus.call_method(Some(PORTAL), request.as_str(), Some(REQUEST), "Close", &());

    Ok(None)
}

fn file_in(answer: &Message) -> Option<PathBuf> {
    let (response, mut results) = answer.body().deserialize::<(u32, HashMap<String, OwnedValue>)>().ok()?;

    if response != 0 {
        return None;
    }

    let files: Vec<String> = results.remove("uris")?.try_into().ok()?;

    Some(PathBuf::from(web::decode(files.first()?.strip_prefix("file://")?)))
}

pub fn problem(old: &str, new: &str, again: &str) -> Option<&'static str> {
    match () {
        () if new.is_empty() => Some(t("Type the new password", "Введите новый пароль")),
        () if new != again => Some(t("The new passwords differ", "Новые пароли не совпадают")),
        () if new == old => Some(t("It is the same password", "Это тот же самый пароль")),
        () if [old, new].iter().any(|word| word.chars().any(char::is_control)) => {
            Some(t("There is a sign that cannot be typed", "В пароле есть знак, который нельзя ввести"))
        }
        () => None,
    }
}

pub fn change_password(old: String, new: String, again: &str) {
    if Account::read().changing {
        return;
    }

    if let Some(problem) = problem(&old, &new, again) {
        tell(About::Password, problem, true);

        return;
    }

    {
        let mut account = Account::write();

        account.changing = true;
        account.told = None;
    }

    std::thread::spawn(move || {
        let (text, wrong) = match password::change(&old, &new) {
            Changed::Yes => (String::from(t("The password was changed", "Пароль изменён")), false),
            Changed::WrongOld => (String::from(t("The current password is wrong", "Текущий пароль неверный")), true),
            Changed::Refused(why) => (why, true),
        };

        let mut account = Account::write();

        account.changing = false;
        account.told = Some(Told { about: About::Password, text, wrong });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_fits_into_the_list_of_users() {
        assert_eq!(cleaned("  Анна: К,\n "), "Анна К");
        assert_eq!(cleaned(&"я".repeat(200)).chars().count(), LONGEST);
        assert_eq!(cleaned(" "), "");
    }

    #[test]
    fn passwords_are_looked_at_before_they_are_sent() {
        assert!(problem("old", "", "").is_some());
        assert!(problem("old", "new one", "new two").is_some());
        assert!(problem("same", "same", "same").is_some());
        assert!(problem("old", "new\none", "new\none").is_some());
        assert_eq!(problem("old", "new one", "new one"), None);
    }

    #[test]
    fn a_picture_is_cut_to_its_middle() {
        let folder = std::env::temp_dir().join(format!("amend4-account-{}", std::process::id()));
        let (from, to) = (folder.join("wide.png"), folder.join("square.png"));

        let pixels = (0..600).flat_map(|_| (0..1800).flat_map(|x| if (600..1200).contains(&x) { [0, 200, 0] } else { [200, 0, 0] })).collect();

        Frame { width: 1800, height: 600, pixels }.save(&from, true).unwrap();

        by_hand(&from, &to).unwrap();

        let (width, height, channels, pixels) = decode(&to).unwrap();

        assert_eq!((width, height, channels), (SIDE, SIDE, 3));
        assert!(pixels.chunks_exact(3).all(|pixel| pixel == [0, 200, 0]));

        fs::remove_dir_all(&folder).unwrap();
    }
}
