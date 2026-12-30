//! The palette: made from the wallpaper, an accent or a ready-made scheme, then shared with the
//! views and written out for other programs.

use std::collections::HashMap;
use std::fs;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use amane::{Animation, Blend, Color, Easing, Service};
use material_colors::color::Rgb;
use material_colors::dynamic_color::{DynamicScheme, Variant as MaterialVariant};
use material_colors::hct::Hct;
use material_colors::palette::TonalPalette;
use serde_json::Value;

use crate::config::{Mode, Settings, Variant, WidgetKind, write_atomically};
use crate::paths;
use crate::picture::{Picture, brightness_in};
use crate::services::held::shared;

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

/// One of a few colours for something that has none of its own. They differ in hue, and in
/// nothing else from the accent, so that they belong to the same scheme.
pub fn own_color(c: &Scheme, which: usize) -> Color {
    const HUES: [f64; 7] = [25.0, 60.0, 100.0, 150.0, 200.0, 265.0, 325.0];

    let accent = Hct::new(Rgb::new(c.primary.red(), c.primary.green(), c.primary.blue()));

    let hue = HUES[which % HUES.len()];

    // a little towards the accent, the shorter way round
    let turn = (accent.get_hue() - hue + 540.0) % 360.0 - 180.0;

    let hue = (hue + (turn / 2.0).clamp(-12.0, 12.0) + 360.0) % 360.0;

    // a scheme without colour stays without it
    let chroma = if accent.get_chroma() < 8.0 { accent.get_chroma() } else { accent.get_chroma().clamp(32.0, 48.0) };

    color(Hct::from(hue, chroma, accent.get_tone()).into())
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

    /// The same for each widget on the desktop, which can be light or dark on its own.
    widgets: Vec<(WidgetKind, Animation<Scheme>)>,

    /// How bright the wallpaper is, from left to right and from the top down.
    brightness: Vec<f32>,

    /// What each variant would look like: its primary, secondary and tertiary.
    pub previews: Vec<(Variant, [Color; 3])>,

    /// The colours found in the wallpaper, to build the palette from another one.
    pub found: Vec<Color>,
}

// what a palette depends on, so an unrelated setting does not rebuild it
#[derive(Clone, PartialEq)]
struct Recipe {
    mode: Mode,
    widgets: Vec<(WidgetKind, Mode)>,
    variant: Variant,
    accent: String,
    pick: usize,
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

shared!(Theme);

fn fading(scheme: Scheme) -> Animation<Scheme> {
    Animation::new(scheme).duration(Duration::from_millis(450)).easing(Easing::InOut)
}

impl Service for Theme {
    fn new() -> Self {
        let scheme = saved_scheme().unwrap_or_else(|| build(&Seeds::from(Rgb::new(0xb4, 0x8a, 0x78)), Variant::TonalSpot, Mode::Dark));

        Self {
            scheme: fading(scheme),
            widgets: saved_widgets(),
            brightness: Vec::new(),
            previews: Vec::new(),
            found: Vec::new(),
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

            let picture = sources.entry(recipe.wallpaper.clone()).or_insert_with(|| Picture::open(&recipe.wallpaper));

            let seeds = match parse_hex(&recipe.accent) {
                Some(accent) => Seeds::from(Rgb::new(accent.red(), accent.green(), accent.blue())),
                None => Seeds::of(picture, recipe.pick),
            };

            let brightness = picture.brightness.clone();
            let found = picture.colors.iter().map(|&rgb| color(rgb)).collect();

            let in_mode = |mode| ready_made(&recipe.scheme, mode).unwrap_or_else(|| build(&seeds, recipe.variant, mode));

            let scheme = in_mode(recipe.mode);
            let other = std::cell::OnceCell::new();

            let widgets: Vec<(WidgetKind, Scheme)> = recipe
                .widgets
                .iter()
                .map(|&(kind, mode)| (kind, if mode == recipe.mode { scheme } else { *other.get_or_init(|| in_mode(mode)) }))
                .collect();

            let previews = VARIANTS
                .iter()
                .map(|&variant| {
                    let scheme = build(&seeds, variant, recipe.mode);

                    (variant, [scheme.primary, scheme.secondary, scheme.tertiary])
                })
                .collect();

            let mut theme = Self::write();

            theme.scheme.to(scheme);

            theme.widgets.retain(|(kind, _)| widgets.iter().any(|(wanted, _)| wanted == kind));

            for &(kind, own) in &widgets {
                match theme.widgets.iter_mut().find(|(known, _)| *known == kind) {
                    Some((_, shown)) => shown.to(own),
                    None => theme.widgets.push((kind, fading(own))),
                }
            }

            theme.brightness = brightness;
            theme.previews = previews;
            theme.found = found;

            drop(theme);

            // other programs do not care about a widget
            let same = last.as_ref().is_some_and(|last: &Recipe| Recipe { widgets: recipe.widgets.clone(), ..last.clone() } == recipe);

            if !same {
                export(&scheme, recipe.mode);
            }

            save_widgets(&widgets);

            last = Some(recipe);
        }
    }
}

/// The dark and the light palette of a picture that is not the wallpaper.
pub fn of_picture(path: &std::path::Path) -> (Scheme, Scheme) {
    let picture = Picture::open(&path.to_string_lossy());

    let seeds = Seeds::of(&picture, 0);

    // stays close to the picture, whatever the shell does with the wallpaper
    (build(&seeds, Variant::TonalSpot, Mode::Dark), build(&seeds, Variant::TonalSpot, Mode::Light))
}

/// Something between two palettes.
pub fn blend(from: Scheme, to: Scheme, amount: f32) -> Scheme {
    if amount >= 1.0 { to } else { Blend::blend(from, to, amount) }
}

impl Theme {
    /// The palette as it looks this frame, partway between two while it changes.
    pub fn colors() -> Scheme {
        Self::read().scheme.value()
    }

