use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::{
        Event as FractionalScaleManagerEvent, WpFractionalScaleManagerV1,
    },
    wp_fractional_scale_v1::{Event as FractionalScaleEvent, WpFractionalScaleV1},
};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{
    wp_viewport::{Event as ViewportEvent, WpViewport},
    wp_viewporter::{Event as ViewporterEvent, WpViewporter},
};
use wayland_client::{Connection, Dispatch, QueueHandle, protocol::wl_surface::WlSurface};

use crate::scale;

use super::{
    WaylandState, output,
    surface::{OpenWindow, Role, View},
};

// the compositor counts a fractional scale in 120ths, so 150 means 1.25
const DENOMINATOR: f32 = 120.0;

/*
 * what a surface needs to show at a scale like 1.25: the compositor says the
 * exact scale, and the viewport shows the bigger buffer at the window's size
 */
pub struct Fractional {
    pub scale: WpFractionalScaleV1,
    pub viewport: WpViewport,
}

// both have to go before the surface they belong to
impl Drop for Fractional {
    fn drop(&mut self) {
        self.scale.destroy();
        self.viewport.destroy();
    }
}

impl WaylandState {
    // none when the compositor lacks either protocol, then windows use whole scales
    pub fn make_fractional(&self, surface: &WlSurface) -> Option<Fractional> {
        let (Some(manager), Some(viewporter)) = (&self.fractional_scale, &self.viewporter) else {
            return None;
        };

        let scale = manager.get_fractional_scale(surface, &self.qh, surface.clone());
        let viewport = viewporter.get_viewport(surface, &self.qh, ());

        Some(Fractional { scale, viewport })
    }
}

impl WaylandState {
    // runs on every wake, since that is when a set_scale_factor shows up
    pub fn rescale_if_asked(&mut self) {
        let Some(factor) = scale::take_requested().filter(|factor| *factor != self.scale_factor) else {
            return;
        };

        let grown = factor.get() / self.scale_factor.get();

        self.scale_factor = factor;

        for window in &mut self.windows {
            window.scale_factor = factor;

            // the monitor is as large as before, but fewer or more widgets go on it
            if let View::Monitor(_, monitor) = &mut window.view
                && let Some(info) = window.output.as_ref().and_then(|output| self.output.info(output))
            {
                *monitor = output::describe(&info, factor);
            }

            window.grow(grown);
        }
    }
}

impl OpenWindow {
    // a normal window chooses its size itself, the others are told again with their next frame
    fn grow(&mut self, by: f32) {
        // niri calls floating windows tiled as well, but leaves those that cannot be resized the
        // size they asked for, or as much of it as the monitor has room for
        let asked = self.asked_size();
        let own = asked.0 == self.width || asked.1 == self.height;

        let Role::Normal {
            window,
            size,
            loose,
            resizable,
            ..
        } = &mut self.role
        else {
            return;
        };

        *size = (grown(size.0, by), grown(size.1, by));

        if !*resizable {
            window.set_min_size(Some(*size));
            window.set_max_size(Some(*size));
        }

        // not before the compositor has said anything
        if (*loose || (own && !*resizable)) && self.width > 0 {
            self.resize(0, 0);
        }
    }
}

fn grown(size: u32, by: f32) -> u32 {
    ((size as f32 * by).round() as u32).max(1)
}

impl Dispatch<WpFractionalScaleV1, WlSurface> for WaylandState {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: FractionalScaleEvent,
        surface: &WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let FractionalScaleEvent::PreferredScale { scale } = event else {
            return;
        };

        let Some(window) = state.window(surface) else {
            return;
        };

        window.scale = scale as f32 / DENOMINATOR;

        window.redraw();
    }
}

// the manager, the viewporter and viewports never send events, but wayland-client still needs somewhere to send them
impl Dispatch<WpFractionalScaleManagerV1, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &WpFractionalScaleManagerV1,
        _: FractionalScaleManagerEvent,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewporter, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &WpViewporter,
        _: ViewporterEvent,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &WpViewport,
        _: ViewportEvent,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
