//! The palette: made from the wallpaper, an accent or a ready-made scheme, then shared with the
//! views and written out for other programs.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use amane::{Animation, Blend, Color, Easing, Service};
use material_colors::color::Rgb;
use material_colors::dynamic_color::Variant as MaterialVariant;
use material_colors::image::extract_color;
use material_colors::theme::ThemeBuilder;
use serde_json::Value;

use crate::config::{Mode, Settings, Variant, write_atomically};
use crate::paths;

macro_rules! scheme {
    ($($role:ident),* $(,)?) => {
        /// The colour roles the shell uses, named as in Material 3.
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct Scheme {
            $(pub $role: Color,)*
        }

        impl Blend for Scheme {
            fn blend(from: Self, to: Self, amount: f32) -> Self {
                Self { $($role: Color::blend(from.$role, to.$role, amount),)* }
            }
        }

        impl Scheme {
            const ROLES: &[&str] = &[$(stringify!($role)),*];

            fn values(&self) -> Vec<Color> {
                vec![$(self.$role),*]
            }

            fn from_roles(role: impl Fn(&str) -> Option<Color>) -> Option<Self> {
                Some(Self { $($role: role(stringify!($role))?,)* })
            }

            fn from_material(material: &material_colors::scheme::Scheme) -> Self {
                Self { $($role: color(material.$role),)* }
            }
        }
    };
}

scheme! {
    primary, on_primary, primary_container, on_primary_container,
    secondary, on_secondary, secondary_container, on_secondary_container,
    tertiary, on_tertiary, tertiary_container, on_tertiary_container,
    error, on_error, error_container, on_error_container,
    surface, surface_dim, surface_bright,
    surface_container_lowest, surface_container_low, surface_container,
    surface_container_high, surface_container_highest,
    on_surface, on_surface_variant, outline, outline_variant,
}

fn color(rgb: Rgb) -> Color {
    Color::rgb(rgb.red, rgb.green, rgb.blue)
}

/// A colour at another opacity, from 0 to 1.
pub fn alpha(color: Color, opacity: f32) -> Color {
    let scaled = f32::from(color.alpha()) * opacity.clamp(0.0, 1.0);

    Color::rgba(color.red(), color.green(), color.blue(), scaled.round() as u8)
}

pub fn mix(from: Color, to: Color, amount: f32) -> Color {
    Color::blend(from, to, amount.clamp(0.0, 1.0))
}

pub const VARIANTS: [Variant; 9] = [
    Variant::Neutral,
    Variant::TonalSpot,
    Variant::Content,
    Variant::Fidelity,
    Variant::Vibrant,
    Variant::Expressive,
    Variant::FruitSalad,
    Variant::Rainbow,
    Variant::Monochrome,
];

/// The ready-made schemes, from end4pC.
pub const SCHEMES: [(&str, &str, &str); 8] = [
    ("catppuccin", "Catppuccin", include_str!("../assets/schemes/catppuccin.json")),
    ("dracula", "Dracula", include_str!("../assets/schemes/dracula.json")),
    ("everforest", "Everforest", include_str!("../assets/schemes/everforest.json")),
    ("gruvbox", "Gruvbox", include_str!("../assets/schemes/gruvbox.json")),
    ("nord", "Nord", include_str!("../assets/schemes/nord.json")),
    ("onedark", "One Dark", include_str!("../assets/schemes/onedark.json")),
    ("rosepine", "Rosé Pine", include_str!("../assets/schemes/rosepine.json")),
    ("tokyonight", "Tokyo Night", include_str!("../assets/schemes/tokyonight.json")),
];

pub struct Theme {
    scheme: Animation<Scheme>,

    /// How bright the wallpaper is, from left to right and from the top down.
    brightness: Vec<f32>,


    /// What each variant would look like: its primary, secondary and tertiary.
    pub previews: Vec<(Variant, [Color; 3])>,
}

// what a palette depends on, so an unrelated setting does not rebuild it
#[derive(Clone, PartialEq)]
struct Recipe {
    mode: Mode,
    variant: Variant,
    accent: String,
    scheme: String,
    wallpaper: String,
}

static WANTED: Mutex<bool> = Mutex::new(true);
static WAKE: Condvar = Condvar::new();

