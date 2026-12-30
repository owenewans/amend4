use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use amane::Service;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use super::held::shared;
use super::notify::Note;
use super::web;
use crate::config::{Settings, UpdateMode};
use crate::i18n::t;
use crate::{paths, restart};

const REPOSITORY: &str = "https://github.com/owenewans/amend4";
const RELEASE: &str = "https://api.github.com/repos/owenewans/amend4/releases/tags/";
const MAIN: &str = "main";

const COMMIT: &str = env!("AMEND4_COMMIT");
const BRANCH: &str = env!("AMEND4_BRANCH");
const CHANGED: bool = !env!("AMEND4_CHANGED").is_empty();

const REST: Duration = Duration::from_secs(60);
const FIRST: Duration = Duration::from_secs(1);
const EVERY: Duration = Duration::from_secs(30 * 60);
const SOON: Duration = Duration::from_secs(5 * 60);
const RECENT: Duration = Duration::from_secs(5 * 60);
const SHOWN: usize = 5;
const FRESH: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Step {
    #[default]
    Unknown,
    Checking,
    Latest,
    Newer(u32),
    Switch,
    Apart,
    Loading,
    Building,
    NeedsRoot,
    Installed,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub day: String,
    pub changes: Vec<String>,
}

#[derive(Default)]
pub struct Updates {
    pub step: Step,
    pub branches: Vec<String>,
    pub releases: Vec<Release>,
    tip: String,
    release: String,
    seen: Option<SystemTime>,
    looked: Option<SystemTime>,
    news: Vec<String>,
    told: String,
    done: String,
    installed: String,
}

shared!(Updates);

impl Service for Updates {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

struct Place {
    repository: String,
    source: PathBuf,
    program: PathBuf,
    previous: PathBuf,
    ready: PathBuf,
}

struct Running<'a> {
    commit: &'a str,
    branch: &'a str,
}

struct Found {
    step: Step,
    branches: Vec<String>,
    releases: Vec<Release>,
    tip: String,
    release: String,
    news: Vec<String>,
}

static BUSY: Mutex<()> = Mutex::new(());

pub fn release() -> &'static str {
    let number = env!("AMEND4_VERSION");

    if number == env!("CARGO_PKG_VERSION") { "" } else { number }
}

pub fn version() -> String {
    let number = env!("AMEND4_VERSION");

    if COMMIT.is_empty() {
        return String::from(number);
    }

    let short = &COMMIT[..COMMIT.len().min(7)];
    let mark = if CHANGED { "+" } else { "" };

    format!("{number} ({} {short}{mark})", own_branch())
}

pub fn own_branch() -> &'static str {
    if BRANCH.is_empty() { MAIN } else { BRANCH }
}

pub fn branch() -> String {
    let chosen = Settings::read().config.updates.branch.clone();

    if chosen.is_empty() { String::from(own_branch()) } else { chosen }
}

pub fn packaged() -> bool {
    let program = restart::program();

    ["/usr/bin", "/nix/store", "/gnu/store"].iter().any(|folder| program.starts_with(folder))
}

fn place() -> Place {
    Place {
        repository: String::from(REPOSITORY),
        source: paths::cache("source"),
        program: restart::program(),
        previous: paths::state("previous"),
        ready: paths::cache("update").join("amend4"),
    }
}

pub fn serve() {
    std::thread::spawn(|| {
        std::thread::sleep(FIRST);

        let mut last: Option<SystemTime> = None;
        let mut rest = EVERY;

        loop {
            let due = last.is_none_or(|last| last.elapsed().map_or(true, |passed| passed >= rest));

            let mode = Settings::read().config.updates.mode;

            if due && mode != UpdateMode::Off && !packaged() {
                rest = by_itself(mode);

                last = Some(SystemTime::now());
            }

            std::thread::sleep(REST);
        }
    });
}

pub fn check() {
    std::thread::spawn(|| {
        let Ok(_busy) = BUSY.try_lock() else {
            return;
        };

        look();
    });
}

pub fn refresh() {
    let updates = Updates::read();

    let is_settled = matches!(updates.step, Step::NeedsRoot | Step::Installed);
    let is_recent = updates.looked.is_some_and(|looked| is_within(looked, RECENT));

    drop(updates);

    if is_settled || is_recent || packaged() || Settings::read().config.updates.mode == UpdateMode::Off {
        return;
    }

    check();
}

