use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use amane::{Animation, Bus, Service};
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{MatchRule, Message};

use super::account;
use super::finger;
use super::held::shared;
use super::vaults::{self, Trouble};
use crate::config::{Settings, Source};
use crate::i18n::t;
use crate::state::Panels;
use crate::ui::motion;

const NAME: &str = "org.freedesktop.PolicyKit1";
const PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1.Authority";

const OURS: &str = "/org/amend4/PolicyKit1/AuthenticationAgent";
const AGENT: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";

const KEEPASS: &str = "org.keepassxc.KeePassXC.unlockDatabase";
const KEEPASS_WAITS: Duration = Duration::from_secs(25);

#[derive(Clone, Default)]
pub struct Ask {
    cookie: String,
    pub icon: &'static str,
    pub fills: bool,
    pub message: String,
    pub what: String,
    pub user: String,
    pub others: bool,
    pub plain: bool,
    pub question: String,
    pub checking: bool,
    pub filling: bool,
    pub aside: bool,
    pub note: Option<(String, bool)>,
    pub finger: bool,
}

pub struct Asking {
    asks: Vec<Ask>,
    pub trouble: &'static str,
    shown: Animation,
}

shared!(Asking);

impl Service for Asking {
    fn new() -> Self {
        Self { asks: Vec::new(), trouble: "", shown: motion::animation(0) }
    }

    fn listen() {}
}

impl Asking {
    pub fn ask(&self) -> Option<&Ask> {
        self.asks.last()
    }

    pub fn progress(&self) -> f32 {
        self.shown.value()
    }
}

enum Event {
    Said(u32, Said),
    Typed(String),
    Fill,
    Aside,
    Filled { user: String, wanted: bool, result: Result<String, Trouble> },
    NextUser,
    Cancel,
}

#[derive(Debug, PartialEq)]
enum Said {
    Asks { text: String, plain: bool },
    Tells { text: String, wrong: bool },
    Right,
    Wrong,
}

static TALK: Mutex<Vec<(String, Sender<Event>)>> = Mutex::new(Vec::new());

static CANCELLED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

#[derive(Default)]
pub struct Put {
    pub text: String,
    pub gently: bool,
}

static PUT: Mutex<Option<Put>> = Mutex::new(None);

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tell(event: Event) {
    if let Some((_, to)) = lock(&TALK).last() {
        let _ = to.send(event);
    }
}

pub fn answer(text: String) {
    tell(Event::Typed(text));
}

pub fn cancel() {
    tell(Event::Cancel);
}

pub fn fill() {
    tell(Event::Fill);
}

pub fn next_user() {
    tell(Event::NextUser);
}

pub fn put() -> Option<Put> {
    lock(&PUT).take()
}

struct Request {
    call: Message,
    action: String,
    cookie: String,
    message: String,
    what: String,
    users: Vec<String>,
}

type Begin = (String, String, String, HashMap<String, String>, String, Vec<(String, HashMap<String, OwnedValue>)>);

impl Request {
    fn read(call: Message) -> Option<Self> {
        let (action, message, _, details, cookie, who) = call.body().deserialize::<Begin>().ok()?;

        if cookie.is_empty() || cookie.contains('\n') {
            return None;
        }

        let what = ["command_line", "program"].iter().find_map(|name| details.get(*name)).cloned().unwrap_or_else(|| action.clone());

        let (message, what) = match action.as_str() {
            KEEPASS => (
                String::from(t("Unlock the KeePassXC database", "Разблокировать базу KeePassXC")),
                String::from(t("KeePassXC waits for 25 seconds", "KeePassXC ждёт 25 секунд")),
            ),
            _ => (message, what),
        };

        let me = unsafe { libc::getuid() };

        let mut numbers: Vec<u32> = who
            .iter()
            .filter(|(kind, _)| kind == "unix-user")
            .filter_map(|(_, about)| u32::try_from(about.get("uid")?).ok())
            .collect();

        numbers.sort_by_key(|number| *number != me);

        let users = numbers.into_iter().filter_map(user_name).collect();

        Some(Self { action, cookie, message, what, users, call })
    }

    fn can_be_filled(&self) -> bool {
        let source = vaults::source();

        (self.action != KEEPASS || source != Source::Keepass) && !vaults::is_off(source)
    }
}

