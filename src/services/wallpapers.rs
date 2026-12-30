//! Wallpapers in the user's folder, and a search on Wallhaven.

use std::any::TypeId;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::{Service, Watch};
use serde_json::Value;

use crate::config::Settings;
use crate::i18n::t;
use crate::paths;
use crate::services::held::shared;
use crate::state::{Panel, Panels};

use super::scenery::{is_movie, take_still};
use super::screens::{self, Screens};
use super::{movie, web};

#[derive(Default)]
pub struct Wallpapers {
    pub list: Vec<PathBuf>,
}

shared!(Wallpapers, Search);

impl Service for Wallpapers {
    fn new() -> Self {
        // whether there are videos among them is found out in the background
        Self::default()
    }

    fn listen() {
        let mut changed_at = Instant::now();

        let news = Watch::new([TypeId::of::<Settings>(), TypeId::of::<Panels>()]);

        loop {
            let found = scan(&Settings::read().wallpaper_folder());

            if found != Self::read().list {
                // so there is something to show in the list
                for path in &found {
                    take_still(path);
                }

                Self::write().list = found;
            }

            let minutes = Settings::read().config.wallpaper.rotate;

            if minutes == 0 {
                changed_at = Instant::now();
            } else if changed_at.elapsed() > Duration::from_secs(u64::from(minutes) * 60) {
                changed_at = Instant::now();

                random();
            }

            // whoever looks at the list sees what is put into the folder, and nobody else has to
            let looks = Panels::read().is_open(Panel::Wallpapers);

            news.wait(Some(Duration::from_secs(if looks { 3 } else { 30 })));

            // a slider in the settings says something with every step
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// What Amane can draw.
fn is_picture(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or("");

    matches!(extension.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg")
}

fn scan(folder: &Path) -> Vec<PathBuf> {
    let movies = movie::works();

    let mut found = Vec::new();
    let mut folders = vec![(folder.to_path_buf(), 0)];

    while let Some((folder, depth)) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();

            // most of them are plain files, and that is known without looking at each
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && path.is_dir()));

            if is_folder && depth < 2 {
                folders.push((path, depth + 1));
            } else if is_picture(&path) || (movies && is_movie(&path)) {
                found.push(path);
            }
        }
    }

    found.sort();

    found
}

pub fn choose(path: &Path) {
    let path = path.to_string_lossy().into_owned();

    Settings::change(|config| {
        if config.wallpaper.path != path {
            config.theme.pick = 0;
        }

        config.wallpaper.path = path;
    });
}

/// Another wallpaper from the folder, or from the favourites when there are some.
pub fn random() {
    let settings = Settings::read();
    let current = settings.config.wallpaper.path.clone();
    let favourites: Vec<PathBuf> = settings.config.wallpaper.favourites.iter().map(PathBuf::from).collect();

    drop(settings);

    let mut choices = if favourites.is_empty() { Wallpapers::read().list.clone() } else { favourites };

    choices.retain(|path| path.to_string_lossy() != current && path.is_file());

    if choices.is_empty() {
        return;
    }

    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| u64::from(since.subsec_nanos()) / 1000);

    choose(&choices[seed as usize % choices.len()]);
}

/// What there is to begin with: the name in English and in Russian, and what Wallhaven is asked.
pub const TOPICS: [(&str, &str, &str); 12] = [
    ("Top", "Лучшее", ""),
    ("Nature", "Природа", "nature"),
    ("Space", "Космос", "space"),
    ("City", "Город", "city"),
    ("Anime", "Аниме", "anime"),
    ("Cyberpunk", "Киберпанк", "cyberpunk"),
    ("Minimal", "Минимализм", "minimalism"),
    ("Abstract", "Абстракция", "abstract"),
    ("Dark", "Тёмные", "dark"),
    ("Games", "Игры", "video games"),
    ("Cars", "Машины", "car"),
    ("Pixel art", "Пиксели", "pixel art"),
];

#[derive(Clone, PartialEq, Debug)]
pub struct Online {
    pub id: String,
    pub url: String,
    pub resolution: String,
    small: String,
    pub preview: PathBuf,
    /// The preview has arrived.
    pub ready: bool,
}

