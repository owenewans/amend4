//! Wallpapers in the user's folder, and a search on Wallhaven.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::Service;

use crate::config::Settings;
use crate::i18n::t;
use crate::paths;
use crate::services::held::shared;

use super::scenery::{is_movie, take_still};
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

            std::thread::sleep(Duration::from_secs(3));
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

            if path.is_dir() && depth < 2 {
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

#[derive(Clone, PartialEq)]
pub struct Online {
    pub id: String,
    pub url: String,
    pub preview: PathBuf,
    pub resolution: String,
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
}

impl Service for Search {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

static LATEST: Mutex<u64> = Mutex::new(0);

fn is_latest(number: u64) -> bool {
    *LATEST.lock().unwrap_or_else(PoisonError::into_inner) == number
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

        search.query.clone_from(&query);
        search.busy = true;
        search.message.clear();
        search.results.clear();

        drop(search);

        std::thread::spawn(move || {
            let sorting = if query.is_empty() { "toplist" } else { "relevance" };

            let answer = web::json(&format!(
                "https://wallhaven.cc/api/v1/search?categories=110&purity=100&atleast=1920x1080&ratios=landscape&sorting={sorting}&q={}",
                web::encode(&query)
            ));

            // a newer search makes this one's answer useless
            if !is_latest(number) {
                return;
            }

            let Some(answer) = answer else {
                let mut search = Self::write();

                search.busy = false;
                search.message = String::from(t("Wallhaven did not answer", "Wallhaven не ответил"));

                return;
            };

            let found = answer["data"].as_array().cloned().unwrap_or_default();

            if found.is_empty() {
                let mut search = Self::write();

                search.busy = false;
                search.message = String::from(t("Nothing found", "Ничего не найдено"));

                return;
            }

            for picture in found.iter().take(24) {
                let field = |value: &serde_json::Value| String::from(value.as_str().unwrap_or_default());

                let id = field(&picture["id"]);

                if id.is_empty() || !id.chars().all(|letter| letter.is_ascii_alphanumeric()) {
                    continue;
                }

                let preview = paths::cache("previews").join(format!("{id}.jpg"));

                if !preview.is_file() && !web::download(&field(&picture["thumbs"]["large"]), &preview) {
                    continue;
                }

                if !is_latest(number) {
                    return;
                }

                let mut search = Self::write();

                search.busy = false;

                search.results.push(Online {
                    id,
                    url: field(&picture["path"]),
                    preview,
                    resolution: field(&picture["resolution"]),
                });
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

        let ready = target.is_file() || web::download(&online.url, &target);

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