fn user_name(number: u32) -> Option<String> {
    account::entry(number).map(|(login, _)| login)
}

static BUS: LazyLock<Option<Connection>> = LazyLock::new(|| Connection::system().ok());

struct Registry {
    told: Option<(String, &'static str)>,
    listening: bool,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { told: None, listening: false });

pub fn set(on: bool) {
    static LAST: Mutex<Option<(bool, bool)>> = Mutex::new(None);

    let now = Some((on, crate::i18n::russian()));

    if std::mem::replace(&mut *lock(&LAST), now) != now {
        std::thread::spawn(|| follow(false));
    }
}

fn follow(forgotten: bool) {
    let mut registry = lock(&REGISTRY);

    let on = Settings::read().config.polkit.agent && !super::greet::active();

    if forgotten {
        registry.told = None;
    }

    let language = if crate::i18n::russian() { "ru_RU.UTF-8" } else { "en_US.UTF-8" };

    if registry.told.as_ref().is_some_and(|(_, told)| on && *told == language) || (!on && registry.told.is_none()) {
        if !on {
            set_trouble("");
        }

        return;
    }

    let Some(bus) = &*BUS else {
        return set_trouble(t("The system bus is not there", "Нет системной шины"));
    };

    if let Some((session, _)) = registry.told.take() {
        let _ = bus.call_method(Some(NAME), PATH, Some(AUTHORITY), "UnregisterAuthenticationAgent", &(subject(&session), OURS));
    }

    if !on {
        return set_trouble("");
    }

    if !registry.listening {
        let _ = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "StartServiceByName", &(NAME, 0u32));

        registry.listening = listen(bus);
    }

    let Some(session) = session() else {
        return set_trouble(t("The session is not known to logind", "Сеанс не известен logind"));
    };

    match bus.call_method(Some(NAME), PATH, Some(AUTHORITY), "RegisterAuthenticationAgent", &(subject(&session), language, OURS)) {
        Ok(_) => {
            registry.told = Some((session, language));

            set_trouble("");
        }
        Err(error) => {
            eprintln!("amend4: polkit takes another agent or none: {error}");

            let runs = matches!(&error, zbus::Error::MethodError(_, Some(text), _) if text.contains("already exists"));

            set_trouble(match runs {
                true => t("Another agent is running", "Уже запущен другой агент"),
                false => t("polkit does not answer", "polkit не отвечает"),
            });
        }
    }
}

fn set_trouble(text: &'static str) {
    if Asking::read().trouble != text {
        Asking::write().trouble = text;
    }
}

fn subject(session: &str) -> (&'static str, HashMap<&'static str, Value<'_>>) {
    ("unix-session", HashMap::from([("session-id", Value::from(session))]))
}

fn session() -> Option<String> {
    const LOGIND: &str = "org.freedesktop.login1";

    if let Some(session) = std::env::var("XDG_SESSION_ID").ok().filter(|id| !id.is_empty()) {
        return Some(session);
    }

    let bus = Bus::system();

    let me = unsafe { libc::getuid() };

    let user = bus.call(LOGIND, "/org/freedesktop/login1", "org.freedesktop.login1.Manager", "GetUser", &[me.into()]);

    let display = bus.property(LOGIND, user.text(), "org.freedesktop.login1.User", "Display");

    display.list().first().map(|id| String::from(id.text())).filter(|id| !id.is_empty())
}

fn listen(bus: &'static Connection) -> bool {
    let calls = || {
        let rule = MatchRule::builder().msg_type(Type::MethodCall).path(OURS)?.interface(AGENT)?.build();

        MessageIterator::for_match_rule(rule, bus, None)
    };

    let restarts = || {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .add_arg(NAME)?
            .build();

        MessageIterator::for_match_rule(rule, bus, None)
    };

    let (Ok(calls), Ok(restarts)) = (calls(), restarts()) else {
        return false;
    };

    let (to, requests) = channel();

    std::thread::spawn(move || take(bus, calls, &to));
    std::thread::spawn(move || requests.into_iter().for_each(|request| handle(bus, &request)));

    std::thread::spawn(move || {
        for change in restarts.flatten() {
            if change.body().deserialize::<(String, String, String)>().is_ok_and(|(_, _, new)| !new.is_empty()) {
                follow(true);
            }
        }
    });

    true
}

