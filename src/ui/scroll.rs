//! What is taller than its place. A wheel moves it in steps that glide, a touchpad moves it as far
//! as the fingers go, and a handle at the side shows where it is.
//!
//! Amane has a scroll area of its own, but that jumps by 15 pixels for a step and shows nothing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use amane::{Center, Full, Padding, Rectangle, Scroll, Stack, Start, Widget, children};

use super::motion::{self, QUICK, glide};
use super::height_of;
use crate::theme::{Scheme, alpha, mix};

/// How far one step of a wheel goes.
const STEP: f32 = 96.0;

/// How many pixels of a touchpad amane calls a line.
const LINE: f32 = 15.0;

/// The handle gets no shorter than this, however much there is.
const SHORTEST: f32 = 48.0;

/// How long after the last turn of a wheel, and after fingers have gone, a list rests again.
const RESTS: (Duration, Duration) = (Duration::from_millis(260), Duration::from_millis(120));

/// While the handle moves at least this often, it is still the same grip.
const GRIP: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Default)]
struct Place {
    /// Where it goes, in pixels from the top.
    to: f32,
    /// It is there at once, since a finger or the pointer leads it.
    led: bool,
    /// How far below the top of the handle it was taken, and when it moved last.
    held: Option<(f32, Instant)>,
    /// When it was moved last.
    stirred: Option<Instant>,
    /// How much of it is seen at once.
    height: f32,
    /// Which list this is about, of those that are shown here in turn.
    turn: u64,
}

impl Place {
    fn rests(&self) -> bool {
        self.stirred.is_none_or(|since| since.elapsed() > if self.led { RESTS.1 } else { RESTS.0 })
    }
}

thread_local! {
    static PLACES: RefCell<HashMap<&'static str, Place>> = RefCell::default();
}

fn place(id: &'static str) -> Place {
    PLACES.with_borrow(|places| places.get(id).copied().unwrap_or_default())
}

fn change(id: &'static str, edit: impl FnOnce(&mut Place)) {
    PLACES.with_borrow_mut(|places| edit(places.entry(id).or_default()));
}

/// Where a list is, for one that is so long that only what is in sight is made.
pub struct Sight {
    pub offset: f32,
    /// Nobody moves it, so what comes under the pointer now is what the pointer is on.
    pub rests: bool,
}

/// `turn` changes when another list takes the place of the one before. That one starts at its top.
pub fn sight(id: &'static str, turn: u64, height: f32, whole: f32) -> Sight {
    if place(id).turn != turn {
        change(id, |place| *place = Place { turn, ..Default::default() });

        motion::put(&format!("scroll {id}"), 0.0);
    }

    change(id, |place| place.height = height);

    let rests = place(id).rests();

    Sight { offset: offset(id, (whole - height).max(0.0)), rests }
}

/// Moves a list as little as it takes to show all of this part of it.
pub fn reveal(id: &'static str, top: f32, bottom: f32) {
    change(id, |place| {
        place.to = place.to.min(top).max(bottom - place.height);
        place.led = false;
        place.stirred = Some(Instant::now());
    });
}

/// How far it is moved now, in whole pixels: letters only stand on those, and would shake against
/// what is behind them.
fn offset(id: &'static str, last: f32) -> f32 {
    let name = format!("scroll {id}");

    let Place { to, led, .. } = place(id);

    let to = to.clamp(0.0, last);

    if led {
        motion::put(&name, to);

        return to.round();
    }

    glide(name, to, QUICK).round()
}

/// How far a turn goes, and whether fingers do it. A wheel turns in whole steps, a fine one in
/// eighths of them, and what a touchpad says is hardly ever either.
fn way(lines: f32) -> (f32, bool) {
    let eighths = lines * 8.0;

    if (eighths - eighths.round()).abs() < 0.001 { (lines * STEP, false) } else { (lines * LINE, true) }
}

/// The handle on a track this long: where it begins, and how long it is.
fn handle(track: f32, view: f32, whole: f32, offset: f32) -> (f32, f32) {
    let long = (track * view / whole).clamp(SHORTEST.min(track), track);

    let part = (offset / (whole - view).max(1.0)).clamp(0.0, 1.0);

    ((track - long) * part, long)
}

/// `strip` is how much of the width is free at the right. The handle stands there and can be taken.
/// Without one it is a thin line over what is scrolled, for as long as the pointer is on that.
pub fn scroll(c: &Scheme, id: &'static str, size: (f32, f32), strip: f32, content: impl Widget + 'static) -> Rectangle {
    rounded(c, id, size, 0.0, strip, content)
}

