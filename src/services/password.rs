//! Whether a password is the right one, and locking the screen.
//!
//! Only root may read the passwords of a system. `su` is on every one of them and may, whichever way
//! they are kept there, so it is asked: it runs a command that does nothing when the password fits.
//!
//! Amane asks libpam instead. The functions of it that Amane calls are here too, and take its place.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{io, ptr};

use amane::Lock;

use super::{greet, locking};
use super::notify::Note;
use crate::i18n::t;
use crate::ui::icons;

/// Locks the screen, unless nobody could unlock it again.
pub fn lock() {
    std::thread::spawn(|| lock_now(true));
}

/// The same for what has to wait for it. Whether it is being locked. Without `moves` it is there at
/// once, for what does not leave it the time.
pub fn lock_now(moves: bool) -> bool {
    if Lock::active() {
        return true;
    }

    // taken while `su` starts, as both take a moment
    let stills = moves.then(|| (locking::take_stills(), Instant::now()));

    let text = |path: &str| std::fs::read_to_string(path).unwrap_or_default();

    let problem = match find() {
        None => t("su is not installed", "Не установлен su"),
        // it would ask, and then not even take the right password
        Some(_) if !let_in(&text("/etc/pam.d/su"), &text("/etc/group"), &name()) => {
            t("su is only for the group wheel here", "su здесь только для группы wheel")
        }
        Some(su) => match ask(&mut checking(&su, &name()), None) {
            Answer::Asked => {
                locking::start(stills);

                return true;
            }
            Answer::Right => t("su does not ask for a password here", "su здесь не спрашивает пароль"),
            Answer::Wrong => t("su cannot check passwords here", "su здесь не может проверить пароль"),
        },
    };

    Note::new(t("The screen was not locked", "Экран не заблокирован"), problem).symbol(icons::LOCK).send();

    false
}

/// The user whose password unlocks the screen, as Amane takes it.
fn name() -> String {
    std::env::var("USER").unwrap_or_default()
}

/// The `su` of the system: one that belongs to root and runs as root. What `PATH` says does not
/// count, as anybody could have put something there.
fn find() -> Option<PathBuf> {
    find_named("su")
}

fn find_named(name: &str) -> Option<PathBuf> {
    const PLACES: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/run/wrappers/bin"];
    const RUNS_AS_OWNER: u32 = 0o4000;

    PLACES
        .into_iter()
        .map(|place| Path::new(place).join(name))
        .find(|path| path.metadata().is_ok_and(|data| data.is_file() && data.uid() == 0 && data.mode() & RUNS_AS_OWNER != 0))
}

/// Whether `su` works for this user at all. Its settings can leave it to the members of one group.
fn let_in(settings: &str, groups: &str, user: &str) -> bool {
    settings
        .lines()
        .map(|line| line.trim_start_matches('-').split_whitespace().collect::<Vec<_>>())
        .filter(|words| words.first() == Some(&"auth") && matches!(words.get(1), Some(&"required" | &"requisite")))
        .filter(|words| words.get(2).is_some_and(|module| module.ends_with("pam_wheel.so")))
        .all(|words| {
            let group = words.iter().find_map(|word| word.strip_prefix("group=")).unwrap_or("wheel");

            let members = groups.lines().find_map(|line| line.strip_prefix(group)?.strip_prefix(':')?.rsplit(':').next());

            members.is_some_and(|members| members.split(',').any(|member| member == user))
        })
}