/// The last Wallhaven search.
#[derive(Default)]
pub struct Search {
    pub query: String,
    pub results: Vec<Online>,
    pub message: String,
    pub busy: bool,
    /// The wallpaper being downloaded.
    pub fetching: String,
    /// Which search this is, counted from the start of the shell.
    pub number: u64,
    /// The pages that are here, and how many there are.
    page: u64,
    pages: u64,
}

impl Service for Search {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

static LATEST: Mutex<u64> = Mutex::new(0);

/// The search and the page of it that were asked for last.
static ASKED: Mutex<(u64, u64)> = Mutex::new((0, 0));

fn is_latest(number: u64) -> bool {
    *LATEST.lock().unwrap_or_else(PoisonError::into_inner) == number
}

/// Where a page of a search is. Nothing smaller than the screen is wanted.
fn address(query: &str, page: u64, screens: &Screens) -> String {
    let long = screens.iter().map(|(_, (width, height))| *width.max(height)).max().unwrap_or(0).clamp(1920, 3840);
    let short = screens.iter().map(|(_, (width, height))| *width.min(height)).max().unwrap_or(0).clamp(1080, 2160);

    let sorting = match query {
        "" => "toplist",
        // the ones a word fits best are seldom the ones people like
        query if TOPICS.iter().any(|(.., topic)| *topic == query) => "toplist&topRange=1y",
        _ => "relevance",
    };

    format!(
        "https://wallhaven.cc/api/v1/search?categories=110&purity=100&atleast={long}x{short}&ratios=landscape&sorting={sorting}&page={page}&q={}",
        web::encode(query)
    )
}

fn read(answer: &Value) -> Vec<Online> {
    let field = |value: &Value| String::from(value.as_str().unwrap_or_default());

    answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|picture| Online {
            id: field(&picture["id"]),
            url: field(&picture["path"]),
            resolution: field(&picture["resolution"]),
            small: field(&picture["thumbs"]["large"]),
            preview: PathBuf::new(),
            ready: false,
        })
        // it becomes the name of a file
        .filter(|online| !online.id.is_empty() && online.id.chars().all(|letter| letter.is_ascii_alphanumeric()))
        .map(|online| {
            let preview = paths::cache("previews").join(format!("{}.jpg", online.id));

            Online { ready: preview.is_file(), preview, ..online }
        })
        .collect()
}

/// Adds a page to the results, and then the previews as they arrive.
fn load(number: u64, query: &str, page: u64) -> bool {
    /// How many previews are downloaded at once.
    const HANDS: usize = 6;

    let Some(answer) = web::json(&address(query, page, &screens::all())) else {
        return false;
    };

    let mut found = read(&answer);

    {
        let mut search = Search::write();

        // a newer search makes the answer to this one useless
        if !is_latest(number) {
            return true;
        }

        // the list may have moved on between two pages
        found.retain(|new| !search.results.iter().any(|known| known.id == new.id));

        search.busy = false;
        search.page = page;
        search.pages = answer["meta"]["last_page"].as_u64().unwrap_or(page);
        search.results.extend(found.iter().cloned());

        if search.results.is_empty() {
            search.message = String::from(t("Nothing found", "Ничего не найдено"));
        }
    }

    let missing = Mutex::new(found.into_iter().filter(|online| !online.ready));

    let next = || missing.lock().unwrap_or_else(PoisonError::into_inner).next().filter(|_| is_latest(number));

    std::thread::scope(|scope| {
        for _ in 0..HANDS {
            scope.spawn(|| {
                while let Some(online) = next() {
                    if web::download(&online.small, &online.preview, web::SHORT)
                        && let Some(known) = Search::write().results.iter_mut().find(|known| known.id == online.id)
                    {
                        known.ready = true;
                    }
                }
            });
        }
    });

    true
}