fn is_polkit(bus: &Connection, call: &Message) -> bool {
    const DBUS: &str = "org.freedesktop.DBus";

    let owner = bus
        .call_method(Some(DBUS), "/org/freedesktop/DBus", Some(DBUS), "GetNameOwner", &NAME)
        .ok()
        .and_then(|reply| reply.body().deserialize::<String>().ok());

    let header = call.header();

    owner.is_some() && header.sender().map(|sender| String::from(sender.as_str())) == owner
}

fn take(bus: &Connection, calls: MessageIterator, to: &Sender<Request>) {
    for call in calls.flatten() {
        if !is_polkit(bus, &call) {
            refuse(bus, &call, "org.freedesktop.DBus.Error.AccessDenied", "Only polkit may ask");

            continue;
        }

        let method = call.header().member().map(|name| name.to_string()).unwrap_or_default();

        match method.as_str() {
            "BeginAuthentication" => match Request::read(call.clone()) {
                Some(request) if request.action == KEEPASS && !lock(&TALK).is_empty() => {
                    let bus = bus.clone();

                    std::thread::spawn(move || handle(&bus, &request));
                }
                Some(request) => drop(to.send(request)),
                None => refuse(bus, &call, "org.freedesktop.DBus.Error.InvalidArgs", "This cannot be read"),
            },
            "CancelAuthentication" => {
                if let Ok(cookie) = call.body().deserialize::<String>() {
                    take_back(cookie);
                }

                let _ = bus.reply(&call.header(), &());
            }
            _ => refuse(bus, &call, "org.freedesktop.DBus.Error.UnknownMethod", "No such method"),
        }
    }
}

fn take_back(cookie: String) {
    let talk = lock(&TALK);

    match talk.iter().find(|(known, _)| *known == cookie) {
        Some((_, to)) => drop(to.send(Event::Cancel)),
        None => drop(lock(&CANCELLED).insert(cookie)),
    }
}

fn refuse(bus: &Connection, call: &Message, name: &str, text: &str) {
    let _ = bus.reply_error(&call.header(), name, &text);
}

fn handle(bus: &Connection, request: &Request) {
    let (to, events) = channel();

    {
        let mut talk = lock(&TALK);

        if lock(&CANCELLED).remove(&request.cookie) {
            return refuse_cancelled(bus, request);
        }

        talk.push((request.cookie.clone(), to.clone()));
    }

    let allowed = !request.users.is_empty() && converse(request, &to, &events);

    lock(&TALK).retain(|(cookie, _)| *cookie != request.cookie);
    *lock(&PUT) = Some(Put::default());

    Asking::write().asks.retain(|ask| ask.cookie != request.cookie);

    if allowed {
        let _ = bus.reply(&request.call.header(), &());
    } else {
        refuse_cancelled(bus, request);
    }
}

fn refuse_cancelled(bus: &Connection, request: &Request) {
    refuse(bus, &request.call, "org.freedesktop.PolicyKit1.Error.Cancelled", "Authentication was cancelled");
}

fn change(cookie: &str, change: impl FnOnce(&mut Ask)) {
    if let Some(ask) = Asking::write().asks.iter_mut().find(|ask| ask.cookie == cookie) {
        change(ask);
    }
}

