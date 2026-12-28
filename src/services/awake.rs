//! Keeping the screen from going dark: a dot that nobody sees asks the compositor for that.
//!
//! What dims the screen or locks it hears from the compositor when nobody has touched anything for a
//! while. Players ask not to be told of during a film in the same way.

use std::os::fd::AsFd;

use wayland_client::globals::{BindError, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_callback, wl_compositor, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, ZwlrLayerSurfaceV1},
};

use super::movie::shared_memory;

/// Keeps the screen on for as long as it is there.
pub struct Awake {
    wire: Connection,
    queue: QueueHandle<Dot>,
}

#[derive(Default)]
struct Dot {
    /// The compositor has said that the dot may be drawn.
    given: bool,
    ended: bool,
}

impl Awake {
    /// `lost` is called when the compositor lets go of it by itself.
    pub fn new(lost: impl FnOnce() + Send + 'static) -> Result<Self, String> {
        let wire = Connection::connect_to_env().map_err(|error| error.to_string())?;

        let mut events = draw(&wire)?;

        let awake = Self { wire, queue: events.handle() };

        std::thread::spawn(move || {
            let mut dot = Dot::default();

            while !dot.ended {
                if events.blocking_dispatch(&mut dot).is_err() {
                    lost();

                    return;
                }
            }
        });

        Ok(awake)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // the answer to this ends the thread, and with that the connection and everything on it
        self.wire.display().sync(&self.queue, ());

        let _ = self.wire.flush();
    }
}

fn draw(wire: &Connection) -> Result<EventQueue<Dot>, String> {
    /// Four bytes for its only pixel.
    const BYTES: i32 = 4;

    let (globals, mut events) = registry_queue_init::<Dot>(wire).map_err(|error| error.to_string())?;

    let queue = events.handle();

    let missing = |error: BindError| error.to_string();

    let compositor: wl_compositor::WlCompositor = globals.bind(&queue, 4..=6, ()).map_err(missing)?;
    let shm: wl_shm::WlShm = globals.bind(&queue, 1..=1, ()).map_err(missing)?;
    let shell: ZwlrLayerShellV1 = globals.bind(&queue, 1..=4, ()).map_err(missing)?;
    let manager: ZwpIdleInhibitManagerV1 = globals.bind(&queue, 1..=1, ()).map_err(missing)?;

    let surface = compositor.create_surface(&queue, ());
    let nowhere = compositor.create_region(&queue, ());

    surface.set_input_region(Some(&nowhere));

    nowhere.destroy();

    // on top of everything, as only what can be seen counts
    let layer = shell.get_layer_surface(&surface, None, zwlr_layer_shell_v1::Layer::Overlay, String::from("amend4-awake"), &queue, ());

    layer.set_size(1, 1);
    layer.set_anchor(zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Left);
    layer.set_exclusive_zone(-1);

    surface.commit();

    let mut dot = Dot::default();

    while !dot.given {
        events.blocking_dispatch(&mut dot).map_err(|error| error.to_string())?;

        if dot.ended {
            return Err(String::from("there is no screen to keep on"));
        }
    }

    // fresh memory is all zeros, which is nothing at all in these colours
    let memory = shared_memory(BYTES as usize).map_err(|error| error.to_string())?;

    let pool = shm.create_pool(memory.as_fd(), BYTES, &queue, ());
    let buffer = pool.create_buffer(0, 1, 1, BYTES, wl_shm::Format::Argb8888, &queue, ());

    pool.destroy();

    surface.attach(Some(&buffer), 0, 0);
    surface.damage_buffer(0, 0, 1, 1);

    manager.create_inhibitor(&surface, &queue, ());

    surface.commit();

    events.roundtrip(&mut dot).map_err(|error| error.to_string())?;

    Ok(events)
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Dot {
    fn event(dot: &mut Self, layer: &ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                layer.ack_configure(serial);

                dot.given = true;
            }
            zwlr_layer_surface_v1::Event::Closed => dot.ended = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Dot {
    fn event(dot: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        dot.ended = true;
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Dot {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(Dot: ignore wl_compositor::WlCompositor);
delegate_noop!(Dot: ignore wl_region::WlRegion);
delegate_noop!(Dot: ignore wl_shm::WlShm);
delegate_noop!(Dot: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Dot: ignore wl_buffer::WlBuffer);
delegate_noop!(Dot: ignore wl_surface::WlSurface);
delegate_noop!(Dot: ignore ZwlrLayerShellV1);
delegate_noop!(Dot: ignore ZwpIdleInhibitManagerV1);
delegate_noop!(Dot: ignore ZwpIdleInhibitorV1);