/// Removes the previews nobody will look for again.
fn tidy() {
    const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

    for entry in fs::read_dir(paths::cache("previews")).into_iter().flatten().flatten() {
        let age = entry.metadata().and_then(|data| data.modified()).ok().and_then(|at| at.elapsed().ok());

        if age.is_some_and(|age| age > KEPT) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

impl Search {
    pub fn start(query: &str) {
        let number = {
            let mut latest = LATEST.lock().unwrap_or_else(PoisonError::into_inner);

            *latest += 1;
            *latest
        };

        let query = String::from(query.trim());

        let mut search = Self::write();

        *search = Self { query: query.clone(), busy: true, fetching: std::mem::take(&mut search.fetching), number, ..Self::default() };

        drop(search);

        std::thread::spawn(move || {
            if number == 1 {
                tidy();
            }

            if !load(number, &query, 1) && is_latest(number) {
                let mut search = Self::write();

                search.busy = false;
                search.message = String::from(t("Wallhaven did not answer", "Wallhaven не ответил"));
            }
        });
    }

    /// Gets the next page, unless it is on its way or there is none. All of it happens elsewhere, so
    /// this can be called while drawing.
    pub fn more(&self) {
        const REST: Duration = Duration::from_secs(5);

        let next = (self.number, self.page + 1);

        if self.busy || self.page >= self.pages {
            return;
        }

        let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);

        if std::mem::replace(&mut *asked, next) == next {
            return;
        }

        drop(asked);

        let query = self.query.clone();

        std::thread::spawn(move || {
            if load(next.0, &query, next.1) {
                return;
            }

            // Wallhaven answers 45 times a minute, so it is asked again in a while
            std::thread::sleep(REST);

            let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);

            if *asked == next {
                *asked = (0, 0);

                drop(asked);

                // draws the list again, which is what asks
                drop(Self::write());
            }
        });
    }
}

/// Downloads a found wallpaper into the user's folder, once, and shows it.
pub fn take(online: &Online) {
    let online = online.clone();

    Search::write().fetching.clone_from(&online.id);

    std::thread::spawn(move || {
        let extension = if online.url.ends_with(".png") { "png" } else { "jpg" };

        let target = Settings::read().wallpaper_folder().join(format!("wallhaven-{}.{extension}", online.id));

        let ready = target.is_file() || web::download(&online.url, &target, web::LONG);

        let mut search = Search::write();

        search.fetching.clear();

        if !ready {
            search.message = String::from(t("The download failed", "Не удалось скачать"));
        }

        drop(search);

        if ready {
            choose(&target);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_for_is_as_large_as_the_screen() {
        let screens = |sizes: &[(u32, u32)]| -> Screens { sizes.iter().map(|size| (String::new(), *size)).collect() };

        let least = |sizes: &[(u32, u32)]| {
            let address = address("", 1, &screens(sizes));

            address.split("atleast=").nth(1).and_then(|rest| rest.split('&').next().map(String::from)).unwrap()
        };

        assert_eq!(least(&[]), "1920x1080");
        assert_eq!(least(&[(1366, 768)]), "1920x1080");
        assert_eq!(least(&[(2560, 1440), (1080, 1920)]), "2560x1440");

        // there is next to nothing beyond 4K
        assert_eq!(least(&[(7680, 4320)]), "3840x2160");
    }

    #[test]
    fn topics_show_the_best_and_words_what_fits_them() {
        let screens = Screens::new();

        assert!(address("", 1, &screens).ends_with("sorting=toplist&page=1&q="));
        assert!(address("pixel art", 3, &screens).ends_with("sorting=toplist&topRange=1y&page=3&q=pixel%20art"));
        assert!(address("red panda", 2, &screens).ends_with("sorting=relevance&page=2&q=red%20panda"));
    }

    #[test]
    fn an_answer_is_read_without_what_could_leave_the_folder() {
        let picture = |id: &str| {
            serde_json::json!({
                "id": id, "path": "https://w.wallhaven.cc/full/a.png", "resolution": "3840x2160",
                "thumbs": { "large": "https://th.wallhaven.cc/lg/a.jpg" },
            })
        };

        let found = read(&serde_json::json!({ "data": [picture("ab12"), picture("../../x"), picture(""), {}] }));

        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id.as_str(), found[0].resolution.as_str()), ("ab12", "3840x2160"));
        assert!(found[0].preview.ends_with("previews/ab12.jpg"));

        assert!(read(&Value::Null).is_empty());
    }
}