    /// The palette of a widget on the desktop.
    pub fn of_widget(kind: WidgetKind) -> Scheme {
        let theme = Self::read();

        theme.widgets.iter().find(|(known, _)| *known == kind).map_or_else(|| theme.scheme.value(), |(_, own)| own.value())
    }

    /// How bright the wallpaper is in a part of the screen, given in fractions of it. None
    /// without a wallpaper.
    pub fn brightness_in(&self, x: (f32, f32), y: (f32, f32)) -> Option<f32> {
        brightness_in(&self.brightness, x, y)
    }
}

fn recipe() -> Recipe {
    let settings = Settings::read();
    let theme = &settings.config.theme;

    Recipe {
        mode: theme.mode,
        widgets: settings.config.widgets.iter().map(|placement| (placement.kind, placement.mode.unwrap_or(theme.mode))).collect(),
        variant: theme.variant,
        accent: theme.accent.clone(),
        pick: theme.pick,
        scheme: theme.scheme.clone(),
        wallpaper: settings.config.wallpaper.path.clone(),
    }
}

/// What a palette grows from.
struct Seeds {
    main: Hct,
    /// A second colour of the wallpaper, for the parts that stand apart from the rest.
    second: Option<Hct>,
    /// What surfaces are tinted with.
    tint: Hct,
}

impl From<Rgb> for Seeds {
    fn from(color: Rgb) -> Self {
        let main = Hct::new(color);

        Self { main, second: None, tint: main }
    }
}

impl Seeds {
    fn of(picture: &Picture, pick: usize) -> Self {
        let tint = Hct::new(picture.tint);

        let Some(&main) = picture.colors.get(pick).or(picture.colors.first()) else {
            // nothing in the picture stands out, so nothing in the shell does
            return Self { main: tint, second: None, tint };
        };

        let second = picture.colors.iter().find(|&&color| color != main).map(|&color| Hct::new(color));

        Self { main: Hct::new(main), second, tint }
    }
}

fn build(seeds: &Seeds, variant: Variant, mode: Mode) -> Scheme {
    let dark = mode == Mode::Dark;

    let material = |variant| DynamicScheme::by_variant(seeds.main.into(), &variant, dark, None);

    let made = match variant {
        Variant::TonalSpot => tonal(seeds, dark),
        Variant::Neutral => material(MaterialVariant::Neutral),
        Variant::Content => material(MaterialVariant::Content),
        Variant::Fidelity => material(MaterialVariant::Fidelity),
        Variant::Vibrant => material(MaterialVariant::Vibrant),
        Variant::Expressive => material(MaterialVariant::Expressive),
        Variant::FruitSalad => material(MaterialVariant::FruitSalad),
        Variant::Rainbow => material(MaterialVariant::Rainbow),
        Variant::Monochrome => material(MaterialVariant::Monochrome),
    };

    let mut scheme = Scheme::from_material(&made.into());

    legible(&mut scheme);

    scheme
}

/// Material's tonal palettes are equally colourful whatever they are made from, so a grey wallpaper
/// gives a blue shell. Here they are as colourful as the wallpaper.
fn tonal(seeds: &Seeds, dark: bool) -> DynamicScheme {
    let main = seeds.main;

    // a dull colour is lifted a little, a neon one is held back
    let strength = |chroma: f64| 50.0 * (1.0 - (-chroma / 26.0).exp());

    let chroma = strength(main.get_chroma());

    let third = match seeds.second {
        Some(second) => TonalPalette::of(second.get_hue(), strength(second.get_chroma()).min(40.0)),
        None => TonalPalette::of((main.get_hue() + 60.0) % 360.0, chroma * 0.65),
    };

    let tint = strength(seeds.tint.get_chroma());

    DynamicScheme::new(
        main,
        MaterialVariant::TonalSpot,
        dark,
        None,
        TonalPalette::of(main.get_hue(), chroma),
        TonalPalette::of(main.get_hue(), chroma * 0.42),
        third,
        TonalPalette::of(seeds.tint.get_hue(), (tint * 0.24).min(8.0)),
        TonalPalette::of(seeds.tint.get_hue(), (tint * 0.34).min(11.0)),
        None,
    )
}

/// The main roles a picture leads to, for looking at them outside of the shell.
#[cfg(test)]
pub fn looks(picture: &Picture, pick: usize) -> Vec<Color> {
    let seeds = Seeds::of(picture, pick);

    [Mode::Dark, Mode::Light]
        .into_iter()
        .flat_map(|mode| {
            let c = build(&seeds, Variant::TonalSpot, mode);

            [c.surface, c.surface_container_high, c.primary, c.primary_container, c.secondary_container, c.tertiary, c.on_surface]
        })
        .collect()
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

fn saved_scheme() -> Option<Scheme> {
    let text = fs::read_to_string(paths::state("theme/colors.json")).ok()?;

    from_roles(&serde_json::from_str(&text).ok()?)
}

/// What the widgets looked like the last time, so none of them changes its colours at the start.
fn saved_widgets() -> Vec<(WidgetKind, Animation<Scheme>)> {
    let text = fs::read_to_string(paths::state("theme/widgets.json")).unwrap_or_default();

    let saved: serde_json::Map<String, Value> = serde_json::from_str(&text).unwrap_or_default();

    saved.into_iter().filter_map(|(name, own)| Some((serde_json::from_value(Value::from(name)).ok()?, fading(from_roles(&own)?)))).collect()
}

fn save_widgets(widgets: &[(WidgetKind, Scheme)]) {
    let name = |kind: &WidgetKind| Some(String::from(serde_json::to_value(kind).ok()?.as_str()?));

    let saved: serde_json::Map<String, Value> = widgets.iter().filter_map(|(kind, own)| Some((name(kind)?, roles(own)))).collect();

    save("widgets.json", &serde_json::to_string_pretty(&saved).unwrap_or_default());
}

fn from_roles(file: &Value) -> Option<Scheme> {
    Scheme::from_roles(|role| parse_hex(file[role].as_str()?))
}

fn roles(scheme: &Scheme) -> Value {
    scheme.named().into_iter().map(|(role, color)| (String::from(role), Value::from(color.hex()))).collect()
}

impl Scheme {
    pub fn named(&self) -> Vec<(&'static str, Color)> {
        Self::ROLES.iter().copied().zip(self.values()).collect()
    }
}

fn save(name: &str, text: &str) {
    if let Err(error) = write_atomically(&paths::state("theme").join(name), text) {
        eprintln!("amend4: could not write {name}: {error}");
    }
}

/// Writes the palette for terminals, GTK and scripts. Nothing outside our own folder is touched.
fn export(scheme: &Scheme, mode: Mode) {
    let css: String =
        Scheme::ROLES.iter().zip(scheme.values()).map(|(role, color)| format!("@define-color {role} {};\n", color.hex())).collect();

    let terminal = terminal_colors(scheme, mode);

    let kitty = format!(
        "foreground {fg}\nbackground {bg}\ncursor {cursor}\nselection_foreground {on}\nselection_background {cursor}\n\
         active_border_color {cursor}\ninactive_border_color {line}\n\
         active_tab_foreground {on}\nactive_tab_background {cursor}\n\
         inactive_tab_foreground {quiet}\ninactive_tab_background {raised}\ntab_bar_background none\n{}",
        terminal.iter().enumerate().map(|(index, color)| format!("color{index} {}\n", color.hex())).collect::<String>(),
        fg = scheme.on_surface.hex(),
        bg = scheme.surface.hex(),
        cursor = scheme.primary.hex(),
        on = scheme.on_primary.hex(),
        line = scheme.outline_variant.hex(),
        quiet = scheme.on_surface_variant.hex(),
        raised = scheme.surface_container_high.hex(),
    );

    let bare = |color: Color| String::from(color.hex().trim_start_matches('#'));

    let foot = format!(
        "[colors-dark]\nforeground={}\nbackground={}\n{}",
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
        ("colors.json", serde_json::to_string_pretty(&roles(scheme)).unwrap_or_default()),
        ("colors.css", css),
        ("kitty.conf", kitty),
        ("foot.ini", foot),
        ("fish.fish", fish(scheme)),
        ("starship.toml", starship(scheme)),
    ];

    for (name, text) in files {
        save(name, &text);
    }

    crate::services::dolphin::export(scheme);
    crate::services::qt::export(scheme);

    let settings = Settings::read();
    let theme = settings.config.theme.clone();

    drop(settings);

    if theme.prism {
        crate::services::prism::export(scheme);
    }

    if theme.thunderbird {
        crate::services::thunderbird::export(scheme, mode);
    }

    crate::services::looks::export(scheme, mode);

    if theme.sync_apps {
        let preference = if mode == Mode::Dark { "prefer-dark" } else { "prefer-light" };

        amane::spawn(&format!("gsettings set org.gnome.desktop.interface color-scheme {preference}"));
    }

    if !theme.hook.is_empty() {
        amane::spawn(&theme.hook);
    }
}

fn fish(scheme: &Scheme) -> String {
    let colors = [
        ("normal", scheme.on_surface),
        ("command", scheme.primary),
        ("keyword", scheme.primary),
        ("param", scheme.on_surface),
        ("option", scheme.secondary),
        ("quote", scheme.tertiary),
        ("redirection", scheme.secondary),
        ("end", scheme.secondary),
        ("operator", scheme.tertiary),
        ("escape", scheme.tertiary),
        ("error", scheme.error),
        ("comment", scheme.outline),
        ("autosuggestion", scheme.outline),
        ("cancel", scheme.error),
        ("cwd", scheme.primary),
        ("user", scheme.secondary),
        ("host", scheme.secondary),
    ];

    let bare = |color: Color| String::from(color.hex().trim_start_matches('#'));

    let mut text: String = colors.iter().map(|(name, color)| format!("set -g fish_color_{name} {}\n", bare(*color))).collect();

    text += &format!(
        "set -g fish_color_valid_path --underline\n\
         set -g fish_color_selection {on} --background={chosen}\n\
         set -g fish_color_search_match --background={chosen}\n\
         set -g fish_pager_color_completion {ink}\n\
         set -g fish_pager_color_description {quiet}\n\
         set -g fish_pager_color_prefix {primary} --bold\n\
         set -g fish_pager_color_progress {quiet}\n\
         set -g fish_pager_color_selected_background --background={chosen}\n",
        on = bare(scheme.on_secondary_container),
        chosen = bare(scheme.secondary_container),
        ink = bare(scheme.on_surface),
        quiet = bare(scheme.on_surface_variant),
        primary = bare(scheme.primary),
    );

    text + include_str!("theme.fish")
}

fn starship(scheme: &Scheme) -> String {
    let colors = [
        ("black", scheme.on_primary),
        ("red", scheme.error),
        ("green", scheme.primary),
        ("yellow", scheme.secondary),
        ("blue", scheme.primary),
        ("purple", scheme.tertiary),
        ("cyan", scheme.tertiary),
        ("white", scheme.on_surface),
    ];

    let lines: String = colors.iter().map(|(name, color)| format!("{name} = '{}'\n", color.hex())).collect();

    format!("\n[palettes.amend4]\n{lines}")
}

// the usual sixteen, pulled a little towards the primary so they belong with it
pub fn terminal_colors(scheme: &Scheme, mode: Mode) -> [Color; 16] {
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
            let sources = [(0x4a, 0x7f, 0xb5), (0x80, 0x80, 0x80), (0x6b, 0x66, 0x5c), (0xff, 0x20, 0x10), (0xe8, 0xe0, 0x30), (0x10, 0xe0, 0x60), (0x90, 0x20, 0xf0)];

            let generated = sources.into_iter().flat_map(|(red, green, blue)| {
                VARIANTS.iter().map(move |&variant| {
                    let mut seeds = Seeds::from(Rgb::new(red, green, blue));

                    seeds.second = Some(Hct::new(Rgb::new(blue, red, green)));

                    (format!("{variant:?} from {red:02x}{green:02x}{blue:02x}"), build(&seeds, variant, mode))
                })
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
    fn a_grey_wallpaper_makes_a_grey_shell() {
        let grey = Rgb::new(0x30, 0x30, 0x31);

        for mode in [Mode::Dark, Mode::Light] {
            let picture = Picture { colors: Vec::new(), tint: grey, brightness: Vec::new() };

            let scheme = build(&Seeds::of(&picture, 0), Variant::TonalSpot, mode);

            for color in [scheme.primary, scheme.primary_container, scheme.surface, scheme.tertiary] {
                let (least, most) = [color.red(), color.green(), color.blue()].into_iter().fold((255, 0), |(least, most), value| (value.min(least), value.max(most)));

                assert!(most - least < 14, "{}", color.hex());
            }
        }
    }

    #[test]
    fn hex_needs_six_digits() {
        assert_eq!(parse_hex("#102030"), Some(Color::rgb(16, 32, 48)));
        assert_eq!(parse_hex("#123"), None);
        assert_eq!(parse_hex("oops!!"), None);
    }
}
