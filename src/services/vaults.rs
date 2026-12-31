use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use amane::Service;

use super::held::shared;
use super::bitwarden::{self, Account};
use super::{keepass, pass};
use crate::config::{Settings, Source};
use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trouble {
    Absent,
    Off,
    Locked,
    Missing,
    Refused,
    Failed,
}

impl Trouble {
    pub fn text(self, source: Source) -> &'static str {
        match (self, source) {
            (Self::Absent, Source::Bitwarden) => t("It takes the package rbw", "Нужен пакет rbw"),
            (Self::Absent, _) => t("Not installed", "Не установлено"),
            (Self::Off, Source::Keepass) => t("Turn on KeePassXC in the settings, under General", "Включите KeePassXC в настройках, в «Общие»"),
            (Self::Off, Source::Bitwarden) => t("Sign in to Bitwarden in the settings, under General", "Войдите в Bitwarden в настройках, в «Общие»"),
            (Self::Off, Source::Pass) => t("There is no folder ~/.password-store", "Нет папки ~/.password-store"),
            (Self::Locked, _) => t("Locked", "Заблокировано"),
            (Self::Missing, _) => t("There is no such entry", "Такой записи нет"),
            (Self::Refused, _) => t("Access was not given", "Доступ не получен"),
            (Self::Failed, _) => t("It did not answer", "Нет ответа"),
        }
    }

    pub fn told(self, source: Source) -> String {
        format!("{}: {}", source.name(), self.text(source))
    }
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Keepass => "KeePassXC",
            Self::Bitwarden => "Bitwarden",
            Self::Pass => "pass",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub user: String,
    pub address: String,
    pub from: Source,
    pub key: String,
}

#[derive(Debug, PartialEq, Default)]
pub struct Secret {
    pub user: String,
    pub password: String,
}

pub fn source() -> Source {
    Settings::read().config.polkit.source
}

pub fn is_off(source: Source) -> bool {
    source == Source::Keepass && !Settings::read().config.polkit.keepass
}

pub fn entries(source: Source, aside: &dyn Fn()) -> Result<Vec<Entry>, Trouble> {
    if is_off(source) {
        return Err(Trouble::Off);
    }

    let mut entries = match source {
        Source::Keepass => keepass::entries(aside),
        Source::Bitwarden => bitwarden::entries(true, aside),
        Source::Pass => pass::entries(),
    }?;

    entries.sort_by_key(|entry| (entry.title.to_lowercase(), entry.user.to_lowercase()));

    Ok(entries)
}

pub fn name_of(entry: &Entry, aside: &dyn Fn()) -> Result<Secret, Trouble> {
    match entry.from {
        Source::Pass if entry.user.is_empty() => secret_of(entry, aside),
        _ => Ok(Secret { user: entry.user.clone(), password: String::new() }),
    }
}

pub fn secret_of(entry: &Entry, aside: &dyn Fn()) -> Result<Secret, Trouble> {
    let with = |password| Secret { user: entry.user.clone(), password };

    match entry.from {
        Source::Keepass => keepass::password_of(entry, aside).map(with),
        Source::Bitwarden => bitwarden::password_of(entry, aside).map(with),
        Source::Pass => pass::secret_of(entry, true, aside),
    }
}

pub fn password(source: Source, title: &str, user: &str, wanted: bool, aside: &dyn Fn()) -> Result<String, Trouble> {
    if is_off(source) {
        return Err(Trouble::Off);
    }

    match source {
        Source::Keepass => keepass::password(title, user, wanted, aside),
        Source::Bitwarden => {
            let entry = choose(bitwarden::entries(wanted, aside)?, title, user).ok_or(Trouble::Missing)?;

            bitwarden::password_of(&entry, aside)
        }
        Source::Pass => {
            let entry = choose(pass::entries()?, title, user).ok_or(Trouble::Missing)?;
            let secret = pass::secret_of(&entry, wanted, aside)?;

            if secret.user.is_empty() || secret.user == user { Ok(secret.password) } else { Err(Trouble::Missing) }
        }
    }
}

fn choose(entries: Vec<Entry>, title: &str, user: &str) -> Option<Entry> {
    let whole = format!("{title}/{user}");

    let fits = |entry: &Entry| match entry.title == title {
        true => entry.user.is_empty() || entry.user == user,
        false => entry.from == Source::Pass && entry.key == whole,
    };

    entries.into_iter().filter(fits).max_by_key(|entry| entry.user == user || entry.key == whole)
}

pub fn run(command: &mut Command) -> Result<String, Trouble> {
    const PATIENCE: Duration = Duration::from_secs(120);

    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|_| Trouble::Failed)?;

    let mut out = child.stdout.take().ok_or(Trouble::Failed)?;

    let (tell, told) = channel();

    thread::spawn(move || {
        let mut said = Vec::new();

        let _ = tell.send(out.read_to_end(&mut said).map(|_| said));
    });

    let said = told.recv_timeout(PATIENCE);

    if said.is_err() {
        let _ = child.kill();
    }

    let ended = child.wait().map_err(|_| Trouble::Failed)?;

    match said {
        Ok(Ok(said)) if ended.success() => String::from_utf8(said).map_err(|_| Trouble::Failed),
        _ => Err(Trouble::Refused),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Standing {
    Open,
    Not(Trouble),
}

#[derive(Default)]
pub struct Vault {
    standing: Option<Standing>,
    pub busy: bool,
    pub is_known: bool,
    pub account: Account,
    trouble: Option<Trouble>,
}

shared!(Vault);

impl Service for Vault {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        refresh();
    }
}

impl Vault {
    pub fn is_open(&self) -> bool {
        self.standing == Some(Standing::Open)
    }

