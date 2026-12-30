use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{fs, io};

use amane::Service;

use super::held::shared;
use super::sharing::{desktops, get, put};
use crate::config::write_atomically;
use crate::paths;
use crate::ui::icons;

const CHOSEN: &str = "Default Applications";

pub struct Kind {
    pub key: &'static str,
    pub symbol: &'static str,
    pub english: &'static str,
    pub russian: &'static str,
    main: &'static [&'static str],
    more: fn(&str) -> bool,
}

pub const KINDS: [Kind; 10] = [
    Kind {
        key: "opens web",
        symbol: icons::LANGUAGE,
        english: "Web browser",
        russian: "Браузер",
        main: &["x-scheme-handler/http", "x-scheme-handler/https"],
        more: |kind| matches!(kind, "text/html" | "application/xhtml+xml"),
    },
    Kind {
        key: "opens mail",
        symbol: icons::SUBJECT,
        english: "Mail",
        russian: "Почта",
        main: &["x-scheme-handler/mailto"],
        more: |_| false,
    },
    Kind {
        key: "opens folders",
        symbol: icons::FOLDER,
        english: "Folders",
        russian: "Папки",
        main: &[FOLDERS],
        more: |_| false,
    },
    Kind {
        key: "opens pictures",
        symbol: icons::IMAGE,
        english: "Pictures",
        russian: "Изображения",
        main: &["image/png"],
        more: |kind| kind.starts_with("image/"),
    },
    Kind {
        key: "opens video",
        symbol: icons::MOVIE,
        english: "Video",
        russian: "Видео",
        main: &["video/mp4"],
        more: |kind| kind.starts_with("video/") || matches!(kind, "application/x-matroska" | "application/mxf" | "application/vnd.ms-asf"),
    },
    Kind {
        key: "opens music",
        symbol: icons::MUSIC_NOTE,
        english: "Music",
        russian: "Музыка",
        main: &["audio/mpeg"],
        more: |kind| kind.starts_with("audio/"),
    },
    Kind {
        key: "opens text",
        symbol: icons::EDIT,
        english: "Text",
        russian: "Текст",
        main: &["text/plain"],
        more: |kind| match kind.split_once('/') {
            Some(("text", name)) => !matches!(name, "html" | "calendar" | "vcard" | "x-vcard" | "directory"),
            Some(("application", name)) => {
                matches!(name, "json" | "toml" | "yaml" | "x-yaml" | "xml" | "x-shellscript" | "javascript")
            }
            _ => false,
        },
    },
    Kind {
        key: "opens pdf",
        symbol: icons::DESCRIPTION,
        english: "PDF",
        russian: "PDF",
        main: &["application/pdf"],
        more: |_| false,
    },
    Kind {
        key: "opens archives",
        symbol: icons::FILTER_NONE,
        english: "Archives",
        russian: "Архивы",
        main: &["application/zip"],
        more: |kind| {
            kind.strip_prefix("application/").is_some_and(|name| {
                name.ends_with("-compressed-tar")
                    || matches!(
                        name,
                        "x-7z-compressed" | "x-tar" | "gzip" | "x-gzip" | "x-bzip" | "x-bzip2" | "bzip2" | "x-xz" | "zstd" | "vnd.rar" | "x-rar"
                            | "x-compressed-tar" | "x-lzma" | "x-lz4"
                    )
            })
        },
    },
    Kind {
        key: "opens torrents",
        symbol: icons::SWAP_VERT,
        english: "Torrents",
        russian: "Торренты",
        main: &["x-scheme-handler/magnet"],
        more: |kind| kind == "application/x-bittorrent",
    },
];

const FOLDERS: &str = "inode/directory";

#[derive(Clone, Debug, PartialEq)]
pub struct Opener {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub chosen: Option<Opener>,
    pub able: Vec<Opener>,
}

#[derive(Default)]
pub struct Openers {
    pub choices: Vec<Choice>,
    pub trouble: String,
}

shared!(Openers);