fn converse(request: &Request, to: &Sender<Event>, events: &Receiver<Event>) -> bool {
    let mut user = 0;
    let mut round = 0;

    Panels::close();

    *lock(&PUT) = Some(Put::default());

    {
        let mut asking = Asking::write();

        asking.shown = motion::animation(260);
        asking.shown.to(1.0);

        asking.asks.push(Ask {
            cookie: request.cookie.clone(),
            icon: if request.action == KEEPASS { "keepassxc" } else { "" },
            fills: request.can_be_filled(),
            message: request.message.clone(),
            what: request.what.clone(),
            user: request.users[0].clone(),
            others: request.users.len() > 1,
            ..Ask::default()
        });
    }

    if Settings::read().config.polkit.fill && request.can_be_filled() {
        ask_vault(&request.cookie, &request.users[0], false, to);
    }

    let start = |user: usize, round| Helper::start(&request.users[user], &request.cookie, round, to);

    let first = speaks_first();

    let mut helper = if first { start(user, round) } else { None };
    let mut waits = false;
    let mut answered = false;
    let mut early: Option<String> = None;
    let mut complaint: Option<String> = None;

    let gone = || Some((String::from(t("polkit cannot check passwords here", "polkit здесь не может проверить пароль")), true));

    if first && helper.is_none() {
        change(&request.cookie, |ask| ask.note = gone());
    }

    let until = (request.action == KEEPASS).then(|| Instant::now() + KEEPASS_WAITS);

    let next = || match until {
        Some(until) => events.recv_timeout(until.saturating_duration_since(Instant::now())).ok(),
        None => events.recv().ok(),
    };

    while let Some(event) = next() {
        match event {
            Event::Cancel => return false,
            Event::Said(from, _) if from != round => {}
            Event::Said(_, Said::Right) => return true,
            Event::Said(_, Said::Asks { text, plain }) => {
                waits = true;

                change(&request.cookie, |ask| ask.finger = false);

                let password = is_password(&text);

                if !password {
                    early = None;
                }

                change(&request.cookie, |ask| {
                    ask.plain = plain;
                    ask.question = if password { String::new() } else { text };
                    ask.checking = early.is_some();
                });
            }
            Event::Said(_, Said::Tells { text, wrong }) => {
                let finger = finger::understood(&text);
                let text = finger.map_or(text, String::from);

                if finger.is_some() {
                    change(&request.cookie, |ask| ask.finger = true);
                }

                if finger.is_some() && !wrong && complaint.is_some() {
                    continue;
                }

                if wrong {
                    complaint = Some(text.clone());
                }

                change(&request.cookie, |ask| ask.note = Some((text, wrong)));
            }
            Event::Said(_, Said::Wrong) => {
                let note = match complaint.take() {
                    Some(text) => Some((text, true)),
                    None if answered => Some((String::from(t("Wrong password", "Неверный пароль")), true)),
                    None => gone(),
                };

                round += 1;
                helper = if first && answered { start(user, round) } else { None };
                waits = false;
                early = None;

                answered = false;

                change(&request.cookie, |ask| {
                    ask.checking = false;
                    ask.plain = false;
                    ask.question.clear();
                    ask.note = note;
                });
            }
            Event::Typed(text) => {
                if helper.is_none() {
                    round += 1;
                    helper = start(user, round);
                }

                let begun = helper.is_some();

                early = begun.then_some(text);

                change(&request.cookie, |ask| {
                    ask.checking = begun;

                    ask.note = match () {
                        () if !begun => gone(),
                        () if ask.finger => Some((String::from(t("The password is next, the reader still waits", "Пароль проверю следом, считыватель ещё ждёт палец")), false)),
                        () => None,
                    };
                });
            }
            Event::NextUser => {
                user = (user + 1) % request.users.len();
                round += 1;
                waits = false;
                answered = false;
                early = None;
                complaint = None;

                helper = if first { start(user, round) } else { None };

                let note = if first && helper.is_none() { gone() } else { None };

                *lock(&PUT) = Some(Put::default());

                change(&request.cookie, |ask| {
                    ask.user.clone_from(&request.users[user]);
                    ask.checking = false;
                    ask.plain = false;
                    ask.question.clear();
                    ask.filling = false;
                    ask.aside = false;
                    ask.note = note;
                });

                if Settings::read().config.polkit.fill && request.can_be_filled() {
                    ask_vault(&request.cookie, &request.users[user], false, to);
                }
            }
            Event::Fill => {
                if request.can_be_filled() && !Asking::read().asks.iter().any(|ask| ask.cookie == request.cookie && ask.filling) {
                    ask_vault(&request.cookie, &request.users[user], true, to);
                }
            }
            Event::Aside => change(&request.cookie, |ask| ask.aside = true),
            Event::Filled { user: whose, .. } if whose != request.users[user] => {}
            Event::Filled { wanted, result, .. } => {
                let note = match result {
                    Ok(password) => {
                        *lock(&PUT) = Some(Put { text: password, gently: !wanted });

                        None
                    }
                    Err(_) if !wanted => None,
                    Err(trouble) => Some((trouble.told(vaults::source()), true)),
                };

                change(&request.cookie, |ask| {
                    ask.filling = false;
                    ask.aside = false;

                    if note.is_some() || wanted {
                        ask.note = note;
                    }
                });
            }
        }

        if waits && let (Some(text), Some(helper)) = (early.take(), &mut helper) {
            waits = false;
            answered = true;

            helper.say(&text);
        }
    }

    false
}

