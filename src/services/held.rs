//! Reading a service that is being read already.
//!
//! A view often holds a service while it draws parts that read the same one again. A plain lock
//! stops the second reading as soon as another thread wants to write, and then all three wait for
//! each other forever. Here everything on one thread shares the reading that is there.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Deref;
use std::rc::{Rc, Weak};
use std::sync::RwLockReadGuard;

use amane::Service;

thread_local! {
    static OPEN: RefCell<HashMap<TypeId, Weak<dyn Any>>> = RefCell::default();
}

/// A service that is being read, for as long as any of these is there.
pub struct Reading<S: Service> {
    guard: Rc<RwLockReadGuard<'static, S>>,
}

impl<S: Service> Deref for Reading<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.guard
    }
}

pub fn held<S: Service>() -> Reading<S> {
    let id = TypeId::of::<S>();

    let open = OPEN.with_borrow(|open| open.get(&id).and_then(Weak::upgrade)).and_then(|open| open.downcast().ok());

    if let Some(open) = open {
        return Reading { guard: open };
    }

    let fresh = Rc::new(<S as Service>::read());

    let known: Rc<dyn Any> = fresh.clone();

    OPEN.with_borrow_mut(|open| open.insert(id, Rc::downgrade(&known)));

    Reading { guard: fresh }
}

/// Makes `read` of these services the one above.
macro_rules! shared {
    ($($service:ty),+ $(,)?) => {$(
        impl $service {
            pub fn read() -> $crate::services::held::Reading<Self> {
                $crate::services::held::held()
            }
        }
    )+};
}

pub(crate) use shared;

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;

    #[derive(Default)]
    struct Number(u32);

    impl Service for Number {
        fn new() -> Self {
            Self::default()
        }

        fn listen() {}
    }

    shared!(Number);

    #[test]
    fn a_second_reading_does_not_wait_for_a_writer() {
        let (done, finished) = channel();

        std::thread::spawn(move || {
            let first = Number::read();

            let writer = std::thread::spawn(|| Number::write().0 = 1);

            // enough for the other thread to stand in line
            std::thread::sleep(Duration::from_millis(100));

            let second = Number::read();

            assert_eq!((first.0, second.0), (0, 0));

            drop((first, second));

            writer.join().unwrap();

            assert_eq!(Number::read().0, 1);

            done.send(()).unwrap();
        });

        finished.recv_timeout(Duration::from_secs(5)).expect("the readings and the writer wait for each other");
    }
}