pub fn update() {
    std::thread::spawn(|| {
        let Ok(_busy) = BUSY.try_lock() else {
            return;
        };

        if matches!(look(), Step::Newer(_) | Step::Switch | Step::Apart) {
            make();
        }
    });
}

pub fn install_as_root() {
    std::thread::spawn(|| {
        let Ok(_busy) = BUSY.try_lock() else {
            return;
        };

        let place = place();

        let step = match keep(&place).and_then(|()| {
            run(Command::new("pkexec").args(["install", "-m755"]).arg(&place.ready).arg(&place.program))
        }) {
            Ok(_) => Step::Installed,
            Err(error) => Step::Failed(error),
        };

        finish(step);
    });
}

fn by_itself(mode: UpdateMode) -> Duration {
    let Ok(_busy) = BUSY.try_lock() else {
        return SOON;
    };

    let step = look();

    let known = Updates::read();
    let is_done = known.done == known.tip;
    let is_told = known.told == known.tip;
    let is_fresh = known.seen.is_some_and(|seen| is_within(seen, FRESH));
    let (tip, release) = (known.tip.clone(), known.release.clone());

    drop(known);

    match step {
        Step::Newer(_) | Step::Switch if mode == UpdateMode::Install && !CHANGED => {
            if !is_done {
                if is_fresh && !release.is_empty() && !load(&place(), &tip, &release) {
                    set(step);

                    return SOON;
                }

                make();
                tell();
            }
        }
        Step::Newer(_) | Step::Switch if !is_told => {
            if is_fresh && !release.is_empty() && !is_out(&release) {
                return SOON;
            }

            tell();
        }
        Step::Failed(_) => return SOON,
        _ => {}
    }

    EVERY
}

fn is_within(since: SystemTime, time: Duration) -> bool {
    since.elapsed().is_ok_and(|passed| passed < time)
}

fn is_out(release: &str) -> bool {
    web::json(&format!("{RELEASE}{}", web::encode(release))).is_some_and(|release| has_program(&release))
}

fn has_program(release: &Value) -> bool {
    let wanted = format!("amend4-{}", std::env::consts::ARCH);

    release["assets"].as_array().is_some_and(|files| files.iter().any(|file| file["name"] == wanted.as_str()))
}

fn starts(program: &Path, tip: &str) -> bool {
    let short = &tip[..tip.len().min(7)];

    run(Command::new(program).arg("--version")).is_ok_and(|answer| answer.starts_with("amend4 ") && answer.ends_with(&format!(" {short})")))
}

fn load(place: &Place, tip: &str, release: &str) -> bool {
    if starts(&place.ready, tip) {
        return true;
    }

    if release.is_empty() {
        return false;
    }

    set(Step::Loading);

    let arch = std::env::consts::ARCH;
    let address = format!("{}/releases/download/{}/amend4-{arch}", place.repository, web::encode(release));

    web::download(&address, &place.ready, web::LONG)
        && fs::set_permissions(&place.ready, fs::Permissions::from_mode(0o755)).is_ok()
        && starts(&place.ready, tip)
}

fn tell() {
    let mut updates = Updates::write();

    updates.told = updates.tip.clone();

    let (step, news) = (updates.step.clone(), updates.news.join("\n"));

    drop(updates);

    let note = match step {
        Step::Newer(_) | Step::Switch => Note::new(t("There is a newer amend4", "Есть новая версия amend4"), &news)
            .action("update", t("Update", "Обновить"), update),
        Step::NeedsRoot => Note::new(t("A newer amend4 is built", "Новая версия amend4 собрана"), &news)
            .action("install", t("Install", "Установить"), install_as_root),
        Step::Installed => Note::new(t("amend4 is updated", "amend4 обновлён"), &news)
            .action("restart", t("Restart", "Перезапустить"), restart::again),
        Step::Failed(error) => Note::new(t("amend4 could not be updated", "Не удалось обновить amend4"), &error),
        _ => return,
    };

    note.symbol(crate::ui::icons::UPDATE).send();
}

fn set(step: Step) {
    Updates::write().step = step;
}

fn finish(step: Step) {
    let mut updates = Updates::write();

    updates.done = updates.tip.clone();

    if step == Step::Installed {
        updates.installed = updates.tip.clone();
    }

    updates.step = step;
}

