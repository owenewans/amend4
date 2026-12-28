//! What cards and panels are made of: a tint, how much shows through it, and the blurred wallpaper
//! behind. The wallpaper is blurred here and not by the compositor, so it looks the same everywhere.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use amane::{Color, Gradient, Image, Rectangle, Shadow, Stack, children};

use crate::config::{Gradients, Surface};
use crate::shell::background::Backdrop;
use crate::theme::{Scheme, alpha, luminance, mix};

use super::parts::{height_of, width_of};

static OPACITY: AtomicU32 = AtomicU32::new(100);
static GRADIENTS: AtomicU32 = AtomicU32::new(0);
static BLUR: AtomicBool = AtomicBool::new(false);
static SHADOWS: AtomicBool = AtomicBool::new(false);

pub fn set(surface: &Surface) {
    OPACITY.store(u32::from(surface.opacity.clamp(30, 100)), Ordering::Relaxed);
    GRADIENTS.store(surface.gradients as u32, Ordering::Relaxed);
    BLUR.store(surface.blur, Ordering::Relaxed);
    SHADOWS.store(surface.shadows, Ordering::Relaxed);
}

fn opacity() -> f32 {
    OPACITY.load(Ordering::Relaxed) as f32 / 100.0
}

/// The opacity of a card. Light cards go grey over a dark wallpaper, so they let half as much through.
fn seen(c: &Scheme) -> f32 {
    if luminance(c.surface) > 0.5 { 1.0 - (1.0 - opacity()) * 0.5 } else { opacity() }
}

/// How far a gradient pulls a card towards the accent.
pub const PULL: f32 = 0.12;

/// The fill of a card or a panel.
pub fn paint(c: &Scheme, base: Color) -> amane::Fill {
    let opacity = seen(c);

    if GRADIENTS.load(Ordering::Relaxed) < Gradients::Cards as u32 {
        return alpha(base, opacity).into();
    }

    // one hue that fades out downwards; two of them turn to mud in the middle
    Gradient::linear(180.0, [(0.0, alpha(mix(base, c.primary, PULL), opacity)), (1.0, alpha(base, opacity))]).into()
}

/// What lies on a card. It lets the card through as far as the card lets the wallpaper through.
pub fn inner(base: Color) -> Color {
    alpha(base, 0.4 + 0.6 * opacity())
}

/// The sky behind the weather: the colour of the theme, turning darker or lighter towards the ground.
pub fn sky(c: &Scheme) -> amane::Fill {
    if GRADIENTS.load(Ordering::Relaxed) == Gradients::Off as u32 {
        return c.primary_container.into();
    }

    Gradient::linear(180.0, [(0.0, c.primary_container), (1.0, horizon(c))]).into()
}

/// Always away from the text, which only gets easier to read on the way down.
pub fn horizon(c: &Scheme) -> Color {
    let away = if luminance(c.on_primary_container) > luminance(c.primary_container) { Color::BLACK } else { Color::WHITE };

    mix(c.primary_container, away, 0.35)
}

/// Where something is on its monitor, so the wallpaper behind it can be found.
#[derive(Clone, Copy)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub screen: (f32, f32),
}

impl Spot {
    pub fn moved(self, x: f32, y: f32) -> Self {
        Self { x: self.x + x, y: self.y + y, ..self }
    }
}

/// Puts the blurred wallpaper and a shadow behind a finished card.
pub fn mounted(c: &Scheme, card: Rectangle, spot: Spot, radius: f32, shadow: bool) -> Rectangle {
    mounted_between(c, card, spot, (radius, radius), shadow)
}

/// The same for a card with other corners at the top than at the bottom.
pub fn mounted_between(c: &Scheme, card: Rectangle, spot: Spot, (top, bottom): (f32, f32), shadow: bool) -> Rectangle {
    let (width, height) = (width_of(&card), height_of(&card));

    let mut back = Rectangle::new().width(width).height(height);

    back = back.radius_top_left(top).radius_top_right(top).radius_bottom_left(bottom).radius_bottom_right(bottom);

    if shadow && SHADOWS.load(Ordering::Relaxed) {
        let depth = if luminance(c.surface) > 0.5 { 0.22 } else { 0.5 };

        back = back.shadow(Shadow::drop(Color::BLACK).opacity(depth).blur(28.0).offset(0.0, 8.0));
    }

    if BLUR.load(Ordering::Relaxed) && opacity() < 1.0 && let Some(picture) = blurred() {
        // the same edge drawn twice is a light line around the corners, so it ends within the card
        const IN: f32 = 1.0;

        let picture = Rectangle::new().width(spot.screen.0).height(spot.screen.1).fill(picture).translate(-spot.x - IN, -spot.y - IN);

        let (top, bottom) = ((top - IN).max(0.0), (bottom - IN).max(0.0));

        let inside = Rectangle::new().width((width - IN * 2.0).max(0.0)).height((height - IN * 2.0).max(0.0)).translate(IN, IN);

        let inside = inside.radius_top_left(top).radius_top_right(top).radius_bottom_left(bottom).radius_bottom_right(bottom);

        back = back.child(Stack::new(children![inside.clip().child(picture)]));
    }

    Rectangle::new().width(width).height(height).child(Stack::new(children![back, card]))
}

fn blurred() -> Option<Image> {
    let backdrop = Backdrop::read();

    if !backdrop.is_picture() {
        return None;
    }

    let path = backdrop.path().clone();

    // tiny, since it is stretched back and nothing sharp is left of it anyway
    path.is_file().then(|| Image::cover(path).thumbnail(320, 180).blurred(5))
}