fn checking(su: &Path, user: &str) -> Command {
    let mut command = Command::new(su);

    // a shell of its own, as the one of the user may be slow to start or print something
    command.args(["-s", "/bin/sh", "-c", "exit 0", user]).env_clear().env("PATH", "/usr/bin:/bin").env("LC_ALL", "C");

    command
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Answer {
    /// Only without a password to try: it waits for one.
    Asked,
    Right,
    Wrong,
}

/// Runs a program that asks for a password on a terminal, and types it there.
fn ask(command: &mut Command, password: Option<&str>) -> Answer {
    let Ok((terminal, mut child, _)) = on_terminal(command) else {
        return Answer::Wrong;
    };

    let answer = talk(&terminal, &mut child, password);

    // the ones that were not answered are still waiting
    if answer == Answer::Asked {
        let _ = child.kill();
        let _ = child.wait();
    }

    answer
}

fn talk(terminal: &OwnedFd, child: &mut Child, password: Option<&str>) -> Answer {
    /// Something may come before the password, like a finger on a reader.
    const PATIENCE: Duration = Duration::from_secs(60);
    /// After this it is taken for waiting, when there is nothing to type yet.
    const LOOKING: Duration = Duration::from_secs(3);
    const REST: Duration = Duration::from_millis(5);

    let since = Instant::now();

    let mut typed = false;

    while since.elapsed() < PATIENCE {
        if let Ok(Some(status)) = child.try_wait() {
            return if status.success() { Answer::Right } else { Answer::Wrong };
        }

        // whoever reads a password stops the terminal from showing what is typed, and drops what was
        // typed before
        if !typed && !shows(terminal) {
            let Some(password) = password else {
                return Answer::Asked;
            };

            if type_in(terminal, password).is_err() {
                break;
            }

            typed = true;
        }

        if password.is_none() && since.elapsed() > LOOKING {
            return Answer::Asked;
        }

        std::thread::sleep(REST);
    }

    let _ = child.kill();
    let _ = child.wait();

    Answer::Wrong
}

fn type_in(terminal: &OwnedFd, password: &str) -> io::Result<()> {
    let mut terminal = File::from(terminal.try_clone()?);

    // the signs that end or take back a line would be obeyed instead of typed
    if password.chars().any(char::is_control) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }

    terminal.write_all(password.as_bytes())?;
    terminal.write_all(b"\n")
}

/// Whether the terminal shows what is typed.
fn shows(terminal: &OwnedFd) -> bool {
    // SAFETY: plain numbers, for which all zeros are fine, and the call fills them in
    let mut state: libc::termios = unsafe { std::mem::zeroed() };

    // SAFETY: the terminal is open and the state lives as long as the call
    let known = unsafe { libc::tcgetattr(terminal.as_raw_fd(), &raw mut state) } == 0;

    !known || state.c_lflag & libc::ECHO != 0
}

/// Starts a program with a new terminal all to itself, and gives the end somebody would sit at.
fn on_terminal(command: &mut Command) -> io::Result<(OwnedFd, Child, Words)> {
    let (mut near, mut far) = (-1, -1);

    // SAFETY: both numbers live as long as the call, and nothing else is wanted from it
    let made = unsafe { libc::openpty(&raw mut near, &raw mut far, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) };

    if made != 0 {
        return Err(io::Error::last_os_error());
    }

    // SAFETY: both were opened just now, and nobody else has them
    let (near, far) = unsafe { (OwnedFd::from_raw_fd(near), OwnedFd::from_raw_fd(far)) };

    // the program must not hold our end too, or it would never hear that we have gone
    // SAFETY: only sets a flag of a file that is open
    unsafe { libc::fcntl(near.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };

    command.stdin(Stdio::from(far.try_clone()?)).stdout(Stdio::from(far.try_clone()?)).stderr(Stdio::from(far));

    // SAFETY: these calls are allowed between fork and exec, and none of them needs memory
    unsafe {
        command.pre_exec(|| {
            // the su of shadow lets go of the terminal once the password fits, when it is built
            // without pam. The terminal is all its own, so the system hangs up on it for that
            libc::signal(libc::SIGHUP, libc::SIG_IGN);

            // some open /dev/tty instead of reading what they were given
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(io::Error::last_os_error());
            }

            Ok(())
        });
    }

    let child = command.spawn()?;

    // ours have to go, or the terminal stays open after the program is gone
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());

    let words = Words::default();
    let heard = words.clone();

    let mut from = File::from(near.try_clone()?);

    std::thread::spawn(move || {
        let mut part = [0; 256];

        while let Ok(count @ 1..) = from.read(&mut part) {
            heard.add(&part[..count]);
        }

        heard.end();
    });

    Ok((near, child, words))
}

#[derive(Clone, Default)]
struct Words(Arc<Mutex<(Vec<u8>, bool)>>);

impl Words {
    fn open(&self) -> MutexGuard<'_, (Vec<u8>, bool)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, part: &[u8]) {
        const MOST: usize = 64 * 1024;

        let mut words = self.open();