/// Asks for the palette to be checked against the settings, on the theme's own thread.
pub fn refresh() {
    *WANTED.lock().unwrap_or_else(PoisonError::into_inner) = true;

    WAKE.notify_one();
}

impl Service for Theme {
    fn new() -> Self {
        let scheme = saved_scheme().unwrap_or_else(|| build(Rgb::new(0xb4, 0x8a, 0x78), Variant::Neutral, Mode::Dark));

        Self {
            scheme: Animation::new(scheme).duration(Duration::from_millis(450)).easing(Easing::InOut),
            brightness: Vec::new(),
            previews: Vec::new(),
        }
    }

    fn listen() {
        let mut last = None;
        let mut sources: HashMap<String, Picture> = HashMap::new();

        loop {
            let mut wanted = WANTED.lock().unwrap_or_else(PoisonError::into_inner);

            while !*wanted {
                wanted = WAKE.wait(wanted).unwrap_or_else(PoisonError::into_inner);
            }

            *wanted = false;

            drop(wanted);

            let recipe = recipe();

            if last.as_ref() == Some(&recipe) {
                continue;
            }

            let picture = sources.entry(recipe.wallpaper.clone()).or_insert_with(|| look_at(&recipe.wallpaper));

            let source = parse_hex(&recipe.accent)
                .map_or(picture.color, |accent| Rgb::new(accent.red(), accent.green(), accent.blue()));

            let brightness = picture.brightness.clone();

            let scheme = ready_made(&recipe.scheme, recipe.mode)
                .unwrap_or_else(|| build(source, recipe.variant, recipe.mode));

            let previews = VARIANTS
                .iter()
                .map(|&variant| {
                    let scheme = build(source, variant, recipe.mode);

                    (variant, [scheme.primary, scheme.secondary, scheme.tertiary])
                })
                .collect();

            let mut theme = Self::write();

            theme.scheme.to(scheme);
            theme.brightness = brightness;
            theme.previews = previews;

            drop(theme);

            export(&scheme, recipe.mode);

            last = Some(recipe);
        }
    }
}

impl Theme {
    /// The palette as it looks this frame, partway between two while it changes.
    pub fn colors() -> Scheme {
        Self::read().scheme.value()
    }

    /// How bright the wallpaper is in a part of the screen, given in fractions of it. None
    /// without a wallpaper.
    pub fn brightness_in(&self, x: (f32, f32), y: (f32, f32)) -> Option<f32> {
        let cell = |at: f32, count: usize| ((at.clamp(0.0, 1.0) * count as f32) as usize).min(count - 1);

        let mut cells = Vec::new();

        for row in cell(y.0, ROWS)..=cell(y.1, ROWS) {
            for column in cell(x.0, COLUMNS)..=cell(x.1, COLUMNS) {
                cells.push(*self.brightness.get(row * COLUMNS + column)?);
            }
        }

        Some(cells.iter().sum::<f32>() / cells.len() as f32)
    }
}

fn recipe() -> Recipe {
    let settings = Settings::read();
    let theme = &settings.config.theme;

    Recipe {
        mode: theme.mode,
        variant: theme.variant,
        accent: theme.accent.clone(),
        scheme: theme.scheme.clone(),
        wallpaper: settings.config.wallpaper.path.clone(),
    }
}

const COLUMNS: usize = 16;
const ROWS: usize = 9;

/// What the shell needs to know about a wallpaper.
struct Picture {
    color: Rgb,
    brightness: Vec<f32>,
}

fn look_at(wallpaper: &str) -> Picture {
    let Some((width, pixels)) = sample(&paths::expand(wallpaper)) else {
        // a neutral clay, for a shell that has no wallpaper yet
        return Picture { color: Rgb::new(0xb4, 0x8a, 0x78), brightness: Vec::new() };
    };

    Picture { color: extract_color(&pixels), brightness: brightness(width, &pixels) }
}

fn brightness(width: usize, pixels: &[Rgb]) -> Vec<f32> {
    let height = pixels.len().div_ceil(width);

    let mut cells = vec![(0.0, 0.0_f32); COLUMNS * ROWS];

    for (index, pixel) in pixels.iter().enumerate() {
        let (column, row) = (index % width * COLUMNS / width, index / width * ROWS / height);

        let cell = &mut cells[row * COLUMNS + column];

        cell.0 += luminance(Color::rgb(pixel.red, pixel.green, pixel.blue));
        cell.1 += 1.0;
    }

    cells.into_iter().map(|(sum, count)| sum / count.max(1.0)).collect()
}

