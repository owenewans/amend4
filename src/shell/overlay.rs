//! The surface panels open on. A click beside the panel, or Escape, closes it.

use amane::{Color, Full, Keyboard, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Stack, Zone, children};

use crate::config::{Edge, Settings};
use crate::panels::{self, Spot};
use crate::state::{Panel, Panels};
use crate::theme::Theme;
use crate::ui::{at, height_of, motion, surface};

fn bottom() -> bool {
    Settings::read().config.bar.edge == Edge::Bottom
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let panels = Panels::read();

    let progress = panels.progress();
    let current = panels.current;

    // an unknown output means the compositor does not say, and then every monitor would do
    let here = panels.output.is_empty() || panels.output == monitor.name;
    let shown = here && (panels.open() || progress > 0.0);

    if !shown {
        return super::away("amend4-panel", Layer::Overlay);
    }

    let window = LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace("amend4-panel")
        .keyboard(if panels.open() { Keyboard::Exclusive } else { Keyboard::None })
        .on_key(move |key| panels::key(current, key));

    drop(panels);

    let c = Theme::colors();

    let (panel, spot) = panels::build(&c, monitor, current);

    let (x, y) = panels::place(monitor, &panel, &spot);

    // things in the middle of the screen take all the attention, things under the bar do not
    let veil = match current {
        Panel::Power => 0.55,
        Panel::Windows => 0.35,
        _ => 0.0,
    };

    let clear = motion::effects(progress);

    // grows out of the edge it hangs from, or out of its middle
    let scale = 0.9 + 0.1 * motion::spatial(progress);

    let height = height_of(&panel);

    let lift = match spot {
        Spot::Bar(_) if bottom() => height * (1.0 - scale) / 2.0,
        Spot::Bar(_) => -height * (1.0 - scale) / 2.0,
        _ => 0.0,
    };

    let place = surface::Spot { x, y, screen: (monitor.width as f32, monitor.height as f32) };

    let panel = surface::mounted(&c, panel, place, 28.0, true).scale(scale).opacity(clear).translate(0.0, lift);

    window.child(Stack::new(children![
        Rectangle::new()
            .width(Parent)
            .height(Parent)
            .fill(Color::rgba(0, 0, 0, (255.0 * veil * progress) as u8))
            .on_click(|_| Panels::close()),
        at(x, y, panel),
    ]))
}
