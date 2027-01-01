//! Who uses this session, and the picture they have chosen for themselves.

use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};

use amane::Service;

use super::greet;
use super::held::shared;
use crate::paths;

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Account {
    pub login: String,
    pub name: String,
    pub picture: Option<PathBuf>,
}

shared!(Account);

impl Service for Account {
    fn new() -> Self {
        // on the login screen it is whoever is about to log in
        if let Some(person) = greet::person() {
            return Self { login: person.login, name: person.name, picture: greet::face() };
        }

        // SAFETY: only asks for a number
        let (login, name) = entry(unsafe { libc::getuid() }).unwrap_or_default();

        let login = if login.is_empty() { std::env::var("USER").unwrap_or_default() } else { login };

        Self { picture: picture(&login), login, name }
    }

    fn listen() {}
}

impl Account {
    /// What to call them.
    pub fn shown(&self) -> &str {
        if self.name.is_empty() { &self.login } else { &self.name }
    }
}

/// Where login screens and settings of other desktops look for a picture, too.
fn picture(login: &str) -> Option<PathBuf> {
    let home = paths::home();

    [home.join(".face"), home.join(".face.icon"), Path::new("/var/lib/AccountsService/icons").join(login)].into_iter().find(|path| path.is_file())
}

/// The login and the name of a user, by the number.
pub fn entry(number: u32) -> Option<(String, String)> {
    let mut room = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();

    // SAFETY: it is made of numbers and of pointers, which may be empty
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };

    // SAFETY: all of it lives longer than the call, and it is told how much room there is
    let answer = unsafe { libc::getpwuid_r(number, &raw mut entry, room.as_mut_ptr(), room.len(), &raw mut found) };

    if answer != 0 || found.is_null() {
        return None;
    }

    // SAFETY: what it points to is in the room above, which is still there
    let text = |from: *const c_char| if from.is_null() { String::new() } else { unsafe { CStr::from_ptr(from) }.to_string_lossy().into_owned() };

    let about = text(entry.pw_gecos);

    // after the name come the office and the phone
    Some((text(entry.pw_name), String::from(about.split(',').next().unwrap_or("").trim())))
}