fn build(source: Rgb, variant: Variant, mode: Mode) -> Scheme {
    let variant = match variant {
        Variant::Neutral => MaterialVariant::Neutral,
        Variant::TonalSpot => MaterialVariant::TonalSpot,
        Variant::Content => MaterialVariant::Content,
        Variant::Fidelity => MaterialVariant::Fidelity,
        Variant::Vibrant => MaterialVariant::Vibrant,
        Variant::Expressive => MaterialVariant::Expressive,
        Variant::FruitSalad => MaterialVariant::FruitSalad,
        Variant::Rainbow => MaterialVariant::Rainbow,
        Variant::Monochrome => MaterialVariant::Monochrome,
    };

    let schemes = ThemeBuilder::with_source(source).variant(variant).build().schemes;

    let mut scheme = match mode {
        Mode::Dark => Scheme::from_material(&schemes.dark),
        Mode::Light => Scheme::from_material(&schemes.light),
    };

    legible(&mut scheme);

    scheme
}

/// Moves a colour towards another in small steps until text on it, or it on a surface, is readable.
fn towards(color: Color, goal: Color, against: Color, least: f32) -> Color {
    (0..=20).map(|step| mix(color, goal, step as f32 / 20.0)).find(|color| contrast(*color, against) >= least).unwrap_or(goal)
}

pub fn contrast(first: Color, second: Color) -> f32 {
    let (first, second) = (luminance(first) + 0.05, luminance(second) + 0.05);

    first.max(second) / first.min(second)
}

pub fn luminance(color: Color) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;

        if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };

    0.2126 * channel(color.red()) + 0.7152 * channel(color.green()) + 0.0722 * channel(color.blue())
}

/// Some schemes have text a shade too faint for our small sizes, on the lighter of our surfaces.
fn legible(scheme: &mut Scheme) {
    let raised = scheme.surface_container_highest;

    for (text, ground, least) in [
        (&mut scheme.on_surface, raised, 4.6),
        (&mut scheme.on_surface_variant, raised, 4.6),
        (&mut scheme.tertiary, scheme.surface_container_high, 4.6),
        (&mut scheme.secondary, raised, 3.1),
        (&mut scheme.on_primary_container, scheme.primary_container, 4.6),
        (&mut scheme.on_secondary_container, scheme.secondary_container, 4.6),
        (&mut scheme.on_tertiary_container, scheme.tertiary_container, 4.6),
        (&mut scheme.on_error_container, scheme.error_container, 4.6),
        (&mut scheme.on_primary, scheme.primary, 4.6),
        (&mut scheme.on_error, scheme.error, 4.6),
    ] {
        let strongest = if luminance(ground) > 0.18 { Color::BLACK } else { Color::WHITE };

        *text = towards(*text, strongest, ground, least);
    }
}

/// Reads a scheme file: its surfaces as they are, with containers mixed from its accents.
pub fn ready_made(name: &str, mode: Mode) -> Option<Scheme> {
    let (_, _, text) = SCHEMES.iter().find(|(id, _, _)| *id == name)?;

    let file: Value = serde_json::from_str(text).ok()?;

    let side = &file[if mode == Mode::Dark { "dark" } else { "light" }];

    let role = |name: &str| parse_hex(side[name].as_str()?);
    let accent = |name: &str| parse_hex(side["accents"][file["defaults"][name].as_str()?].as_str()?);

    let surface = role("surface")?;
    let text_color = role("on_surface")?;
    let on_accent = role("on_accent")?;

    let mut scheme = Scheme::from_roles(|name| {
        if let Some(color) = role(name) {
            return Some(color);
        }

        let family = ["primary", "secondary", "tertiary", "error"].into_iter().find(|family| name.contains(family))?;

        let base = if family == "error" { role("error")? } else { accent(family)? };

        Some(match (name.starts_with("on_"), name.ends_with("_container")) {
            (false, false) => base,
            (true, false) => on_accent,
            (false, true) => mix(surface, base, 0.28),
            (true, true) => mix(text_color, base, 0.2),
        })
    })?;

    legible(&mut scheme);

    Some(scheme)
}