fn speaks_first() -> bool {
    const FOLDERS: [&str; 3] = ["/etc/pam.d", "/usr/lib/pam.d", "/usr/share/pam.d"];
    const FILES: [&str; 5] = ["polkit-1", "system-auth", "common-auth", "system-login", "password-auth"];

    let texts = FILES.iter().flat_map(|file| FOLDERS.iter().map(move |folder| format!("{folder}/{file}")));

    texts.filter_map(|path| std::fs::read_to_string(path).ok()).any(|text| has_reader(&text))
}

fn has_reader(rules: &str) -> bool {
    const READERS: [&str; 5] = ["pam_fprintd", "pam_u2f", "pam_howdy", "howdy", "pam_pkcs11"];

    rules
        .lines()
        .map(|line| line.trim_start().trim_start_matches('-'))
        .any(|line| line.starts_with("auth") && READERS.iter().any(|reader| line.contains(reader)))
}

fn is_password(question: &str) -> bool {
    let question = question.trim().trim_end_matches(':').to_lowercase();

    question.is_empty() || question.ends_with("password") || question.starts_with("пароль")
}

fn ask_vault(cookie: &str, user: &str, wanted: bool, to: &Sender<Event>) {
    let (title, source) = {
        let polkit = &Settings::read().config.polkit;

        (polkit.entry.clone(), polkit.source)
    };

    let (user, to) = (String::from(user), to.clone());

    change(cookie, |ask| ask.filling = true);

    std::thread::spawn(move || {
        let aside = || drop(to.send(Event::Aside));

        let result = vaults::password(source, &title, &user, wanted, &aside);

        let _ = to.send(Event::Filled { user, wanted, result });
    });
}

struct Helper {
    into: Box<dyn Write + Send>,
    end: End,
}

enum End {
    Socket(UnixStream),
    Program(Child),
}

impl Helper {
    fn start(user: &str, cookie: &str, round: u32, to: &Sender<Event>) -> Option<Self> {
        let begun = Self::by_socket(user).or_else(|_| Self::by_program(user));

        let (mut helper, from) = begun.inspect_err(|error| eprintln!("amend4: the helper of polkit: {error}")).ok()?;

        helper.line(cookie).ok()?;

        let to = to.clone();

        std::thread::spawn(move || {
            for line in BufReader::new(from).split(b'\n').map_while(Result::ok) {
                let Some(said) = read(&line) else {
                    continue;
                };

                let last = matches!(said, Said::Right | Said::Wrong);

                let _ = to.send(Event::Said(round, said));

                if last {
                    return;
                }
            }

            let _ = to.send(Event::Said(round, Said::Wrong));
        });

        Some(helper)
    }

    fn by_socket(user: &str) -> io::Result<(Self, Box<dyn Read + Send>)> {
        let stream = UnixStream::connect("/run/polkit/agent-helper.socket")?;

        let from = Box::new(stream.try_clone()?);

        let mut helper = Self { into: Box::new(stream.try_clone()?), end: End::Socket(stream) };

        helper.line(user)?;

        Ok((helper, from))
    }

    fn by_program(user: &str) -> io::Result<(Self, Box<dyn Read + Send>)> {
        const PLACES: [&str; 5] = [
            "/usr/lib/polkit-1/polkit-agent-helper-1",
            "/usr/libexec/polkit-agent-helper-1",
            "/usr/libexec/polkit-1/polkit-agent-helper-1",
            "/usr/lib/policykit-1/polkit-agent-helper-1",
            "/run/wrappers/bin/polkit-agent-helper-1",
        ];
        const RUNS_AS_OWNER: u32 = 0o4000;

        let path = PLACES
            .into_iter()
            .map(PathBuf::from)
            .find(|path| path.metadata().is_ok_and(|data| data.is_file() && data.uid() == 0 && data.mode() & RUNS_AS_OWNER != 0))
            .ok_or(io::ErrorKind::NotFound)?;

        let mut child = Command::new(path).arg(user).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;

        let (Some(into), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };

        Ok((Self { into: Box::new(into), end: End::Program(child) }, Box::new(from)))
    }

