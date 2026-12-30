use std::fs;
use std::process::{Command, Stdio};

use serde::Deserialize;

use super::find;
use super::vaults::{Entry, Standing, Trouble, run};
use crate::config::Source;
use crate::paths;

const PROGRAM: &str = "rbw";

#[derive(Deserialize)]
struct Item {
    id: String,
    name: Option<String>,
    user: Option<String>,
    uris: Option<Vec<String>>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize, Default)]
struct Rules {
    email: Option<String>,
    base_url: Option<String>,
}

#[derive(Default, PartialEq, Debug)]
pub struct Account {
    pub email: String,
    pub server: String,
}

impl Account {
    pub fn read() -> Self {
        let text = fs::read_to_string(paths::settings("rbw/config.json")).unwrap_or_default();
        let rules: Rules = serde_json::from_str(&text).unwrap_or_default();

        Self { email: rules.email.unwrap_or_default(), server: rules.base_url.unwrap_or_default() }
    }

    pub fn is_known(&self) -> bool {
        let end = format!(":{}.json", self.email);

        fs::read_dir(paths::cached("rbw")).is_ok_and(|files| files.flatten().any(|file| file.file_name().to_string_lossy().ends_with(&end)))
    }

    pub fn needs_a_key(&self) -> bool {
        let host = self.server.split("://").last().unwrap_or_default().split(['/', ':']).next().unwrap_or_default();

        host.is_empty() || ["bitwarden.com", "bitwarden.eu"].iter().any(|known| host == *known || host.ends_with(&format!(".{known}")))
    }
}

fn rbw(words: &[&str]) -> Result<String, Trouble> {
    run(Command::new(PROGRAM).args(words))
}

fn is_open() -> bool {
    Command::new(PROGRAM).arg("unlocked").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

pub fn standing() -> Standing {
    match () {
        () if find(PROGRAM).is_none() => Standing::Not(Trouble::Absent),
        () if Account::read().email.is_empty() => Standing::Not(Trouble::Off),
        () if is_open() => Standing::Open,
        () => Standing::Not(Trouble::Locked),
    }
}

pub fn unlock() -> Result<(), Trouble> {
    rbw(&["unlock"]).map(drop)
}

pub fn register() -> Result<(), Trouble> {
    rbw(&["register"])?;

    unlock()
}

fn open(wanted: bool, aside: &dyn Fn()) -> Result<(), Trouble> {
    match standing() {
        Standing::Open => Ok(()),
        Standing::Not(Trouble::Locked) if wanted => {
            aside();

            unlock()
        }
        Standing::Not(trouble) => Err(trouble),
    }
}

pub fn entries(wanted: bool, aside: &dyn Fn()) -> Result<Vec<Entry>, Trouble> {
    open(wanted, aside)?;

    read(&rbw(&["list", "--raw"])?).ok_or(Trouble::Failed)
}

fn read(list: &str) -> Option<Vec<Entry>> {
    let items: Vec<Item> = serde_json::from_str(list).ok()?;

    let entry = |item: Item| {
        let addresses = item.uris.unwrap_or_default();
        let address = addresses.iter().find(|address| address.starts_with("http")).or(addresses.first()).cloned();

        Entry {
            title: item.name.unwrap_or_default(),
            user: item.user.unwrap_or_default(),
            address: address.unwrap_or_default(),
            from: Source::Bitwarden,
            key: item.id,
        }
    };

    Some(items.into_iter().filter(|item| item.kind.as_deref().is_none_or(|kind| kind == "Login")).map(entry).collect())
}

pub fn password_of(entry: &Entry, aside: &dyn Fn()) -> Result<String, Trouble> {
    open(true, aside)?;

    let said = rbw(&["get", "--", &entry.key])?;

    Ok(String::from(said.strip_suffix('\n').unwrap_or(&said)))
}

pub fn set_email(email: &str) -> Result<(), Trouble> {
    set("email", email.trim())
}

pub fn set_server(server: &str) -> Result<(), Trouble> {
    set("base_url", &address(server))
}

fn address(server: &str) -> String {
    let server = server.trim().trim_end_matches('/');

    if server.is_empty() || server.contains("://") { String::from(server) } else { format!("https://{server}") }
}

fn set(name: &str, value: &str) -> Result<(), Trouble> {
    if find(PROGRAM).is_none() {
        return Err(Trouble::Absent);
    }

    if value.is_empty() { rbw(&["config", "unset", name]) } else { rbw(&["config", "set", name, "--", value]) }.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_logins_are_read() {
        let list = r#"[
            {"id": "1", "name": "github", "user": "anna", "folder": null, "uris": ["androidapp://x", "https://github.com"], "type": "Login"},
            {"id": "2", "name": "note", "user": null, "folder": null, "uris": null, "type": "SecureNote"},
            {"id": "3", "name": "amend4", "user": null, "folder": null, "uris": [], "type": "Login"}
        ]"#;

        let entries = read(list).unwrap();

        assert_eq!(entries.iter().map(|entry| entry.key.as_str()).collect::<Vec<_>>(), ["1", "3"]);
        assert_eq!((entries[0].address.as_str(), entries[0].user.as_str()), ("https://github.com", "anna"));
        assert!(entries[1].user.is_empty() && entries[1].address.is_empty());
        assert_eq!(read("rbw: nothing"), None);
    }

    #[test]
    fn only_the_servers_of_bitwarden_want_a_key() {
        let needs = |server: &str| Account { email: String::new(), server: address(server) }.needs_a_key();

        assert!(needs("") && needs("vault.bitwarden.eu/") && needs("https://vault.bitwarden.com"));
        assert!(!needs("https://pass.example.org") && !needs("bitwarden.example.org") && !needs("http://127.0.0.1:8222"));
        assert_eq!(address(" pass.example.org/ "), "https://pass.example.org");
    }
}