pub fn parse_hex(text: &str) -> Option<Color> {
    let digits = text.trim().trim_start_matches('#');

    if digits.len() != 6 {
        return None;
    }

    let number = u32::from_str_radix(digits, 16).ok()?;

    Some(Color::rgb((number >> 16) as u8, (number >> 8) as u8, number as u8))
}

/// About sixteen thousand pixels spread over the image, which is plenty to find its colours.
fn sample(path: &Path) -> Option<(usize, Vec<Rgb>)> {
    let (width, height, channels, bytes) = decode(path)?;

    let step = ((width * height) as f64 / 16_384.0).sqrt().max(1.0) as usize;

    let mut pixels = Vec::new();

    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let at = (y * width + x) * channels;

            let (red, green, blue) = match channels {
                1 | 2 => (bytes[at], bytes[at], bytes[at]),
                _ => (bytes[at], bytes[at + 1], bytes[at + 2]),
            };

            pixels.push(Rgb::new(red, green, blue));
        }
    }

    (!pixels.is_empty()).then_some((width.div_ceil(step), pixels))
}

fn decode(path: &Path) -> Option<(usize, usize, usize, Vec<u8>)> {
    let bytes = fs::read(path).ok()?;

    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let mut decoder = png::Decoder::new(BufReader::new(File::open(path).ok()?));

        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);

        let mut reader = decoder.read_info().ok()?;
        let mut pixels = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut pixels).ok()?;

        return Some((info.width as usize, info.height as usize, info.color_type.samples(), pixels));
    }

    let options = zune_core::options::DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_core::colorspace::ColorSpace::RGB);

    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(zune_core::bytestream::ZCursor::new(bytes), options);

    let pixels = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;

    Some((width, height, 3, pixels))
}

fn saved_scheme() -> Option<Scheme> {
    let text = fs::read_to_string(paths::state("theme/colors.json")).ok()?;

    let file: Value = serde_json::from_str(&text).ok()?;

    Scheme::from_roles(|role| parse_hex(file[role].as_str()?))
}

/// Writes the palette for terminals, GTK and scripts. Nothing outside our own folder is touched.
fn export(scheme: &Scheme, mode: Mode) {
    let folder = paths::state("theme");
    let roles: Vec<(&str, String)> =
        Scheme::ROLES.iter().copied().zip(scheme.values().iter().map(Color::hex)).collect();

    let json: serde_json::Map<String, Value> =
        roles.iter().map(|(role, hex)| (String::from(*role), Value::from(hex.as_str()))).collect();

    let css: String = roles.iter().map(|(role, hex)| format!("@define-color {role} {hex};\n")).collect();

    let terminal = terminal_colors(scheme, mode);

    let kitty = format!(
        "foreground {fg}\nbackground {bg}\ncursor {cursor}\nselection_foreground {on}\nselection_background {cursor}\n{}",
        terminal.iter().enumerate().map(|(index, color)| format!("color{index} {}\n", color.hex())).collect::<String>(),
        fg = scheme.on_surface.hex(),
        bg = scheme.surface.hex(),
        cursor = scheme.primary.hex(),
        on = scheme.on_primary.hex(),
    );

    let bare = |color: Color| String::from(color.hex().trim_start_matches('#'));

    let foot = format!(
        "[colors]\nforeground={}\nbackground={}\n{}",
        bare(scheme.on_surface),
        bare(scheme.surface),
        terminal
            .iter()
            .enumerate()
            .map(|(index, color)| {
                let family = if index < 8 { "regular" } else { "bright" };

                format!("{family}{}={}\n", index % 8, bare(*color))
            })
            .collect::<String>(),
    );

    let files = [
        ("colors.json", serde_json::to_string_pretty(&json).unwrap_or_default()),
        ("colors.css", css),
        ("kitty.conf", kitty),
        ("foot.ini", foot),
    ];

    for (name, text) in files {
        if let Err(error) = write_atomically(&folder.join(name), &text) {
            eprintln!("amend4: could not write {name}: {error}");
        }
    }

    let settings = Settings::read();
    let theme = settings.config.theme.clone();

    drop(settings);

    if theme.sync_apps {
        let preference = if mode == Mode::Dark { "prefer-dark" } else { "prefer-light" };

        amane::spawn(&format!("gsettings set org.gnome.desktop.interface color-scheme {preference}"));
    }

    if !theme.hook.is_empty() {
        amane::spawn(&theme.hook);
    }
}