    pub fn is_absent(&self) -> bool {
        self.standing == Some(Standing::Not(Trouble::Absent))
    }

    pub fn about(&self, source: Source) -> String {
        match (self.trouble, self.standing) {
            _ if self.busy => String::from(t("One moment", "Секунду")),
            (Some(trouble), _) => String::from(trouble.text(source)),
            (None, None) => String::new(),
            (None, Some(Standing::Open)) => String::from(t("Works", "Работает")),
            (None, Some(Standing::Not(Trouble::Off))) if source == Source::Keepass => String::from(t("Choose KeePassXC in the row below too", "Выберите KeePassXC и в строке ниже")),
            (None, Some(Standing::Not(Trouble::Off))) if source == Source::Bitwarden => String::from(t("Enter the e-mail of the account", "Укажите почту аккаунта")),
            (None, Some(Standing::Not(Trouble::Locked))) if !self.is_known => String::from(t("Not signed in yet", "Вход ещё не выполнен")),
            (None, Some(Standing::Not(trouble))) => String::from(trouble.text(source)),
        }
    }
}

impl Vault {
    pub fn shows_nothing(&self) -> bool {
        self.standing == Some(Standing::Not(Trouble::Off))
    }
}

pub fn refresh() {
    thread::spawn(look);
}

fn look() {
    let source = source();

    let standing = match source {
        _ if is_off(source) => Standing::Not(Trouble::Off),
        Source::Keepass => match keepass::own_standing() {
            keepass::Standing::Open => Standing::Open,
            keepass::Standing::Locked => Standing::Not(Trouble::Locked),
            _ => Standing::Not(Trouble::Off),
        },
        Source::Bitwarden => bitwarden::standing(),
        Source::Pass => pass::standing(),
    };

    let account = if source == Source::Bitwarden { Account::read() } else { Account::default() };
    let is_known = source != Source::Bitwarden || account.is_known();

    let mut vault = Vault::write();

    (vault.standing, vault.is_known, vault.account) = (Some(standing), is_known, account);
}

pub fn choose_source(source: Source) {
    Vault::write().trouble = None;

    Settings::change(|config| config.polkit.source = source);

    refresh();
}

pub fn act(act: impl FnOnce() -> Result<(), Trouble> + Send + 'static) {
    {
        let mut vault = Vault::write();

        if vault.busy {
            return;
        }

        (vault.busy, vault.trouble) = (true, None);
    }

    thread::spawn(move || {
        let trouble = act().err();

        look();

        let mut vault = Vault::write();

        (vault.busy, vault.trouble) = (false, trouble);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(from: Source, key: &str, title: &str, user: &str) -> Entry {
        Entry { title: title.into(), user: user.into(), address: String::new(), from, key: key.into() }
    }

    #[test]
    fn nobody_gets_the_entry_of_somebody_else() {
        let all = || [("1", "root"), ("2", ""), ("3", "me")].map(|(key, user)| entry(Source::Bitwarden, key, "amend4", user)).to_vec();

        let key = |entries, user| choose(entries, "amend4", user).map(|entry| entry.key);

        assert_eq!(key(all(), "me").as_deref(), Some("3"));
        assert_eq!(key(all(), "root").as_deref(), Some("1"));
        assert_eq!(key(all(), "them").as_deref(), Some("2"));
        assert_eq!(key(vec![entry(Source::Bitwarden, "1", "amend4", "root")], "me"), None);
        assert_eq!(key(vec![entry(Source::Bitwarden, "amend4/me", "other", "me")], "me"), None);
    }

    #[test]
    fn a_folder_can_hold_the_names() {
        let all = ["amend4", "amend4/me", "amend4/root"].map(|key| entry(Source::Pass, key, key, "")).to_vec();

        assert_eq!(choose(all.clone(), "amend4", "me").unwrap().key, "amend4/me");
        assert_eq!(choose(all, "amend4", "them").unwrap().key, "amend4");
    }

    #[test]
    #[ignore = "needs rbw with a locked test account"]
    fn bitwarden_gives_the_password() {
        let ask = |title, user, wanted| password(Source::Bitwarden, title, user, wanted, &|| {});

        assert_eq!(ask("amend4", "anna", false), Err(Trouble::Locked));
        assert_eq!(ask("amend4", "anna", true), Ok(String::from("root-pw")));
        assert_eq!(ask("amend4", "bob", true), Err(Trouble::Missing));
        assert_eq!(ask("not there", "anna", false), Err(Trouble::Missing));
    }

    #[test]
    #[ignore = "needs a password store with a locked test key"]
    fn pass_gives_the_password() {
        let ask = |title, user, wanted| password(Source::Pass, title, user, wanted, &|| {});

        assert_eq!(ask("amend4", "anna", false), Err(Trouble::Locked));
        assert_eq!(ask("amend4", "anna", true), Ok(String::from("root-pw")));
        assert_eq!(ask("amend4", "anna", false), Ok(String::from("root-pw")));
        assert_eq!(ask("not there", "anna", true), Err(Trouble::Missing));

        let entries = entries(Source::Pass, &|| {}).unwrap();
        let secret = secret_of(entries.iter().find(|entry| entry.address == "github.com").unwrap(), &|| {});

        assert_eq!(secret, Ok(Secret { user: "anna-gh".into(), password: "secret-1".into() }));
    }

    #[test]
    fn what_a_program_says_is_only_taken_when_it_ends_well() {
        assert_eq!(run(Command::new("sh").args(["-c", "echo yes"])), Ok(String::from("yes\n")));
        assert_eq!(run(Command::new("sh").args(["-c", "echo no; exit 1"])), Err(Trouble::Refused));
        assert_eq!(run(&mut Command::new("/not/there")), Err(Trouble::Failed));
    }
}