        if words.0.len() < MOST {
            words.0.extend_from_slice(part);
        }
    }

    fn end(&self) {
        self.open().1 = true;
    }

    fn after(&self, from: usize) -> (String, usize) {
        let words = self.open();

        (String::from_utf8_lossy(&words.0[from..]).into_owned(), words.0.len())
    }

    fn all(&self) -> String {
        for _ in 0..40 {
            if self.open().1 {
                break;
            }

            std::thread::sleep(Duration::from_millis(5));
        }

        self.after(0).0
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Changed {
    Yes,
    WrongOld,
    Refused(String),
}

pub fn change(old: &str, new: &str) -> Changed {
    let Some(passwd) = find_named("passwd") else {
        return Changed::Refused(String::from(t("passwd is not installed", "Не установлен passwd")));
    };

    let mut command = Command::new(passwd);

    command.env_clear().env("PATH", "/usr/bin:/bin").env("LC_ALL", "C");

    change_with(&mut command, old, new)
}

fn change_with(command: &mut Command, old: &str, new: &str) -> Changed {
    const PATIENCE: Duration = Duration::from_secs(60);
    const REST: Duration = Duration::from_millis(5);

    let failed = || Changed::Refused(String::from(t("The password could not be changed", "Не удалось сменить пароль")));

    let Ok((terminal, mut child, words)) = on_terminal(command) else {
        return failed();
    };

    let since = Instant::now();

    let mut heard = 0;
    let (mut olds, mut news) = (0, 0);

    let answer = loop {
        if let Ok(Some(status)) = child.try_wait() {
            return match () {
                () if status.success() => Changed::Yes,
                () if news == 0 && olds > 0 && !words.all().contains("wait longer") => Changed::WrongOld,
                () => why(&words.all()).map_or_else(failed, Changed::Refused),
            };
        }

        if since.elapsed() > PATIENCE {
            break failed();
        }

        let (fresh, now) = words.after(heard);

        if fresh.trim_end().ends_with(':') && !shows(&terminal) {
            let question = fresh.trim_end().lines().last().unwrap_or("").to_lowercase();

            let again = question.contains("retype") || question.contains("again");

            let typed = if again || question.contains("new") {
                if again != (news == 1) {
                    break why(&words.all()).map_or_else(failed, Changed::Refused);
                }

                news += 1;

                new
            } else {
                if olds > 0 {
                    break Changed::WrongOld;
                }

                olds += 1;

                old
            };

            heard = now;

            if type_in(&terminal, typed).is_err() {
                break failed();
            }
        }

        std::thread::sleep(REST);
    };

    let _ = child.kill();

    drop(terminal);

    let _ = child.wait();

    answer
}

fn why(words: &str) -> Option<String> {
    let line = words
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty() && !line.ends_with(':') && !line.starts_with("passwd:") && !line.starts_with("Changing password"))?;

    let line = line.trim_start_matches("BAD PASSWORD:").trim();
    let small = line.to_lowercase();

    let has = |parts: &[&str]| parts.iter().any(|part| small.contains(part));

    Some(String::from(match () {
        () if has(&["wait longer"]) => t("The password was changed too recently", "Пароль меняли совсем недавно"),
        () if has(&["longer", "too short", "shorter"]) => t("The new password is too short", "Новый пароль слишком короткий"),
        () if has(&["already used", "already been used"]) => t("This password was used before", "Этот пароль уже был"),
        () if has(&["unchanged", "same as"]) => t("It is the same password", "Это тот же самый пароль"),
        () if has(&["too similar", "case changes"]) => t("The new password is too much like the old one", "Новый пароль слишком похож на старый"),
        () if has(&["dictionary", "simple", "simplistic", "palindrome"]) => t("The new password is too simple", "Новый пароль слишком простой"),
        () => line,
    }))
}

/// Whether this is the password of the user.
fn fits(user: &str, password: &str) -> bool {
    if greet::active() {
        return greet::fits(password);
    }

    find().is_some_and(|su| ask(&mut checking(&su, user), Some(password)) == Answer::Right)
}

const SUCCESS: c_int = 0;
const SYSTEM_ERROR: c_int = 4;
const WRONG: c_int = 7;
const NO_ANSWER: c_int = 19;

const USER: c_int = 2;
const HIDDEN_QUESTION: c_int = 1;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

type Converse = unsafe extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conversation {
    converse: Converse,
    data: *mut c_void,
}

struct Attempt {
    user: CString,
    converse: Converse,
    data: *mut c_void,
}

