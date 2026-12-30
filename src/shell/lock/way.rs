//! Where the lock screen is between itself and the desktop, and the shape that opens onto that.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use amane::{Rectangle, window_size};

use crate::config::LockMove;
use crate::services::locking::{self, OPENS, closes, movement, slept, takes};
use crate::theme::Scheme;
use crate::ui::shapes::Form;
use crate::ui::motion;

use super::front;

/// How far everything is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stance {
    /// How far the lock itself has opened, from 0 to 1.
    pub ready: f32,
    /// How far the way to the desktop is open after that, evenly.
    pub open: f32,
}

impl Stance {
    pub const RESTS: Self = Self { ready: 0.0, open: 0.0 };

    /// The lock is open, and nothing else has moved yet.
    pub const OPENED: Self = Self { ready: 1.0, open: 0.0 };

    /// This many milliseconds after the right password, on the lock screen.
    pub fn opens(time: f32) -> Self {
        Self { ready: part(time, OPENS), open: 0.0 }
    }

    /// The same where the desktop is, which is all there is in the end.
    pub fn leaves(time: f32, movement: LockMove) -> Option<Self> {
        let open = part(time - motion::length(OPENS), takes(movement));

        (open < 1.0).then_some(Self { ready: part(time, OPENS), open })
    }

    /// This many milliseconds after it was asked for: the same way back, without the end of it that is
    /// off the screen, or it would seem as if nothing had happened yet.
    pub fn comes(time: f32, movement: LockMove) -> Self {
        const SEEN: f32 = 0.9;

        let long = closes(movement);

        Self { ready: 1.0 - part(time - motion::length(long), OPENS), open: SEEN * (1.0 - part(time, long)) }
    }
}

/// How much of a time has passed that is this long at the usual pace.
fn part(time: f32, length: f32) -> f32 {
    let length = motion::length(length);

    if length <= 0.0 { if time >= 0.0 { 1.0 } else { 0.0 } } else { (time / length).clamp(0.0, 1.0) }
}

/// Slow at both ends.
pub fn ease(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);

    if part < 0.5 { 4.0 * part * part * part } else { 1.0 - (2.0 - 2.0 * part).powi(3) / 2.0 }
}

/// Whether the shape under the lock is what opens.
pub fn blooms() -> bool {
    movement() == LockMove::Bloom && locking::bloom().is_some()
}

/// Something that goes on for a while, counted by the frames that were drawn of it. The first of them
/// take the longest, and by the clock half of the way would be over before anything is seen.
struct Reel {
    of: Instant,
    began: Instant,
    seen: Instant,
    drawn: u32,
    gone: f32,
    /// How long the machine had slept by then.
    slept: f64,
}

thread_local! {
    static REELS: RefCell<HashMap<String, Reel>> = RefCell::default();
}

/// Milliseconds since `of` was first drawn. Asks for more frames until it has gone on for `length`.
pub fn gone(name: &str, of: Instant, length: f32) -> f32 {
    // the most a frame counts for, and the one after the first, which took long for sure
    const SLOW: f32 = 40.0;
    const FIRST: f32 = 16.0;

    let length = motion::length(length);

    REELS.with_borrow_mut(|reels| {
        let now = Instant::now();

        let new = || Reel { of, began: now, seen: now, drawn: 0, gone: 0.0, slept: slept() };

        let reel = reels.entry(String::from(name)).or_insert_with(new);

        if reel.of != of {
            *reel = new();
        }

        // a window has the size of one pixel until the compositor has heard of it
        if window_size().1 > 1.0 {
            let passed = now.duration_since(reel.seen).as_secs_f32() * 1000.0;

            reel.gone += match reel.drawn {
                0 => 0.0,
                1 => passed.min(FIRST),
                _ => passed.min(SLOW),
            };

            if reel.drawn < 2 {
                reel.began = now;
            }

            // where every frame is slow it still takes no more than a third longer
            reel.gone = reel.gone.max(now.duration_since(reel.began).as_secs_f32() * 750.0);

            reel.drawn += 1;

            // nobody should see the desktop when a machine wakes up that fell asleep on the way
            if reel.gone < length && slept() - reel.slept > 0.5 {
                reel.gone = length;
            }
        }

        reel.seen = now;

        if reel.gone < length {
            amane::request_frame();
        }

        reel.gone.min(length)
    })
}