impl Service for Openers {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

struct Program {
    id: String,
    name: String,
    opens: Vec<String>,
    quiet: bool,
    is_file_manager: bool,
}

pub fn refresh() {
    let choices = look();

    if Openers::read().choices != choices {
        Openers::write().choices = choices;
    }
}

pub fn choose(kind: &'static Kind, id: Option<String>) {
    std::thread::spawn(move || {
        static ONE: Mutex<()> = Mutex::new(());

        let _one = ONE.lock();

        let trouble = write(kind, id.as_deref()).err().map(|error| error.to_string()).unwrap_or_default();

        let choices = look();

        let mut openers = Openers::write();

        openers.choices = choices;
        openers.trouble = trouble;
    });
}

fn look() -> Vec<Choice> {
    let programs = programs();

    let lists: Vec<String> = lists().iter().filter_map(|path| fs::read_to_string(path).ok()).collect();

    KINDS.iter().map(|kind| choice(kind, &programs, &lists)).collect()
}

fn choice(kind: &Kind, programs: &[Program], lists: &[String]) -> Choice {
    let main = kind.main[0];

    let opener = |program: &Program| Opener { id: program.id.clone(), name: program.name.clone() };

    let able = programs
        .iter()
        .filter(|program| !program.quiet && can_open(program, main, lists))
        .filter(|program| main != FOLDERS || program.is_file_manager)
        .map(opener)
        .collect();

    let chosen = chosen(main, programs, lists).map(opener);

    Choice { chosen, able }
}

fn chosen<'a>(kind: &str, programs: &'a [Program], lists: &[String]) -> Option<&'a Program> {
    lists.iter().flat_map(|list| ids(list, CHOSEN, kind)).find_map(|id| programs.iter().find(|program| program.id == id))
}

fn can_open(program: &Program, kind: &str, lists: &[String]) -> bool {
    let named = |section: &str| lists.iter().any(|list| ids(list, section, kind).any(|id| id == program.id));

    (program.opens.iter().any(|known| known == kind) || named("Added Associations")) && !named("Removed Associations")
}

fn ids<'a>(list: &'a str, section: &str, kind: &str) -> impl Iterator<Item = &'a str> {
    get(list, section, kind).unwrap_or("").split(';').map(str::trim).filter(|id| !id.is_empty())
}

fn lists() -> Vec<PathBuf> {
    let mut folders = vec![paths::settings("")];

    folders.extend(paths::folders("XDG_CONFIG_DIRS", "/etc/xdg"));
    folders.push(paths::data("applications"));
    folders.extend(paths::folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share").into_iter().map(|folder| folder.join("applications")));

    folders.iter().flat_map(|folder| names().into_iter().map(|name| folder.join(name))).collect()
}

fn names() -> Vec<String> {
    desktops().iter().map(|desktop| format!("{desktop}-mimeapps.list")).chain([String::from("mimeapps.list")]).collect()
}

fn programs() -> Vec<Program> {
    let terminal = super::find("xdg-terminal-exec").is_some();

    let mut folders = vec![paths::data("applications")];

    folders.extend(paths::folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share").into_iter().map(|folder| folder.join("applications")));

    let mut found: HashMap<String, Option<Program>> = HashMap::new();

    for folder in folders {
        for (id, path) in files(&folder, "") {
            found.entry(id.clone()).or_insert_with(|| program(id, &fs::read_to_string(path).ok()?, terminal));
        }
    }

    let mut programs: Vec<Program> = found.into_values().flatten().collect();

    programs.sort_by_cached_key(|program| (program.name.to_lowercase(), program.id.clone()));

    programs
}

fn files(folder: &Path, before: &str) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };

    entries
        .flatten()
        .flat_map(|entry| {
            let (path, id) = (entry.path(), format!("{before}{}", entry.file_name().to_string_lossy()));

            if id.ends_with(".desktop") {
                vec![(id, path)]
            } else if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                files(&path, &format!("{id}-"))
            } else {
                Vec::new()
            }
        })
        .collect()
}

fn program(id: String, text: &str, terminal: bool) -> Option<Program> {
    let field = |key: &str| get(text, "Desktop Entry", key);
    let is = |key: &str| field(key) == Some("true");
    let list = |key: &str| field(key).unwrap_or("").split(';').map(str::trim).filter(|part| !part.is_empty()).map(String::from);

    if field("Type") != Some("Application") || is("Hidden") || field("Exec").is_none() {
        return None;
    }

    if field("TryExec").is_some_and(|program| !Path::new(program).is_file() && super::find(program).is_none()) {
        return None;
    }

    Some(Program {
        id,
        name: String::from(field("Name")?),
        opens: list("MimeType").collect(),
        quiet: is("NoDisplay") || (is("Terminal") && !terminal),
        is_file_manager: list("Categories").any(|category| category == "FileManager"),
    })
}

fn write(kind: &Kind, id: Option<&str>) -> io::Result<()> {
    let programs = programs();

    let lists: Vec<String> = lists().iter().filter_map(|path| fs::read_to_string(path).ok()).collect();

    let before = chosen(kind.main[0], &programs, &lists).map(|program| program.id.as_str());

    let opens = id.and_then(|id| programs.iter().find(|program| program.id == id)).map(|program| program.opens.as_slice());

    for name in names() {
        let path = paths::settings(&name);

        let is_main = name == "mimeapps.list";

        let path = fs::canonicalize(&path).unwrap_or(path);

        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound && is_main => String::new(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };

        let new = match id {
            Some(id) => given(&text, kind, id, opens.unwrap_or_default(), is_main),
            None => let_go(&text, kind, before.unwrap_or_default()),
        };

        if new != text {
            write_atomically(&path, &new)?;
        }
    }

    Ok(())
}

