//! The surfaces that are always there.

pub mod background;
pub mod bar;
pub mod corners;
pub mod desktop;
pub mod dock;
pub mod frame;
pub mod lock;
pub mod overlay;
pub mod toasts;

use amane::{Layer, LayerWindow, Rectangle, Zone};

/*
 * a window that is out of sight stays mapped as one clear pixel; hiding it for real
 * takes the connection down when the compositor has just sent it a new size
 */
fn away(namespace: &'static str, layer: Layer) -> LayerWindow {
    LayerWindow::new()
        .width(1.0)
        .height(1.0)
        .layer(layer)
        .space(Zone::Ignore)
        .namespace(namespace)
        .click_through()
        .child(Rectangle::new().width(1.0).height(1.0))
}