fn look() -> Step {
    set(Step::Checking);

    let found = find(&place(), &Running { commit: COMMIT, branch: own_branch() }, &branch());

    let mut updates = Updates::write();

    updates.looked = found.is_ok().then(SystemTime::now);

    updates.step = match found {
        Ok(found) => {
            updates.branches = found.branches;
            updates.releases = found.releases;
            updates.news = found.news;

            let is_installed = !found.tip.is_empty() && updates.installed == found.tip;

            if updates.tip != found.tip {
                updates.seen = Some(SystemTime::now());
            }

            updates.tip = found.tip;
            updates.release = found.release;

            if is_installed { Step::Installed } else { found.step }
        }
        Err(error) => Step::Failed(error),
    };

    updates.step.clone()
}

fn make() {
    let updates = Updates::read();
    let (tip, release) = (updates.tip.clone(), updates.release.clone());

    drop(updates);

    let place = place();

    let ready = if load(&place, &tip, &release) {
        Ok(())
    } else {
        set(Step::Building);

        build(&place, &tip, &branch(), &release)
    };

    let step = match ready.and_then(|()| install(&place)) {
        Ok(step) => step,
        Err(error) => Step::Failed(error),
    };

    finish(step);
}

fn program(name: &str) -> Result<PathBuf, String> {
    super::find(name)
        .or_else(|| Some(paths::home().join(".cargo/bin").join(name)).filter(|path| path.is_file()))
        .ok_or_else(|| format!("{} {name}", t("Not installed:", "Не установлено:")))
}

fn run(command: &mut Command) -> Result<String, String> {
    let output = command.stdin(Stdio::null()).output().map_err(|error| error.to_string())?;

    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }

    let text = String::from_utf8_lossy(&output.stderr);

    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());

    let line = lines.clone().find(|line| line.starts_with("error") || line.starts_with("fatal")).or_else(|| lines.next_back());

    Err(line.map_or_else(|| output.status.to_string(), String::from))
}