/// # Safety
///
/// As for libpam: the texts end with a zero, the conversation outlives the attempt.
#[unsafe(no_mangle)]
unsafe extern "C" fn pam_start(
    _service: *const c_char,
    user: *const c_char,
    conversation: *const Conversation,
    handle: *mut *mut c_void,
) -> c_int {
    if user.is_null() || conversation.is_null() || handle.is_null() {
        return SYSTEM_ERROR;
    }

    // SAFETY: none of them is null, and the caller promises the rest
    unsafe {
        let Conversation { converse, data } = *conversation;

        let attempt = Attempt { user: CStr::from_ptr(user).to_owned(), converse, data };

        *handle = Box::into_raw(Box::new(attempt)).cast();
    }

    SUCCESS
}

/// # Safety
///
/// The same as for [`pam_start`]. There is no folder of rules to look into.
#[unsafe(no_mangle)]
unsafe extern "C" fn pam_start_confdir(
    service: *const c_char,
    user: *const c_char,
    conversation: *const Conversation,
    _folder: *const c_char,
    handle: *mut *mut c_void,
) -> c_int {
    // SAFETY: the caller promises the same
    unsafe { pam_start(service, user, conversation, handle) }
}

/// # Safety
///
/// The handle comes from [`pam_start`] and has not ended.
#[unsafe(no_mangle)]
unsafe extern "C" fn pam_authenticate(handle: *mut c_void, _flags: c_int) -> c_int {
    if handle.is_null() {
        return SYSTEM_ERROR;
    }

    // SAFETY: promised by the caller
    let attempt = unsafe { &*handle.cast::<Attempt>() };

    let question = Message { style: HIDDEN_QUESTION, text: c"Password: ".as_ptr() };

    let mut questions = &raw const question;
    let mut answers: *mut Response = ptr::null_mut();

    // SAFETY: one question, which lives longer than the call, and room for the answers
    let answered = unsafe { (attempt.converse)(1, &raw mut questions, &raw mut answers, attempt.data) };

    if answered != SUCCESS || answers.is_null() {
        return NO_ANSWER;
    }

    // SAFETY: after a success there is an answer for every question, made with malloc, and it is ours
    let password = unsafe {
        let text = (*answers).text;

        let password = (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned());

        libc::free(text.cast());
        libc::free(answers.cast());

        password
    };

    let (Some(password), Ok(user)) = (password, attempt.user.to_str()) else {
        return NO_ANSWER;
    };

    if fits(user, &password) { SUCCESS } else { WRONG }
}

/// # Safety
///
/// Touches nothing. `su` has looked whether the account may still be used.
#[unsafe(no_mangle)]
unsafe extern "C" fn pam_acct_mgmt(_handle: *mut c_void, _flags: c_int) -> c_int {
    SUCCESS
}

/// # Safety
///
/// The handle comes from [`pam_start`] and has not ended, and there is room for the answer.
#[unsafe(no_mangle)]
unsafe extern "C" fn pam_get_item(handle: *const c_void, item: c_int, value: *mut *const c_void) -> c_int {
    if handle.is_null() || value.is_null() || item != USER {
        return SYSTEM_ERROR;
    }

    // SAFETY: promised by the caller, and the name lives as long as the attempt
    unsafe { *value = (*handle.cast::<Attempt>()).user.as_ptr().cast() };

    SUCCESS
}

/// # Safety
///
/// Touches nothing.
#[unsafe(no_mangle)]
unsafe extern "C" fn pam_strerror(_handle: *mut c_void, code: c_int) -> *const c_char {
    match code {
        SUCCESS => c"Success",
        WRONG => c"Wrong password",
        NO_ANSWER => c"No password was given",
        _ => c"The password could not be checked",
    }
    .as_ptr()
}

