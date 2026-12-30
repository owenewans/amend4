use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::find;
use super::vaults::{Entry, Secret, Standing, Trouble, run};
use crate::config::Source;
use crate::paths;

const PROGRAM: &str = "gpg";
const DEEPEST: usize = 8;

fn store() -> Option<PathBuf> {
    let named = env::var_os("PASSWORD_STORE_DIR").filter(|path| !path.is_empty()).map(PathBuf::from);

    named.into_iter().chain([paths::home().join(".password-store"), paths::data("gopass/stores/root")]).find(|folder| folder.is_dir())
}

pub fn standing() -> Standing {
    match () {
        () if find(PROGRAM).is_none() => Standing::Not(Trouble::Absent),
        () if store().is_none() => Standing::Not(Trouble::Off),
        () => Standing::Open,
    }
}

pub fn entries() -> Result<Vec<Entry>, Trouble> {
    if let Standing::Not(trouble) = standing() {
        return Err(trouble);
    }

    let mut names = Vec::new();

    collect(&store().ok_or(Trouble::Off)?, "", DEEPEST, &mut names);

    Ok(names.iter().map(|name| entry(name)).collect())
}

fn collect(folder: &Path, before: &str, left: usize, names: &mut Vec<String>) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(name) = file.file_name().into_string() else {
            continue;
        };

        if name.starts_with('.') {
            continue;
        }

        if file.path().is_dir() {
            if left > 0 {
                collect(&file.path(), &format!("{before}{name}/"), left - 1, names);
            }
        } else if let Some(name) = name.strip_suffix(".gpg") {
            names.push(format!("{before}{name}"));
        }
    }
}

fn entry(name: &str) -> Entry {
    let is_site = |part: &str| part.contains('.') && !part.contains('@');

    let (title, user) = match name.rsplit_once('/') {
        Some((before, user)) if is_site(before.rsplit('/').next().unwrap_or_default()) => (before, user),
        _ => (name, ""),
    };

    let address = title.rsplit('/').find(|part| is_site(part)).unwrap_or_default();

    Entry { title: title.into(), user: user.into(), address: address.into(), from: Source::Pass, key: name.into() }
}

pub fn secret_of(entry: &Entry, wanted: bool, aside: &dyn Fn()) -> Result<Secret, Trouble> {
    let file = store().ok_or(Trouble::Off)?.join(format!("{}.gpg", entry.key));

    let open = |quietly: bool| {
        let mut command = Command::new(PROGRAM);

        command.args(["--quiet", "--batch", "--yes"]);

        if quietly {
            command.args(["--pinentry-mode", "error"]).stderr(Stdio::null());
        }

        run(command.args(["--decrypt", "--"]).arg(&file))
    };

    let text = match open(true) {
        Err(Trouble::Refused) if wanted => {
            aside();

            open(false)?
        }
        Err(Trouble::Refused) => return Err(Trouble::Locked),
        other => other?,
    };

    Ok(read(&text, &entry.user))
}

fn read(text: &str, known: &str) -> Secret {
    const NAMES: [&str; 5] = ["login", "username", "user", "email", "e-mail"];

    let mut lines = text.lines();

    let password = String::from(lines.next().unwrap_or_default());

    let named = lines.filter_map(|line| line.split_once(':')).find(|(name, _)| NAMES.contains(&name.trim().to_lowercase().as_str()));

    Secret { user: named.map_or(known, |(_, user)| user.trim()).into(), password }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_file_tells_the_site_and_the_user() {
        let parts = |name| {
            let entry = entry(name);

            [entry.title, entry.user, entry.address, entry.key].join("|")
        };

        assert_eq!(parts("amend4"), "amend4|||amend4");
        assert_eq!(parts("web/github.com"), "web/github.com||github.com|web/github.com");
        assert_eq!(parts("mail/example.org/anna"), "mail/example.org|anna|example.org|mail/example.org/anna");
        assert_eq!(parts("example.org/anna@example.org"), "example.org|anna@example.org|example.org|example.org/anna@example.org");
        assert_eq!(parts("mail/anna@example.org"), "mail/anna@example.org|||mail/anna@example.org");
    }

    #[test]
    fn the_password_is_the_first_line() {
        let secret = |user: &str, password: &str| Secret { user: user.into(), password: password.into() };

        assert_eq!(read("one two\nurl: https://x.org\nLogin: anna\n", "me"), secret("anna", "one two"));
        assert_eq!(read("one\n", "me"), secret("me", "one"));
        assert_eq!(read("", ""), secret("", ""));
    }
}