fn git(place: &Place, words: &[&str]) -> Result<String, String> {
    run(Command::new(program("git")?)
        .arg("-C")
        .arg(&place.source)
        .args(["-c", "core.hooksPath=/dev/null", "-c", "credential.helper="])
        .args(words)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE"))
}

fn number(release: &str) -> Option<[u32; 3]> {
    let name = String::from_utf8(STANDARD.decode(release).ok()?).ok()?;

    let parts: Vec<u32> = name.strip_prefix('v')?.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;

    parts.try_into().ok()
}

fn history(place: &Place, names: &[([u32; 3], String)], branch: &str) -> Result<Vec<Release>, String> {
    let main = format!("refs/remotes/origin/{MAIN}");

    let has_main = branch != MAIN && git(place, &["rev-parse", "--verify", "-q", &main]).is_ok();

    let mut releases = Vec::new();

    for (index, ([major, minor, patch], name)) in names.iter().enumerate().take(SHOWN) {
        let tag = format!("refs/tags/{name}");

        let range = match names.get(index + 1) {
            Some((_, before)) => format!("refs/tags/{before}..{tag}"),
            None if has_main => format!("{main}..{tag}"),
            None => tag.clone(),
        };

        releases.push(Release {
            version: format!("{major}.{minor}.{patch}"),
            day: git(place, &["log", "-1", "--format=%cs", &tag])?,
            changes: git(place, &["log", "-30", "--no-merges", "--format=%s", &range])?.lines().map(String::from).collect(),
        });
    }

    Ok(releases)
}

fn find(place: &Place, running: &Running, branch: &str) -> Result<Found, String> {
    fs::create_dir_all(&place.source).map_err(|error| error.to_string())?;

    git(place, &["init", "-q"])?;
    git(place, &["config", "remote.origin.url", &place.repository])?;
    git(place, &["fetch", "-q", "--prune", "--no-tags", "origin", "+refs/heads/*:refs/remotes/origin/*", "+refs/tags/*:refs/tags/*"])?;

    let branches: Vec<String> = git(place, &["for-each-ref", "--format=%(refname:lstrip=3)", "refs/remotes/origin"])?
        .lines()
        .filter(|name| *name != "HEAD")
        .map(String::from)
        .collect();

    if !branches.iter().any(|known| known == branch) {
        let step = Step::Failed(format!("{} {branch}", t("There is no branch", "Нет ветки")));

        return Ok(Found { step, branches, releases: Vec::new(), tip: String::new(), release: String::new(), news: Vec::new() });
    }

    let head = format!("refs/remotes/origin/{branch}");

    let mut names: Vec<([u32; 3], String)> =
        git(place, &["tag", "--merged", &head])?.lines().filter_map(|name| Some((number(name)?, String::from(name)))).collect();

    names.sort_unstable_by(|one, other| other.cmp(one));

    let releases = history(place, &names, branch)?;
    let release = names.first().map_or_else(String::new, |(_, name)| name.clone());

    let wanted = if release.is_empty() { head } else { format!("refs/tags/{release}^{{commit}}") };

    let tip = git(place, &["rev-parse", "--verify", &wanted])?;

    let commit = running.commit;

    let within = |old: &str, new: &str| !commit.is_empty() && git(place, &["merge-base", "--is-ancestor", old, new]).is_ok();

    let is_newer = within(commit, &tip);

    let step = if tip == commit {
        Step::Latest
    } else if branch != running.branch {
        Step::Switch
    } else if is_newer {
        Step::Newer(git(place, &["rev-list", "--count", &format!("{commit}..{tip}")])?.parse().unwrap_or(1))
    } else if within(&tip, commit) {
        Step::Latest
    } else {
        Step::Apart
    };

    let range = if is_newer { format!("{commit}..{tip}") } else { tip.clone() };

    let news = git(place, &["log", "-3", "--format=%s", &range])?.lines().map(String::from).collect();

    Ok(Found { step, branches, releases, tip, release, news })
}

fn built(place: &Place) -> PathBuf {
    place.source.join("target/release/amend4")
}

fn build(place: &Place, tip: &str, branch: &str, release: &str) -> Result<(), String> {
    git(place, &["checkout", "-q", "--force", "--detach", tip])?;

    let cargo = program("cargo")?;

    let mut folders: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();

    folders.extend(cargo.parent().map(Path::to_path_buf));

    let jobs = std::thread::available_parallelism().map_or(1, |cores| cores.get().div_ceil(2));

    let version = number(release).map_or_else(String::new, |[major, minor, patch]| format!("{major}.{minor}.{patch}"));

    run(Command::new("nice")
        .args(["-n", "19"])
        .arg(&cargo)
        .args(["build", "--release", "--locked", "--jobs", &jobs.to_string()])
        .current_dir(&place.source)
        .env("PATH", std::env::join_paths(folders).map_err(|error| error.to_string())?)
        .env("CARGO_TARGET_DIR", place.source.join("target"))
        .env("AMEND4_VERSION", version)
        .env("AMEND4_BRANCH", branch))?;

    let answer = run(Command::new(built(place)).arg("--version"))?;

    if !answer.starts_with("amend4 ") {
        return Err(answer);
    }

    if let Some(folder) = place.ready.parent() {
        fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }

    let part = place.ready.with_extension("part");

    fs::copy(built(place), &part).and_then(|_| fs::rename(&part, &place.ready)).map_err(|error| error.to_string())
}

fn keep(place: &Place) -> Result<(), String> {
    if let Some(folder) = place.previous.parent() {
        fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }

    let part = place.previous.with_extension("part");

    fs::copy(&place.program, &part).and_then(|_| fs::rename(&part, &place.previous)).map_err(|error| error.to_string())
}

fn install(place: &Place) -> Result<Step, String> {
    keep(place)?;

    let part = place.program.with_file_name(".amend4.new");

    let put = fs::copy(&place.ready, &part)
        .and_then(|_| fs::set_permissions(&part, fs::Permissions::from_mode(0o755)))
        .and_then(|()| fs::rename(&part, &place.program));

    match put {
        Ok(()) => Ok(Step::Installed),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => Ok(Step::NeedsRoot),
        Err(error) => {
            let _ = fs::remove_file(&part);

            Err(error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(folder: &Path, words: &[&str]) -> String {
        run(Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
            .args(words))
        .unwrap()
    }

    fn commit(folder: &Path, says: &str) -> String {
        fs::write(folder.join("src/main.rs"), format!("fn main() {{ println!(\"{says}\"); }}\n")).unwrap();

        at(folder, &["add", "-A"]);
        at(folder, &["commit", "-qm", says]);
        at(folder, &["rev-parse", "HEAD"])
    }

    #[test]
    fn a_release_is_named_by_its_version() {
        assert_eq!(number("djAuMi4w"), Some([0, 2, 0]));
        assert_eq!(number("djEuMTIuMw=="), Some([1, 12, 3]));
        assert!(number("djAuMTAuMA==") > number("djAuOS4w"));

        for name in ["v0.2.0", "build-tv.gif", "djAuMg==", "MC4yLjA=", ""] {
            assert_eq!(number(name), None);
        }
    }

    #[test]
    fn a_release_without_the_program_is_not_out_yet() {
        let own = format!("amend4-{}", std::env::consts::ARCH);

        assert!(has_program(&json!({ "assets": [{ "name": "installed-main" }, { "name": own }] })));

        for release in [json!({ "assets": [{ "name": format!("{own}.sha256") }] }), json!({ "assets": [] }), json!({ "message": "Not Found" })] {
            assert!(!has_program(&release), "{release}");
        }
    }

    #[test]
    #[ignore = "needs git and cargo"]
    fn a_newer_version_is_found_built_and_put_in_place() {
        let root = std::env::temp_dir().join(format!("amend4-updates-{}", std::process::id()));
        let origin = root.join("origin");

        fs::create_dir_all(origin.join("src")).unwrap();
        fs::write(origin.join("Cargo.toml"), "[package]\nname = \"amend4\"\nversion = \"0.0.1\"\nedition = \"2024\"\n").unwrap();
        fs::write(origin.join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"amend4\"\nversion = \"0.0.1\"\n").unwrap();

        at(&origin, &["init", "-q", "-b", "main"]);

        let old = commit(&origin, "amend4 old");
        let new = commit(&origin, "amend4 new");

        at(&origin, &["checkout", "-qb", "tv.gif"]);

        let other = commit(&origin, "amend4 other");

        at(&origin, &["checkout", "-qb", "broken", "main"]);

        let broken = commit(&origin, "something else");

        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin/amend4"), "before").unwrap();

        let place = Place {
            repository: origin.to_string_lossy().into_owned(),
            source: root.join("source"),
            program: root.join("bin/amend4"),
            previous: root.join("state/previous"),
            ready: root.join("update/amend4"),
        };

        let step = |commit: &str, own: &str, branch: &str| find(&place, &Running { commit, branch: own }, branch).unwrap().step;

        assert_eq!(step(&old, "main", "main"), Step::Newer(1));
        assert_eq!(step(&new, "main", "main"), Step::Latest);
        assert_eq!(step(&other, "main", "main"), Step::Latest);
        assert_eq!(step(&other, "tv.gif", "main"), Step::Switch);
        assert_eq!(step(&broken, "tv.gif", "tv.gif"), Step::Apart);
        assert_eq!(step("", "main", "main"), Step::Apart);
        assert!(matches!(step(&old, "main", "gone"), Step::Failed(_)));

        let found = find(&place, &Running { commit: &old, branch: "main" }, "tv.gif").unwrap();

        assert_eq!(found.branches, ["broken", "main", "tv.gif"]);
        assert_eq!(found.news, ["amend4 other", "amend4 new"]);

        assert_eq!(found.release, "");

        at(&origin, &["tag", "djAuOS4w", &old]);
        at(&origin, &["tag", "djAuMTAuMA==", &new]);
        at(&origin, &["tag", "something", &other]);

        let released = find(&place, &Running { commit: &old, branch: "tv.gif" }, "tv.gif").unwrap();

        assert_eq!((released.step, released.tip, released.release.as_str()), (Step::Newer(1), new, "djAuMTAuMA=="));
        assert_eq!(step(&other, "tv.gif", "tv.gif"), Step::Latest);

        let shown: Vec<(&str, usize)> = released.releases.iter().map(|release| (release.version.as_str(), release.changes.len())).collect();

        assert_eq!(shown, [("0.10.0", 1), ("0.9.0", 0)]);
        assert_eq!(released.releases[0].changes, ["amend4 new"]);
        assert_eq!(released.releases[0].day.len(), 10);
        assert_eq!(find(&place, &Running { commit: &old, branch: "main" }, "main").unwrap().releases[1].changes, ["amend4 old"]);

        build(&place, &found.tip, "tv.gif", "").unwrap();

        assert_eq!(install(&place), Ok(Step::Installed));
        assert_eq!(run(&mut Command::new(&place.program)), Ok(String::from("amend4 other")));
        assert_eq!(fs::read_to_string(&place.previous).unwrap(), "before");

        assert!(build(&place, &broken, "broken", "").is_err());

        fs::set_permissions(root.join("bin"), fs::Permissions::from_mode(0o555)).unwrap();

        assert_eq!(install(&place), Ok(Step::NeedsRoot));

        fs::set_permissions(root.join("bin"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