/// # Safety
///
/// The handle comes from [`pam_start`] and is not used again.
#[unsafe(no_mangle)]
unsafe extern "C" fn pam_end(handle: *mut c_void, _status: c_int) -> c_int {
    if !handle.is_null() {
        // SAFETY: made by a box in pam_start, and given back only once
        drop(unsafe { Box::from_raw(handle.cast::<Attempt>()) });
    }

    SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_can_have_su_to_itself() {
        let groups = "root:x:0:root\nwheel:x:998:me,them\n";
        let closed = "#%PAM-1.0\nauth sufficient pam_rootok.so\nauth required pam_wheel.so use_uid\nauth required pam_unix.so\n";

        assert!(let_in(closed, groups, "me"));
        assert!(!let_in(closed, groups, "other"));
        assert!(let_in(&closed.replace("auth required pam_wheel", "#auth required pam_wheel"), groups, "other"));
        assert!(!let_in(&closed.replace("use_uid", "group=su"), groups, "me"));
        assert!(let_in("", groups, "other"));
    }

    /// Asks like `su` does, on the terminal itself, and drops what was typed too early.
    fn asking() -> Command {
        let mut command = Command::new("sh");

        command.args(["-c", "sleep 0.05; printf 'Password: ' > /dev/tty; stty -echo; read -r word < /dev/tty; stty echo; [ \"$word\" = 'open sesame' ]"]);

        command
    }

    #[test]
    fn only_the_right_password_fits() {
        assert_eq!(ask(&mut asking(), Some("open sesame")), Answer::Right);
        assert_eq!(ask(&mut asking(), Some("open")), Answer::Wrong);
        assert_eq!(ask(&mut asking(), Some("")), Answer::Wrong);
        assert_eq!(ask(&mut asking(), Some("no\nopen sesame")), Answer::Wrong);
    }

    #[test]
    fn letting_go_of_the_terminal_is_no_wrong_password() {
        let mut command = Command::new("sh");

        // what the system does to the one the terminal belongs to
        command.args(["-c", "stty -echo; read -r word; kill -HUP $$; [ \"$word\" = 'open sesame' ]"]);

        assert_eq!(ask(&mut command, Some("open sesame")), Answer::Right);
        assert_eq!(ask(&mut command, Some("open")), Answer::Wrong);
    }

    #[test]
    fn it_is_known_whether_somebody_asks() {
        let shell = |does: &str| {
            let mut command = Command::new("sh");

            command.args(["-c", does]);

            command
        };

        assert_eq!(ask(&mut asking(), None), Answer::Asked);
        assert_eq!(ask(&mut shell("exit 0"), None), Answer::Right);
        assert_eq!(ask(&mut shell("exit 1"), None), Answer::Wrong);
        assert_eq!(ask(&mut Command::new("/does/not/exist"), None), Answer::Wrong);
    }

    fn changing(strict: bool) -> Command {
        let mut command = Command::new("bash");

        let ask = r#"ask() { stty -echo; printf '%s' "$1" > /dev/tty; read -r word < /dev/tty; stty echo; echo; }"#;
        let new = r#"ask 'New password: '; first=$word; [ ${#first} -lt 6 ] && { echo 'You must choose a longer password.'; ask 'New password: '; exit 1; }"#;
        let old = r#"echo 'Changing password for me.'; ask 'Current password: '; [ "$word" = 'open sesame' ] || { echo 'passwd: Authentication token manipulation error'; exit 10; }"#;
        let last = r#"ask 'Retype new password: '; [ "$word" = "$first" ] || exit 1; echo 'passwd: password updated successfully'"#;

        command.args(["-c", &if strict { [ask, old, new, last].join("\n") } else { [ask, new, last].join("\n") }]);

        command
    }

    #[test]
    fn a_password_is_changed_like_on_a_terminal() {
        assert_eq!(change_with(&mut changing(true), "open sesame", "something new"), Changed::Yes);
        assert_eq!(change_with(&mut changing(false), "", "something new"), Changed::Yes);
        assert_eq!(change_with(&mut changing(true), "open", "something new"), Changed::WrongOld);
        assert_eq!(change_with(&mut changing(true), "open sesame", "new"), Changed::Refused(why("You must choose a longer password.").unwrap()));
        assert!(matches!(change_with(&mut Command::new("/does/not/exist"), "a", "b"), Changed::Refused(_)));
    }

    #[test]
    #[ignore = "changes the password of whoever runs it, for a system made for that"]
    fn the_system_changes_a_password() {
        let word = |name: &str| std::env::var(name).unwrap();

        println!("CHANGED {:?}", change(&word("OLD"), &word("NEW")));
    }

    #[test]
    fn it_is_said_why_a_password_was_refused() {
        assert_eq!(why("New password:\r\nBAD PASSWORD: something else\r\nNew password:").as_deref(), Some("something else"));
        assert_eq!(why("Changing password for me.\nCurrent password:\npasswd: Authentication token manipulation error"), None);
    }
}
