use std::any::TypeId;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::time::Duration;

/*
 * lets a thread sleep until one of some services changes, instead of looking at
 * them again and again; a change between two waits ends the next one right away,
 * so none is missed
 */
pub struct Watch(Arc<Watched>);

struct Watched {
    services: Vec<TypeId>,

    changed: Mutex<bool>,
    wake: Condvar,
}

// everyone who waits, gone from here once the watch is dropped
static WATCHES: RwLock<Vec<Weak<Watched>>> = RwLock::new(Vec::new());

impl Watch {
    // `TypeId::of::<Media>()` is what a service goes by
    pub fn new(services: impl Into<Vec<TypeId>>) -> Self {
        let watched = Arc::new(Watched {
            services: services.into(),
            changed: Mutex::new(false),
            wake: Condvar::new(),
        });

        let mut watches = WATCHES.write().unwrap_or_else(PoisonError::into_inner);

        watches.retain(|watch| watch.strong_count() > 0);

        watches.push(Arc::downgrade(&watched));

        Self(watched)
    }

    // until a change, but no longer than `most`; none waits for as long as it takes
    pub fn wait(&self, most: Option<Duration>) {
        let still = |changed: &mut bool| !*changed;

        let changed = self.0.lock();

        let mut changed = match most {
            None => self
                .0
                .wake
                .wait_while(changed, still)
                .unwrap_or_else(PoisonError::into_inner),

            Some(most) => {
                self.0
                    .wake
                    .wait_timeout_while(changed, most, still)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
        };

        *changed = false;
    }
}

impl Watched {
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.changed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

// run for every finished write
pub(crate) fn tell(service: TypeId) {
    let watches = WATCHES.read().unwrap_or_else(PoisonError::into_inner);

    for watch in watches.iter().filter_map(Weak::upgrade) {
        if watch.services.contains(&service) {
            *watch.lock() = true;

            watch.wake.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use super::*;

    struct Watched;
    struct Other;

    #[test]
    fn a_change_ends_the_wait_even_when_it_came_before() {
        let watch = Watch::new([TypeId::of::<Watched>()]);

        tell(TypeId::of::<Watched>());

        watch.wait(None);

        let started = Instant::now();

        tell(TypeId::of::<Other>());

        watch.wait(Some(Duration::from_millis(30)));

        assert!(started.elapsed() >= Duration::from_millis(30));

        let teller = thread::spawn(|| {
            thread::sleep(Duration::from_millis(20));

            tell(TypeId::of::<Watched>());
        });

        watch.wait(None);

        teller.join().unwrap();
    }
}