/// Runs something the first time it comes by with this `of`.
pub fn once(name: &str, of: Instant, act: impl FnOnce()) {
    let new = REELS.with_borrow_mut(|reels| {
        if reels.get(name).is_some_and(|reel| reel.of == of) {
            return false;
        }

        reels.insert(String::from(name), Reel { of, began: of, seen: of, drawn: 0, gone: 0.0, slept: 0.0 });

        true
    });

    if new {
        act();
    }
}

/// The shape under the lock grows over the whole screen, a second one ahead of it, and in the middle of
/// them the desktop comes through: what is drawn first, and the hole.
pub fn bloom(c: &Scheme, form: Form, (x, y): (f32, f32), turn: f32, (width, height): (f32, f32), open: f32) -> [Rectangle; 2] {
    /// When each of them sets out and arrives, as parts of the whole time: the ring ahead, the one the
    /// lock lies on, and the hole.
    const AHEAD: (f32, f32) = (0.0, 0.8);
    const RING: (f32, f32) = (0.04, 0.9);
    const HOLE: (f32, f32) = (0.16, 1.0);

    /// How far they turn on the way, in degrees.
    const TURNS: f32 = 70.0;

    // without it nothing blooms
    let shader = locking::bloom().unwrap_or_default();

    let small = front::OPEN / 2.0;

    // to the corner that is the furthest away, where the shape itself is the narrowest
    let whole = x.max(width - x).hypot(y.max(height - y)) / form.least() + 4.0;

    let along = |(from, to): (f32, f32)| ((open - from) / (to - from)).clamp(0.0, 1.0);

    // it gets faster for longer than it slows down, since most of the end is off the screen
    let grown = |span| {
        let part = along(span);

        1.0 - (1.0 - part.powf(1.7)).powf(2.2)
    };

    let radius = |span, start: f32| start + (whole - start) * grown(span);

    let ring = |span, by: f32| [radius(span, small), (turn + TURNS * by * grown(span)).to_radians(), 0.0, 0.0];

    let color = |color: amane::Color| [color.red(), color.green(), color.blue(), 255].map(|part| f32::from(part) / 255.0);

    let hole = if along(HOLE) > 0.0 { radius(HOLE, 0.0) } else { 0.0 };

    let (kind, count) = form.code();

    let values = |mask: f32| {
        vec![
            [x, y, kind, count],
            [hole, (turn + TURNS * 0.6 * grown(HOLE)).to_radians(), mask, 0.0],
            ring(AHEAD, -1.0),
            color(c.tertiary),
            ring(RING, 1.0),
            color(c.primary),
        ]
    };

    let screen = || Rectangle::new().width(width).height(height).shader(&shader);

    [screen().shader_values(values(0.0)), screen().shader_values(values(1.0)).shader_erases()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_the_way_it_goes() {
        let whole = takes(LockMove::Bloom) + OPENS;

        assert!(Stance::comes(0.0, LockMove::Bloom).open > 0.8);
        assert_eq!(Stance::comes(closes(LockMove::Bloom), LockMove::Bloom), Stance::OPENED);
        assert_eq!(Stance::comes(closes(LockMove::Bloom) + OPENS, LockMove::Bloom), Stance::RESTS);

        assert_eq!(Stance::opens(0.0), Stance::RESTS);
        assert_eq!(Stance::opens(OPENS), Stance::OPENED);

        // the window over the desktop takes over where the lock ends
        assert_eq!(Stance::leaves(OPENS, LockMove::Bloom), Some(Stance::OPENED));
        assert_eq!(Stance::leaves(whole, LockMove::Bloom), None);
    }

    #[test]
    fn without_movement_it_is_there_at_once() {
        assert_eq!(Stance::comes(0.0, LockMove::None).open, 0.0);
        assert_eq!(Stance::leaves(OPENS, LockMove::None), None);
    }

    #[test]
    fn it_only_goes_on() {
        let steps: Vec<f32> = (0..=50).map(|step| ease(step as f32 / 50.0)).collect();

        assert!(steps.windows(2).all(|two| two[0] < two[1]));
        assert_eq!((steps[0], steps[50]), (0.0, 1.0));
    }
}