// the usual sixteen, pulled a little towards the primary so they belong with it
fn terminal_colors(scheme: &Scheme, mode: Mode) -> [Color; 16] {
    let hues = match mode {
        Mode::Dark => ["#e5796d", "#9cc28a", "#e0bf7a", "#86aede", "#c79bd6", "#7fc4bd"],
        Mode::Light => ["#a8362b", "#3f7032", "#7a5a0c", "#2f5f9e", "#7d4490", "#1e6f69"],
    };

    let tinted = hues.map(|hex| mix(Color::from(hex), scheme.primary, 0.18));
    let bright = tinted.map(|color| mix(color, scheme.on_surface, 0.22));

    [
        scheme.surface_container_high,
        tinted[0],
        tinted[1],
        tinted[2],
        tinted[3],
        tinted[4],
        tinted[5],
        scheme.on_surface_variant,
        scheme.outline,
        bright[0],
        bright[1],
        bright[2],
        bright[3],
        bright[4],
        bright[5],
        scheme.on_surface,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::surface::{PULL, horizon};

    // every pair the interface puts text on has to be readable in every palette
    #[test]
    fn text_is_readable_in_every_palette() {
        for mode in [Mode::Dark, Mode::Light] {
            let generated = VARIANTS.iter().map(|&variant| {
                (format!("{variant:?}"), build(Rgb::new(0x4a, 0x7f, 0xb5), variant, mode))
            });

            let ready = SCHEMES.iter().map(|(id, _, _)| (String::from(*id), ready_made(id, mode).expect("scheme file is complete")));

            for (name, scheme) in generated.chain(ready) {
                let tinted = mix(scheme.surface_container_low, scheme.primary, PULL);

                let pairs = [
                    ("body", scheme.on_surface, scheme.surface_container, 4.5),
                    ("muted", scheme.on_surface_variant, scheme.surface_container, 4.5),
                    ("primary", scheme.on_primary, scheme.primary, 4.5),
                    ("container", scheme.on_secondary_container, scheme.secondary_container, 4.5),
                    ("body in a group", scheme.on_surface, scheme.surface_container_highest, 4.5),
                    ("muted in a group", scheme.on_surface_variant, scheme.surface_container_high, 4.5),
                    ("muted on a button", scheme.on_surface_variant, scheme.surface_container_highest, 4.5),
                    ("weekend", scheme.tertiary, scheme.surface_container_high, 4.5),
                    ("headline", scheme.on_primary_container, scheme.primary_container, 4.5),
                    ("attention", scheme.on_tertiary_container, scheme.tertiary_container, 4.5),
                    ("alarm", scheme.on_error_container, scheme.error_container, 4.5),
                    ("error", scheme.on_error, scheme.error, 4.5),
                    ("ring", scheme.secondary, scheme.surface_container_highest, 3.0),
                    // the far ends of the gradients
                    ("body on a gradient", scheme.on_surface, tinted, 4.5),
                    ("muted on a gradient", scheme.on_surface_variant, tinted, 4.5),
                    ("sky", scheme.on_primary_container, horizon(&scheme), 4.5),
                ];

                for (pair, text, background, least) in pairs {
                    let found = contrast(text, background);

                    assert!(found >= least, "{name} {mode:?} {pair}: {found:.2}");
                }
            }
        }
    }

    #[test]
    fn brightness_follows_the_picture() {
        // black on the left, white on the right
        let pixels: Vec<Rgb> = (0..64 * 36).map(|at| if at % 64 < 32 { Rgb::new(0, 0, 0) } else { Rgb::new(255, 255, 255) }).collect();

        let cells = brightness(64, &pixels);

        assert_eq!(cells.len(), COLUMNS * ROWS);
        assert!(cells[0] < 0.01 && cells[COLUMNS - 1] > 0.99);
    }


    #[test]
    fn hex_needs_six_digits() {
        assert_eq!(parse_hex("#102030"), Some(Color::rgb(16, 32, 48)));
        assert_eq!(parse_hex("#123"), None);
        assert_eq!(parse_hex("oops!!"), None);
    }
}