    fn line(&mut self, text: &str) -> io::Result<()> {
        let line = format!("{}\n", text.split('\n').next().unwrap_or_default());

        self.into.write_all(line.as_bytes())?;
        self.into.flush()
    }

    fn say(&mut self, text: &str) {
        let _ = self.line(text);
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        match &mut self.end {
            End::Socket(stream) => drop(stream.shutdown(Shutdown::Both)),
            End::Program(child) => {
                self.into = Box::new(io::sink());

                for _ in 0..20 {
                    if !matches!(child.try_wait(), Ok(None)) {
                        return;
                    }

                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}

fn read(line: &[u8]) -> Option<Said> {
    let line = unescaped(line);

    let (word, text) = line.split_once(' ').unwrap_or((&line, ""));

    let text = String::from(text.trim());

    match word {
        "PAM_PROMPT_ECHO_OFF" => Some(Said::Asks { text, plain: false }),
        "PAM_PROMPT_ECHO_ON" => Some(Said::Asks { text, plain: true }),
        "PAM_ERROR_MSG" => Some(Said::Tells { text, wrong: true }),
        "PAM_TEXT_INFO" => Some(Said::Tells { text, wrong: false }),
        "SUCCESS" => Some(Said::Right),
        "FAILURE" => Some(Said::Wrong),
        _ => None,
    }
}

fn unescaped(line: &[u8]) -> String {
    let mut bytes = Vec::new();
    let mut rest = line.iter().copied().peekable();

    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);

            continue;
        }

        match rest.next() {
            Some(digit @ b'0'..=b'7') => {
                let mut number = u32::from(digit - b'0');

                for _ in 0..2 {
                    if let Some(next) = rest.next_if(|next| (b'0'..=b'7').contains(next)) {
                        number = number * 8 + u32::from(next - b'0');
                    }
                }

                bytes.push(number as u8);
            }
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(b'r') => bytes.push(b'\r'),
            Some(b'b') => bytes.push(8),
            Some(b'f') => bytes.push(12),
            Some(b'v') => bytes.push(11),
            Some(other) => bytes.push(other),
            None => {}
        }
    }

    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_is_understood() {
        let asks = |text: &str, plain| Some(Said::Asks { text: String::from(text), plain });
        let tells = |text: &str, wrong| Some(Said::Tells { text: String::from(text), wrong });

        assert_eq!(read(b"PAM_PROMPT_ECHO_OFF Password: "), asks("Password:", false));
        assert_eq!(read(b"PAM_PROMPT_ECHO_ON Code: "), asks("Code:", true));
        assert_eq!(read(br"PAM_PROMPT_ECHO_OFF \320\237\320\260\321\200\320\276\320\273\321\214:"), asks("Пароль:", false));
        assert_eq!(read(br#"PAM_ERROR_MSG a \"b\" \\ c\nd"#), tells("a \"b\" \\ c\nd", true));
        assert_eq!(read(b"PAM_TEXT_INFO Touch the reader"), tells("Touch the reader", false));
        assert_eq!(read(b"SUCCESS"), Some(Said::Right));
        assert_eq!(read(b"FAILURE"), Some(Said::Wrong));
        assert_eq!(read(b"SUCCESSFUL"), None);
        assert_eq!(read(b""), None);
    }

    #[test]
    fn other_questions_are_shown() {
        assert!(is_password("Password:"));
        assert!(is_password("[sudo] password: "));
        assert!(is_password("Пароль: "));
        assert!(!is_password("Verification code:"));
    }

    #[test]
    fn readers_are_noticed() {
        assert!(has_reader("#%PAM-1.0\nauth sufficient pam_fprintd.so\nauth include system-auth\n"));
        assert!(has_reader("-auth sufficient /usr/lib/security/pam_u2f.so cue\n"));
        assert!(!has_reader("#auth sufficient pam_fprintd.so\nauth required pam_unix.so\npassword optional pam_u2f.so\n"));
    }

    #[test]
    fn root_has_a_name() {
        assert_eq!(user_name(0).as_deref(), Some("root"));
        assert_eq!(user_name(u32::MAX - 7), None);
    }
}
