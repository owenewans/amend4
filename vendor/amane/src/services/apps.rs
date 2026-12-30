mod data_dirs;
mod desktop_app;
mod exec;
mod icons;
mod parse;
mod walk;
mod watch;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use crate::Service;

pub use desktop_app::DesktopApp;

// the programs a launcher can show, read from the .desktop files in the xdg data dirs
#[derive(Default)]
pub struct Apps {
    list: Vec<DesktopApp>,
}

// polled, so programs installed while the shell runs show up
impl Service for Apps {
    // empty at first: the scan walks every icon theme, which takes seconds
    fn new() -> Self {
        Self::default()
    }

    fn interval() -> Duration {
        Duration::from_secs(30)
    }

    // scanned outside the lock, so a view reading the list never waits on the disk
    fn listen() {
        let changes = watch::Changes::new();

        loop {
            let list = scan();

            let mut apps = Self::write();

            if apps.list == list {
                apps.quiet();
            } else {
                apps.list = list;
            }

            drop(apps);

            changes.wait(Self::interval());
        }
    }
}

impl Apps {
    // sorted by name, without the ones marked hidden or not to be shown
    pub fn list(&self) -> &[DesktopApp] {
        &self.list
    }

    // the program behind a window, by its app id; also one that asks not to be shown in menus.
    // it reads every file again, so it is nothing for a view
    pub fn find(app_id: &str) -> Option<DesktopApp> {
        let mut apps = read_all(true);

        let is_it = |name: &str| name.eq_ignore_ascii_case(app_id);

        let place = apps
            .iter()
            .position(|app| is_it(app.id()))
            .or_else(|| apps.iter().position(|app| app.class().is_some_and(is_it)))?;

        Some(apps.swap_remove(place))
    }

    // the file of an icon by its name. it looks through every theme, so it is nothing for a view
    pub fn find_icon(name: &str) -> Option<PathBuf> {
        icons::look_up_icon_file(name, &icons::read_icon_folders())
    }
}

fn scan() -> Vec<DesktopApp> {
    let mut apps = read_all(false);

    apps.sort_by_key(|app| app.name().to_lowercase());

    apps
}

fn read_all(hidden: bool) -> Vec<DesktopApp> {
    let icon_folders = icons::read_icon_folders();

    // a file in an earlier dir overrides one with the same id in a later dir
    let mut seen = HashSet::new();

    let mut apps = Vec::new();

    for dir in data_dirs::find() {
        let applications = dir.join("applications");

        for path in walk::files(&applications) {
            let Some(id) = parse::id(&applications, &path) else {
                continue;
            };

            if !seen.insert(id.clone()) {
                continue;
            }

            let Some(app) = parse::read(id, &path, &icon_folders, hidden) else {
                continue;
            };

            apps.push(app);
        }
    }

    apps
}
