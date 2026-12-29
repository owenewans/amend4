//! How many pixels the monitors have. Everything drawn only knows what is left after the scale.

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

/// The monitors by name, each as wide and as high as it hangs there.
pub type Screens = Vec<(String, (u32, u32))>;

#[derive(Default)]
struct Asked {
    screens: Vec<Screen>,
}

#[derive(Default)]
struct Screen {
    name: String,
    mode: (u32, u32),
    turned: bool,
}

/// Asks the compositor. Takes about a millisecond.
pub fn all() -> Screens {
    ask().unwrap_or_default()
}

fn ask() -> Option<Screens> {
    let wire = Connection::connect_to_env().ok()?;

    let (globals, mut events) = registry_queue_init::<Asked>(&wire).ok()?;

    let queue = events.handle();

    let mut asked = Asked::default();

    globals.contents().with_list(|list| {
        for global in list.iter().filter(|global| global.interface == wl_output::WlOutput::interface().name) {
            let _: wl_output::WlOutput = globals.registry().bind(global.name, global.version.min(4), &queue, asked.screens.len());

            asked.screens.push(Screen::default());
        }
    });

    events.roundtrip(&mut asked).ok()?;

    let size = |screen: &Screen| if screen.turned { (screen.mode.1, screen.mode.0) } else { screen.mode };

    let mut screens: Screens = asked
        .screens
        .into_iter()
        .filter(|screen| !screen.name.is_empty() && screen.mode.0 > 0 && screen.mode.1 > 0)
        .map(|screen| {
            let size = size(&screen);

            (screen.name, size)
        })
        .collect();

    screens.sort();

    Some(screens)
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Asked {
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

impl Dispatch<wl_output::WlOutput, usize> for Asked {
    fn event(
        asked: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(screen) = asked.screens.get_mut(*index) else {
            return;
        };

        match event {
            wl_output::Event::Name { name } => screen.name = name,
            // some tell every mode there is
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. } if flags.contains(wl_output::Mode::Current) => {
                screen.mode = (width.max(0) as u32, height.max(0) as u32);
            }
            wl_output::Event::Geometry { transform: WEnum::Value(transform), .. } => {
                use wl_output::Transform::{_90, _270, Flipped90, Flipped270};

                screen.turned = matches!(transform, _90 | _270 | Flipped90 | Flipped270);
            }
            _ => {}
        }
    }
}
