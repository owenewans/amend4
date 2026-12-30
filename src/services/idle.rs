//! Knowing when nobody has used the mouse or the keyboard for a while. The compositor counts that, and
//! leaves out the time in which a video keeps the screen on.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{Event, ExtIdleNotificationV1 as Notification},
    ext_idle_notifier_v1::ExtIdleNotifierV1 as Notifier,
};

/// What the compositor is asked through, for as long as something waits.
struct Link {
    connection: Connection,
    queue: QueueHandle<State>,
    notifier: Notifier,
    seat: WlSeat,
    waiting: Option<Notification>,
}

struct State;

#[derive(Default)]
pub struct Idle {
    link: Option<Link>,
}

impl Idle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `act` every time nothing has happened for this long, or never.
    pub fn after(&mut self, time: Option<Duration>, act: fn()) {
        if self.link.is_none() && time.is_some() {
            self.link = Link::new();
        }

        let Some(link) = &mut self.link else {
            return;
        };

        if let Some(waiting) = link.waiting.take() {
            waiting.destroy();
        }

        if let Some(time) = time {
            let milliseconds = u32::try_from(time.as_millis()).unwrap_or(u32::MAX);

            link.waiting = Some(link.notifier.get_idle_notification(milliseconds, &link.seat, &link.queue, act));
        }

        let _ = link.connection.flush();
    }
}

impl Link {
    fn new() -> Option<Self> {
        let connection = Connection::connect_to_env().ok()?;

        let (globals, mut events) = registry_queue_init::<State>(&connection).ok()?;

        let queue = events.handle();

        let Ok(notifier) = globals.bind(&queue, 1..=1, ()) else {
            eprintln!("amend4: the compositor does not tell when nobody is there, so the screen is not locked by itself");

            return None;
        };

        let seat = globals.bind(&queue, 1..=1, ()).ok()?;

        // ends along with the connection
        std::thread::spawn(move || while events.blocking_dispatch(&mut State).is_ok() {});

        Some(Self { connection, queue, notifier, seat, waiting: None })
    }
}

pub fn follow(time: Duration, away: &'static AtomicBool) {
    let Some(link) = Link::new() else {
        return;
    };

    let milliseconds = u32::try_from(time.as_millis()).unwrap_or(u32::MAX);

    let notification = link.notifier.get_idle_notification(milliseconds, &link.seat, &link.queue, away);

    let _ = link.connection.flush();

    std::mem::forget((link, notification));
}

impl Dispatch<Notification, &'static AtomicBool> for State {
    fn event(_: &mut Self, _: &Notification, event: Event, away: &&'static AtomicBool, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            Event::Idled => away.store(true, Ordering::Relaxed),
            Event::Resumed => away.store(false, Ordering::Relaxed),
            _ => {}
        }
    }
}

impl Dispatch<Notification, fn()> for State {
    fn event(_: &mut Self, _: &Notification, event: Event, act: &fn(), _: &Connection, _: &QueueHandle<Self>) {
        if matches!(event, Event::Idled) {
            act();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: Notifier);