fn given(text: &str, kind: &Kind, id: &str, opens: &[String], is_main: bool) -> String {
    let kinds: BTreeSet<&str> =
        kind.main.iter().copied().chain(opens.iter().map(String::as_str).filter(|name| (kind.more)(name))).collect();

    kinds
        .into_iter()
        .filter(|name| is_main || get(text, CHOSEN, name).is_some())
        .fold(String::from(text), |text, name| if get(&text, CHOSEN, name) == Some(id) { text } else { put(&text, CHOSEN, name, id) })
}

fn let_go(text: &str, kind: &Kind, id: &str) -> String {
    let mut inside = false;

    let is_gone = |line: &str| {
        line.split_once('=').is_some_and(|(name, value)| {
            let name = name.trim();

            (kind.main.contains(&name) || (kind.more)(name)) && value.split(';').next().is_some_and(|first| first.trim() == id)
        })
    };

    text.split_inclusive('\n')
        .filter(|line| {
            let line = line.trim();

            if line.starts_with('[') {
                inside = line.trim_matches(['[', ']']) == CHOSEN;
            }

            !(inside && is_gone(line))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(key: &str) -> &'static Kind {
        KINDS.iter().find(|kind| kind.key == key).unwrap()
    }

    fn entry(id: &str, more: &str) -> Program {
        program(String::from(id), &format!("[Desktop Entry]\nType=Application\nName={id}\nExec=true\n{more}\n[Desktop Action new]\nName=Other"), false)
            .unwrap()
    }

    const LIST: &str = "# mine\n[Default Applications]\nx-scheme-handler/tg=tg.desktop\nimage/svg+xml=draw.desktop\n\n[Added Associations]\nimage/png=old.desktop;\n";

    #[test]
    fn a_program_gets_what_it_can_open_and_nothing_else_changes() {
        let opens = ["image/png", "image/jpeg", "inode/directory"].map(String::from);

        let text = given(LIST, kind("opens pictures"), "view.desktop", &opens, true);

        for (name, id) in [("image/png", "view.desktop"), ("image/jpeg", "view.desktop"), ("image/svg+xml", "draw.desktop"), ("x-scheme-handler/tg", "tg.desktop")] {
            assert_eq!(get(&text, CHOSEN, name), Some(id), "{name}");
        }

        assert_eq!(get(&text, CHOSEN, "inode/directory"), None);
        assert_eq!(get(&text, "Added Associations", "image/png"), Some("old.desktop;"));
        assert!(text.starts_with("# mine\n"));

        assert_eq!(given(&text, kind("opens pictures"), "view.desktop", &opens, true), text);
        assert_eq!(let_go(&text, kind("opens pictures"), "view.desktop"), LIST);
    }

    #[test]
    fn a_file_for_one_desktop_gets_nothing_new() {
        let text = "[Default Applications]\nimage/png=a.desktop\n";

        let text = given(text, kind("opens pictures"), "b.desktop", &[String::from("image/jpeg")], false);

        assert_eq!(text, "[Default Applications]\nimage/png=b.desktop\n");
    }

    #[test]
    fn the_first_program_that_is_there_is_the_chosen_one() {
        let programs = [
            entry("files.desktop", "MimeType=inode/directory;\nCategories=System;FileManager;"),
            entry("edit.desktop", "MimeType=inode/directory;text/plain;"),
            entry("vim.desktop", "MimeType=text/plain;\nTerminal=true"),
        ];

        let lists = [
            String::from("[Default Applications]\ninode/directory=gone.desktop;edit.desktop;\n"),
            String::from("[Default Applications]\ninode/directory=files.desktop\ntext/plain=vim.desktop\n"),
        ];

        let ids = |choice: Choice| (choice.chosen.map(|one| one.id), choice.able.into_iter().map(|one| one.id).collect::<Vec<_>>());

        let own = |list: &[&str]| list.iter().copied().map(String::from).collect::<Vec<_>>();

        assert_eq!(ids(choice(kind("opens folders"), &programs, &lists)), (Some(String::from("edit.desktop")), own(&["files.desktop"])));
        assert_eq!(ids(choice(kind("opens text"), &programs, &lists)), (Some(String::from("vim.desktop")), own(&["edit.desktop"])));
        assert_eq!(ids(choice(kind("opens mail"), &programs, &lists)), (None, Vec::new()));
    }
}
