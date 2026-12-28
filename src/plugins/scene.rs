//! What plugins draw over the whole screen with a program for the graphics card: snow, fireworks,
//! rain. Nothing of it is ever clicked, everything goes to what lies under it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Instant;

use amane::{Color, Full, Layer, LayerWindow, Monitor, Rectangle, Stack, Widget, Zone};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{Binding, ScalarKind, ShaderStage, TypeInner, VectorSize};

use super::Plugins;
use crate::config::{BarStyle, Edge, Settings};
use crate::paths;
use crate::shell::{away, bar, desktop, frame};
use crate::theme::{Theme, luminance};
use crate::ui::motion;

/// How many numbers a plugin can hand to its shader.
pub const NUMBERS: usize = 8;

/// How many places for snow and the like fit behind the numbers and the colours.
const PLACES: usize = 11;

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub shader: PathBuf,
    /// Over the windows, or on the desktop behind them.
    pub front: bool,
    pub visible: bool,
    pub numbers: [f32; NUMBERS],
    /// When it came up.
    pub since: Instant,
}

/// What amane puts in front of a shader, as far as a plugin can see it.
const HEAD: &str = "struct Placement { rect: vec4<f32>, row_x: vec4<f32>, row_y: vec4<f32>, canvas: vec4<f32>, }
@group(0) @binding(2) var<uniform> placement: Placement;
struct Corner { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32>, }
fn vertex() {}
@group(0) @binding(0) var<uniform> size: vec2<f32>;
@group(0) @binding(1) var<uniform> time: f32;
@group(0) @binding(3) var<uniform> values: array<vec4<f32>, 16>;
";

/// Says what is wrong with a shader. One the graphics card does not take would end the shell.
fn check(source: &str) -> Result<(), String> {
    let whole = format!("{HEAD}{source}");

    let before = HEAD.lines().count() as u32;

    let module = naga::front::wgsl::parse_str(&whole).map_err(|error| {
        let line = error.location(&whole).map_or(0, |place| place.line_number.saturating_sub(before));

        format!("line {line} of the shader: {}", error.message())
    })?;

    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|error| format!("the shader: {}", error.as_inner()))?;

    if module.global_variables.iter().any(|(_, variable)| {
        variable.binding.as_ref().is_some_and(|place| place.group != 0 || place.binding > 3)
    }) {
        return Err(String::from("the shader can only use size, time and values"));
    }

    let vector = |inner: &TypeInner, long: VectorSize| {
        matches!(inner, TypeInner::Vector { size, scalar } if *size == long && scalar.kind == ScalarKind::Float)
    };

    // what goes in is the place on the screen, and what comes out is one colour
    let fits = |binding: &Option<Binding>, inner: &TypeInner| match binding {
        Some(Binding::BuiltIn(_)) => true,
        Some(Binding::Location { location: 0, .. }) => vector(inner, VectorSize::Bi),
        Some(Binding::Location { .. }) => false,
        None => match inner {
            TypeInner::Struct { members, .. } => members.iter().all(|member| match member.binding {
                Some(Binding::BuiltIn(_)) => true,
                Some(Binding::Location { location, .. }) => location == 0 && vector(&module.types[member.ty].inner, VectorSize::Bi),
                None => false,
            }),
            _ => false,
        },
    };

    let good = module.entry_points.iter().any(|entry| {
        entry.name == "main"
            && entry.stage == ShaderStage::Fragment
            && entry.function.arguments.iter().all(|argument| fits(&argument.binding, &module.types[argument.ty].inner))
            && entry.function.result.as_ref().is_some_and(|result| {
                matches!(result.binding, Some(Binding::Location { location: 0, .. })) && vector(&module.types[result.ty].inner, VectorSize::Quad)
            })
    });

    if good { Ok(()) } else { Err(String::from("the shader needs @fragment fn main(corner: Corner) -> @location(0) vec4<f32>")) }
}

/// Puts a shader where amane can read it. A changed one gets another name, since amane never reads
/// a file twice.
pub fn keep(plugin: &str, source: &str) -> Result<PathBuf, String> {
    let path = paths::cache("plugins").join(format!("{plugin}-{:016x}.wgsl", crate::services::track::hash(source)));

    if path.is_file() {
        return Ok(path);
    }

    check(source)?;

    crate::config::write_atomically(&path, source).map_err(|error| format!("could not write the shader: {error}"))?;

    Ok(path)
}

/// A place on the screen where something can lie, or hang from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ledge {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub radius: f32,
    pub hangs: bool,
}