/// The same with round corners.
pub fn rounded(
    c: &Scheme,
    id: &'static str,
    (width, height): (f32, f32),
    radius: f32,
    strip: f32,
    content: impl Widget + 'static,
) -> Rectangle {
    let whole = height_of(&content);
    let last = (whole - height).max(0.0);

    let name = format!("scroll {id}");

    let held = place(id).held;

    // what the pointer is on in the end is only known in a frame after the last one that moved
    if place(id).stirred.is_some_and(|since| since.elapsed() < RESTS.0) {
        motion::once_more();
    }

    let offset = offset(id, last);

    // moved by its place and not by a shift: amane forgets the pointer on what was shifted
    let body = Rectangle::new().width(width).height(height).radius(radius).clip().padding(Padding { top: -offset, ..Default::default() }).child(content);

    let over = name.clone();

    let ground = Rectangle::new().width(width).height(height).name(&name).on_hover(move |inside| motion::set_over(&over, inside)).on_scroll(move |scroll: Scroll| {
        let (way, led) = way(scroll.y);

        change(id, |place| {
            place.to = (place.to.clamp(0.0, last) + way).clamp(0.0, last);
            place.led = led;
            place.stirred = Some(Instant::now());
        });
    });

    if last < 1.0 {
        return ground.child(body);
    }

    if strip <= 0.0 {
        const THICK: f32 = 4.0;

        let seen = glide(format!("{name} seen"), if motion::is_over(&name) { 1.0 } else { 0.0 }, QUICK);

        let track = height - 16.0;
        let (top, long) = handle(track, height, whole, offset);

        let line = Rectangle::new().width(THICK).height(long).radius(Full).fill(alpha(c.on_surface, 0.5 * seen));

        return ground.child(Stack::new(children![body, line.translate(width - THICK - 2.0, 8.0 + top)]));
    }

    let own = format!("{name} handle");

    let is_held = held.is_some_and(|(_, since)| since.elapsed() < GRIP);

    if is_held {
        motion::once_more();
    }

    let hot = glide(format!("{own} hot"), if is_held || motion::is_over(&own) { 1.0 } else { 0.0 }, QUICK);

    let thick = (strip * 0.4).round().clamp(4.0, 8.0);
    let thick = (thick + 4.0 * hot).min(strip);

    let track = height - strip * 2.0;
    let (top, long) = handle(track, height, whole, offset);

    let drawn = Rectangle::new()
        .width(thick)
        .height(long)
        .radius(Full)
        .fill(mix(mix(c.outline, c.primary, 0.7), c.primary, hot))
        .translate(0.0, top);

    let rail = Rectangle::new().width(thick).height(track).radius(Full).fill(c.surface_container_high).child(drawn);

    let over_bar = own.clone();

    let bar = Rectangle::new()
        .width(strip)
        .height(height)
        .align_child(Center, Center)
        .name(&own)
        .on_hover(move |inside| motion::set_over(&over_bar, inside))
        .on_drag(move |point| {
            change(id, |place| {
                let y = point.y - strip;

                let going_on = place.held.filter(|(_, since)| since.elapsed() < GRIP);

                // beside the handle it comes to the pointer, with its middle
                let grip = match going_on {
                    Some((grip, _)) => grip,
                    None if (top..top + long).contains(&y) => y - top,
                    None => long / 2.0,
                };

                place.led = going_on.is_some();
                place.held = Some((grip, Instant::now()));
                place.to = ((y - grip) / (track - long).max(1.0)).clamp(0.0, 1.0) * last;
            });
        })
        .on_click(move |_| change(id, |place| place.held = None))
        .child(rail);

    let bar = Rectangle::new().width(width).height(height).align_child(amane::End, Start).child(bar);

    ground.child(Stack::new(children![body, bar]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_is_told_from_a_touchpad() {
        assert_eq!(way(1.0), (STEP, false));
        assert_eq!(way(-2.0), (STEP * -2.0, false));
        assert_eq!(way(0.125), (STEP / 8.0, false));

        let (pixels, led) = way(7.3 / LINE);

        assert!(led && (pixels - 7.3).abs() < 0.001);
    }

    #[test]
    fn the_handle_goes_from_end_to_end() {
        assert_eq!(handle(400.0, 500.0, 1000.0, 0.0), (0.0, 200.0));
        assert_eq!(handle(400.0, 500.0, 1000.0, 500.0), (200.0, 200.0));

        // of a very long list it stays large enough to be taken
        let (top, long) = handle(400.0, 500.0, 100_000.0, 99_500.0);

        assert_eq!((top + long, long), (400.0, SHORTEST));
    }
}
