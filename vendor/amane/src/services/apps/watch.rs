use std::cell::Cell;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

use inotify::{Inotify, WatchMask};

use super::{data_dirs, walk};

// a package writes its files one after another
const SETTLES: Duration = Duration::from_millis(300);
// the icon may come after the program, so there is a second look
const ICONS_FOLLOW: Duration = Duration::from_secs(3);

// tells when programs come or go, so a new one is not missing for a minute
pub struct Changes {
    told: Receiver<()>,
    again: Cell<bool>,
}

impl Changes {
    pub fn new() -> Self {
        Self::of(data_dirs::find())
    }

    fn of(dirs: Vec<PathBuf>) -> Self {
        let (tell, told) = channel();

        let mut watched = watch(&dirs);

        thread::spawn(move || {
            while let Some(mut inotify) = watched {
                if inotify.read_events_blocking(&mut [0; 4096]).is_err() {
                    return;
                }

                thread::sleep(SETTLES);

                watched = watch(&dirs);

                if tell.send(()).is_err() {
                    return;
                }
            }
        });

        Self {
            told,
            again: Cell::new(false),
        }
    }

    pub fn wait(&self, most: Duration) -> bool {
        let most = if self.again.take() {
            ICONS_FOLLOW.min(most)
        } else {
            most
        };

        match self.told.recv_timeout(most) {
            Ok(()) => {
                while self.told.try_recv().is_ok() {}

                self.again.set(true);

                true
            }

            Err(RecvTimeoutError::Timeout) => false,

            Err(RecvTimeoutError::Disconnected) => {
                thread::sleep(most);

                false
            }
        }
    }
}

fn watch(dirs: &[PathBuf]) -> Option<Inotify> {
    let inotify = Inotify::init().ok()?;

    let inside = WatchMask::CLOSE_WRITE | WatchMask::MOVE | WatchMask::CREATE | WatchMask::DELETE;

    for dir in dirs {
        let applications = dir.join("applications");

        if !applications.is_dir() {
            let _ = inotify
                .watches()
                .add(dir, WatchMask::CREATE | WatchMask::MOVED_TO);

            continue;
        }

        for folder in walk::folders(&applications) {
            let _ = inotify.watches().add(folder, inside);
        }
    }

    Some(inotify)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_new_program_ends_the_wait() {
        let dir = std::env::temp_dir().join(format!("amane-programs-{}", std::process::id()));

        fs::create_dir_all(&dir).unwrap();

        let changes = Changes::of(vec![dir.clone()]);

        let long = Duration::from_secs(10);

        assert!(!changes.wait(Duration::from_millis(50)));

        fs::create_dir_all(dir.join("applications/kde")).unwrap();

        assert!(changes.wait(long));

        fs::write(dir.join("applications/kde/new.desktop"), "").unwrap();

        assert!(changes.wait(long));

        fs::remove_file(dir.join("applications/kde/new.desktop")).unwrap();

        assert!(changes.wait(long));

        fs::remove_dir_all(&dir).unwrap();
    }
}