static LEDGES: LazyLock<Mutex<HashMap<(String, &'static str), Vec<Ledge>>>> = LazyLock::new(Mutex::default);

/// Remembers where a part of the shell is while it is drawn.
pub fn note(output: &str, part: &'static str, ledges: Vec<Ledge>) {
    LEDGES.lock().unwrap_or_else(PoisonError::into_inner).insert((String::from(output), part), ledges);
}

/// The lower edge of the screen, and then everything of the shell that can be seen.
fn ledges(monitor: &Monitor) -> Vec<Ledge> {
    let around = bar::around();

    // under a bar in pieces the edge of the screen can be seen
    let below = {
        let config = &Settings::read().config;

        let whole = matches!(config.bar.style, BarStyle::Hug | BarStyle::Panel);

        if config.bar.edge == Edge::Bottom && !whole { frame::thickness(config) } else { around.bottom }
    };

    let floor = Ledge {
        x: around.left,
        y: monitor.height as f32 - below,
        width: monitor.width as f32 - around.left - around.right,
        radius: 0.0,
        hangs: false,
    };

    let known = LEDGES.lock().unwrap_or_else(PoisonError::into_inner);

    let part = |name: &'static str| known.get(&(monitor.name.clone(), name)).cloned().unwrap_or_default();

    let mut all = vec![floor];

    all.extend(part("bar"));
    all.extend(part("dock"));

    // windows lie on the widgets
    if desktop::in_sight(&monitor.name) {
        all.extend(part("desktop"));
    }

    all.truncate(PLACES);

    all
}

fn values(scene: &Scene, monitor: &Monitor, dark: bool) -> Vec<[f32; 4]> {
    // asks for the next frame as well
    let moves = motion::seconds(true) > 0.0;

    let age = if moves { scene.since.elapsed().as_secs_f64() } else { 600.0 };

    let ledges = ledges(monitor);

    let c = Theme::colors();

    let color = |color: Color| {
        let part = |value: u8| f32::from(value) / 255.0;

        [part(color.red()), part(color.green()), part(color.blue()), 1.0]
    };

    let n = &scene.numbers;

    // a float gets too coarse for smooth steps after some hours
    let mut values = vec![
        [(age % 3600.0) as f32, age as f32, ledges.len() as f32, if dark { 1.0 } else { 0.0 }],
        [n[0], n[1], n[2], n[3]],
        [n[4], n[5], n[6], n[7]],
        color(c.primary),
        color(c.tertiary),
    ];

    // what hangs is told by a radius below zero, which starts at -1
    values.extend(ledges.iter().map(|ledge| [ledge.x, ledge.y, ledge.width, if ledge.hangs { -1.0 - ledge.radius } else { ledge.radius }]));

    values
}

fn window(monitor: &Monitor, front: bool) -> LayerWindow {
    let (namespace, layer) = if front { ("amend4-scene", Layer::Top) } else { ("amend4-scene-behind", Layer::Bottom) };

    let plugins = Plugins::read();

    let scenes: Vec<&Scene> =
        plugins.list.iter().flat_map(|plugin| plugin.scenes.values()).filter(|scene| scene.visible && scene.front == front).collect();

    // nobody sees what is behind the windows
    if scenes.is_empty() || (!front && !desktop::in_sight(&monitor.name)) {
        return away(namespace, layer);
    }

    let size = (monitor.width as f32, monitor.height as f32);

    let dark = luminance(Theme::colors().surface) < 0.5;

    let layers = scenes
        .into_iter()
        .map(|scene| {
            Box::new(Rectangle::new().width(size.0).height(size.1).shader(scene.shader.clone()).shader_values(values(scene, monitor, dark)))
                as Box<dyn Widget>
        })
        .collect();

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(layer)
        .space(Zone::Ignore)
        .namespace(namespace)
        .click_through()
        .child(Stack::new(layers))
}

pub fn front(monitor: &Monitor) -> LayerWindow {
    window(monitor, true)
}

pub fn behind(monitor: &Monitor) -> LayerWindow {
    window(monitor, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = "@fragment\nfn main(corner: Corner) -> @location(0) vec4<f32> {\n    return vec4<f32>(corner.uv, values[0].x, 1.0);\n}\n";

    #[test]
    fn a_good_shader_passes() {
        assert_eq!(check(MAIN), Ok(()));
        assert_eq!(check("@fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> { return vec4<f32>(uv, time, 1.0); }"), Ok(()));
    }

    #[test]
    fn mistakes_are_told_with_their_line() {
        let wrong = MAIN.replace("corner.uv", "corner.nothing");

        assert!(check(&wrong).unwrap_err().starts_with("line 3 "), "{:?}", check(&wrong));
    }

    #[test]
    fn what_the_graphics_card_would_not_take_is_refused() {
        // no colour comes out of it
        assert!(check("@fragment fn main() {}").is_err());

        // amane has nothing to give it
        assert!(check(&format!("@group(0) @binding(7) var<uniform> more: vec4<f32>;\n{MAIN}")).is_err());
        assert!(check("@fragment fn main(@location(1) x: f32) -> @location(0) vec4<f32> { return vec4<f32>(x); }").is_err());

        assert!(check("fn other() {}").is_err());
    }

    #[test]
    fn the_shaders_that_come_along_pass() {
        for (name, _, _, code) in super::super::EXAMPLES {
            let mut rest = code;

            while let Some((_, after)) = rest.split_once("[[") {
                let (text, end) = after.split_once("]]").unwrap();

                if text.contains("@fragment") {
                    assert_eq!(check(text), Ok(()), "{name}");
                }

                rest = end;
            }
        }
    }
}
