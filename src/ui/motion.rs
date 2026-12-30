//! Values that move to where the view wants them.
//!
//! A view says what a value should be now; this remembers what it was and moves between the
//! two. It only ever runs on the thread that draws, so it lives in thread-local storage.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use amane::{Animation, Color, Easing, Service};

use crate::config::Pace;
use crate::services::held::shared;

pub const QUICK: u64 = 200;
pub const STEADY: u64 = 350;

/// How long the pointer rests on something before its label shows.
const PATIENCE: Duration = Duration::from_millis(450);

/// Cubic curves from the Material 3 Expressive motion scheme, as their two handles.
type Curve = [f32; 4];

/// Arrives softly, for colour, opacity and anything that must not overshoot.
const EFFECTS: Curve = [0.34, 0.8, 0.34, 1.0];

/// Runs a little past its end and comes back, for size, shape and place.
const SPATIAL: Curve = [0.42, 1.67, 0.21, 0.9];

/// The same with less of it and more time, for something large that goes a long way.
const LARGE: Curve = [0.38, 1.21, 0.22, 1.0];

#[derive(Clone, Copy)]
struct Move {
    /// Where it came from when it was new, if that was not where it went.
    start: Option<f32>,
    from: f32,
    to: f32,
    since: Instant,
    length: Duration,
    curve: Curve,
}

impl Move {
    fn part(&self) -> f32 {
        if self.length.is_zero() { 1.0 } else { (self.since.elapsed().as_secs_f32() / self.length.as_secs_f32()).min(1.0) }
    }

    /// Whether it would be the same if it was new. What has come in from somewhere would do that again.
    fn spare(&self) -> bool {
        self.start.is_none_or(|start| start == self.to)
    }

    fn value(&self) -> f32 {
        let part = self.part();

        if part >= 1.0 { self.to } else { self.from + (self.to - self.from) * along(self.curve, part) }
    }
}

/// How far a curve has come after this part of its time.
fn along([x1, y1, x2, y2]: Curve, part: f32) -> f32 {
    let at = |first: f32, second: f32, t: f32| {
        let rest = 1.0 - t;

        3.0 * rest * rest * t * first + 3.0 * rest * t * t * second + t * t * t
    };

    let (mut low, mut high) = (0.0, 1.0);

    for _ in 0..16 {
        let middle = (low + high) / 2.0;

        if at(x1, x2, middle) < part { low = middle } else { high = middle }
    }

    at(y1, y2, (low + high) / 2.0)
}

/// Values by their names. The names of rows that are long gone pile up here, and when there are many
/// the ones nobody has asked for in a while are let go of.
struct Known<T> {
    named: HashMap<String, (T, Instant)>,
    room: usize,
}

impl<T> Known<T> {
    const ROOM: usize = 2048;
    const WHILE: Duration = Duration::from_secs(20);

    fn new() -> Self {
        Self { named: HashMap::new(), room: Self::ROOM }
    }

    /// `spare` says which of them would come back as they are.
    fn at(&mut self, name: String, new: impl FnOnce() -> T, spare: impl Fn(&T) -> bool) -> &mut T {
        let now = Instant::now();

        if self.named.len() >= self.room {
            self.named.retain(|_, (value, asked)| now.duration_since(*asked) < Self::WHILE || !spare(value));

            // looking through them again and again would take longer than keeping them
            self.room = Self::ROOM.max(self.named.len() * 2);
        }

        let (value, asked) = self.named.entry(name).or_insert_with(|| (new(), now));

        *asked = now;

        value
    }
}

thread_local! {
    static VALUES: RefCell<Known<Move>> = RefCell::new(Known::new());
    static HOVERED: RefCell<(String, Option<Instant>)> = const { RefCell::new((String::new(), None)) };
    /// What the pointer is over, with everything around it.
    static OVER: RefCell<HashSet<String>> = RefCell::new(HashSet::new());

    static PRESSED: RefCell<String> = const { RefCell::new(String::new()) };
    static DRAGGED: RefCell<Option<(String, f32, Instant)>> = const { RefCell::new(None) };
    static STARTED: Instant = Instant::now();

    /// Colours that change, as what they were and what they become.
    static COLORS: RefCell<Known<(Color, Color)>> = RefCell::new(Known::new());

    /// What stood somewhere the last time, to tell when it is something else.
    static KEYS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

// shared, since the settings can change on any thread
static STILL: AtomicBool = AtomicBool::new(false);

/// How long everything takes, in percent of the usual.
static LENGTH: AtomicU32 = AtomicU32::new(100);

pub fn set_pace(pace: Pace) {
    let length = match pace {
        Pace::Slow => 170,
        Pace::Normal => 100,
        Pace::Fast => 60,
    };

    LENGTH.store(length, Ordering::Relaxed);
}

/// Turns movement off for people who asked for that.
pub fn set_still(still: bool) {
    STILL.store(still, Ordering::Relaxed);
}

pub fn still() -> bool {
    STILL.load(Ordering::Relaxed)
}

/// How far something new has come in since it took the place of something else, from 0 to 1.
pub fn fresh(id: &str, key: &str) -> f32 {
    let name = format!("fresh {id}");

    let changed = KEYS.with_borrow_mut(|keys| {
        if keys.get(id).is_some_and(|known| known == key) {
            return false;
        }

        keys.insert(String::from(id), String::from(key)).is_some()
    });

    if changed {
        put(&name, 0.0);
    }

    glide(name, 1.0, STEADY)
}

/// How much of something is there while it comes and goes. It grows from nothing when it is new.
pub fn present(id: &str, here: bool) -> f32 {
    travel(format!("present {id}"), Some(0.0), if here { 1.0 } else { 0.0 }, STEADY, EFFECTS)
}

/// The colour on its way to `target`. The first call starts at the target.
pub fn color(id: &str, target: Color) -> Color {
    let name = format!("color {id}");

    let part = |name: &str| glide(name, 1.0, QUICK);

    COLORS.with_borrow_mut(|colors| {
        let (from, to) = colors.at(String::from(id), || (target, target), |_| true);

        if *to != target {
            *from = between(*from, *to, part(&name));
            *to = target;

            put(&name, 0.0);
        }

        between(*from, *to, part(&name))
    })
}

/// A mix of two colours that may be see-through.
fn between(from: Color, to: Color, amount: f32) -> Color {
    let mix = |from: u8, to: u8| (f32::from(from) + (f32::from(to) - f32::from(from)) * amount.clamp(0.0, 1.0)).round() as u8;

    Color::rgba(
        mix(from.red(), to.red()),
        mix(from.green(), to.green()),
        mix(from.blue(), to.blue()),
        mix(from.alpha(), to.alpha()),
    )
}

/// The value on its way to `target`. The first call starts at the target.
pub fn glide(id: impl Into<String>, target: f32, milliseconds: u64) -> f32 {
    travel(id.into(), None, target, milliseconds, EFFECTS)
}

/// Like [`glide`], but something seen for the first time comes from `start`.
pub fn glide_from(id: impl Into<String>, start: f32, target: f32, milliseconds: u64) -> f32 {
    travel(id.into(), Some(start), target, milliseconds, EFFECTS)
}

/// Like [`glide`], but overshoots and settles, the way expressive shapes move.
pub fn spring(id: impl Into<String>, target: f32) -> f32 {
    travel(id.into(), None, target, STEADY, SPATIAL)
}

/// A level from 0 to 1 on its way to `target`, for a line that is `length` long when it is full.
/// Loads change all the time, but mostly by less than a pixel or two. Then a few steps are as
/// smooth as one with every frame of the screen.
pub fn level(id: impl Into<String>, target: f32, milliseconds: u64, length: f32) -> f32 {
    /// Finer than anybody can see, also on a screen with a high scale.
    const STEP: f32 = 0.1;

    if still() || milliseconds == 0 {
        return target;
    }

    let known = VALUES.with_borrow_mut(|values| {
        let time = Duration::from_millis(milliseconds * u64::from(LENGTH.load(Ordering::Relaxed)) / 100);

        let there = || Move { start: None, from: target, to: target, since: Instant::now(), length: time, curve: EFFECTS };

        let known = values.at(id.into(), there, Move::spare);

        if known.to != target {
            *known = Move { from: known.value(), to: target, since: Instant::now(), length: time, ..*known };
        }

        *known
    });

    let left = (target - known.value()).abs() * length;

    // the end of the curve is long, and nothing moves any more by then
    if known.part() >= 1.0 || left < STEP {
        return target;
    }

    let beats = known.length.as_secs_f32() / Beat::EVERY.as_secs_f32();

    if (known.to - known.from).abs() * length > beats {
        amane::request_frame();
    } else {
        Beat::ask();
    }

    known.value()
}

fn travel(id: String, start: Option<f32>, target: f32, milliseconds: u64, curve: Curve) -> f32 {
    if still() || milliseconds == 0 {
        return target;
    }

    VALUES.with_borrow_mut(|values| {
        let length = Duration::from_millis(milliseconds * u64::from(LENGTH.load(Ordering::Relaxed)) / 100);

        let new = || {
            let from = start.unwrap_or(target);

            Move { start, from, to: from, since: Instant::now(), length, curve }
        };

        let known = values.at(id, new, Move::spare);

        if known.to != target {
            *known = Move { from: known.value(), to: target, since: Instant::now(), length, curve, ..*known };
        }

        if known.part() < 1.0 {
            amane::request_frame();
        }

        known.value()
    })
}

/// Puts a value somewhere at once. What asks for it next moves on from there.
pub fn put(id: &str, value: f32) {
    VALUES.with_borrow_mut(|values| {
        let there = || Move { start: None, from: value, to: value, since: Instant::now(), length: Duration::ZERO, curve: EFFECTS };

        *values.at(String::from(id), there, Move::spare) = there();
    });
}

pub fn forget_all(start: &str) {
    VALUES.with_borrow_mut(|values| values.named.retain(|id, _| !id.starts_with(start)));
}

/// The same for everything with this somewhere in its name.
pub fn forget_with(part: &str) {
    VALUES.with_borrow_mut(|values| values.named.retain(|id, _| !id.contains(part)));
    COLORS.with_borrow_mut(|colors| colors.named.retain(|id, _| !id.contains(part)));
}

/// Seconds that go on for as long as this is read, for things that never rest. Stands still at
/// zero when movement is off or `moving` is false.
pub fn seconds(moving: bool) -> f32 {
    if still() || !moving {
        return 0.0;
    }

    Beat::ask();

    // wrapped before a float gets too coarse for smooth steps; every use repeats within this
    (STARTED.with(Instant::elapsed).as_secs_f64() % 3600.0) as f32
}

/// Has the window that is being drawn drawn again soon, also when movement is off.
pub fn once_more() {
    Beat::ask();
}

/// Ticks for what never rests. Those things move slowly, and drawing them as often as the screen
/// can show would cost several times as much for nothing anybody sees.
pub struct Beat;

/// When somebody last wanted a tick, in milliseconds since the start.
static ASKED: AtomicU64 = AtomicU64::new(0);
static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
static WAITING: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

shared!(Beat);

impl Service for Beat {
    fn new() -> Self {
        Self
    }

    fn listen() {
        loop {
            std::thread::sleep(Self::EVERY);

            let since = (BEGAN.elapsed().as_millis() as u64).saturating_sub(ASKED.load(Ordering::Relaxed));

            // sleeps for real when nothing on screen moves
            if since > 400 {
                let guard = WAITING.0.lock().unwrap_or_else(PoisonError::into_inner);

                drop(WAITING.1.wait_timeout(guard, Duration::from_secs(60)));

                continue;
            }

            drop(Self::write());
        }
    }
}

impl Beat {
    const EVERY: Duration = Duration::from_millis(33);

    fn ask() {
        drop(Self::read());

        ASKED.store(BEGAN.elapsed().as_millis() as u64, Ordering::Relaxed);

        WAITING.1.notify_all();
    }
}

/// Exact at both ends, since something is only out of sight at a true zero.
fn ends(curve: Curve, part: f32) -> f32 {
    if part <= 0.0 {
        0.0
    } else if part >= 1.0 {
        1.0
    } else {
        along(curve, part)
    }
}

/// How far something opened this long ago has come, for size and place.
pub fn spatial(part: f32) -> f32 {
    ends(SPATIAL, part)
}

/// The same for something large that goes a long way.
pub fn large(part: f32) -> f32 {
    ends(LARGE, part)
}

/// How long something usual takes with the settings there are, in milliseconds.
pub fn length(milliseconds: f32) -> f32 {
    if still() { 0.0 } else { milliseconds * LENGTH.load(Ordering::Relaxed) as f32 / 100.0 }
}

/// The same for a size that cannot go past its end. Once it is there it stays, or the end of the
/// curve, which comes back from the other side, would show as a twitch.
pub fn size(part: f32) -> f32 {
    if part >= 0.4 { 1.0 } else { spatial(part).min(1.0) }
}

/// The same for opacity.
pub fn effects(part: f32) -> f32 {
    ends(EFFECTS, part)
}

/// An animation for things that keep their own. It follows the settings like everything else.
pub fn animation(milliseconds: u64) -> Animation {
    let length = if still() { 0 } else { milliseconds * u64::from(LENGTH.load(Ordering::Relaxed)) / 100 };

    Animation::new(0.0).duration(Duration::from_millis(length)).easing(Easing::Linear)
}

/// How far the hover of this element has faded in, from 0 to 1.
pub fn hover(id: &str) -> f32 {
    let target = if is_hovered(id) { 1.0 } else { 0.0 };

    glide(format!("hover {id}"), target, QUICK)
}

/// What the pointer is on, empty when that is nothing in particular.
pub fn hovered() -> String {
    HOVERED.with_borrow(|(hovered, _)| hovered.clone())
}

pub fn is_hovered(id: &str) -> bool {
    HOVERED.with_borrow(|(hovered, _)| hovered == id)
}

/// For something with buttons in it, which take the hover from it while the pointer is on them.
pub fn set_over(id: &str, inside: bool) {
    OVER.with_borrow_mut(|over| if inside { over.insert(String::from(id)) } else { over.remove(id) });
}

pub fn is_over(id: &str) -> bool {
    OVER.with_borrow(|over| over.contains(id))
}

/// How far the label of a hovered element has faded in. It waits for the pointer to rest.
pub fn lingers(id: &str) -> f32 {
    let since = HOVERED.with_borrow(|(hovered, since)| if hovered == id { *since } else { None });

    let ready = since.is_some_and(|since| since.elapsed() >= PATIENCE);

    if since.is_some() && !ready {
        once_more();
    }

    glide(format!("linger {id}"), if ready { 1.0 } else { 0.0 }, QUICK)
}

// only one element is hovered at a time, so a leave that never arrives cannot leave two lit
pub fn set_hovered(id: &str, inside: bool) {
    PRESSED.with_borrow_mut(|pressed| {
        if pressed != id || !inside {
            pressed.clear();
        }
    });

    HOVERED.with_borrow_mut(|(hovered, since)| {
        if inside {
            if hovered != id {
                *since = Some(Instant::now());
            }

            *hovered = String::from(id);
        } else if hovered == id {
            hovered.clear();
        }
    });
}

/// Marks an element as held down. Ends with [`release`] or when the pointer leaves it.
pub fn press(id: &str) {
    if is_hovered(id) {
        PRESSED.with_borrow_mut(|pressed| *pressed = String::from(id));
    }
}

pub fn release() {
    PRESSED.with_borrow_mut(String::clear);

    // a click answers the question a label would have
    HOVERED.with_borrow_mut(|(_, since)| *since = None);
}

/// How far an element is pressed in, from 0 to 1, springing back past zero.
pub fn pressed(id: &str) -> f32 {
    let held = PRESSED.with_borrow(|pressed| pressed == id);

    spring(format!("press {id}"), if held { 1.0 } else { 0.0 })
}

/// Remembers where a slider was dragged to, until the system confirms the new value.
pub fn set_dragged(id: &str, value: f32) {
    DRAGGED.set(Some((String::from(id), value, Instant::now())));
}

/// The value that was asked for is there already.
pub fn let_go() {
    DRAGGED.set(None);
}

pub fn dragged(id: &str) -> Option<f32> {
    DRAGGED.with_borrow(|dragged| {
        let (name, value, at) = dragged.as_ref()?;

        (name == id && at.elapsed() < Duration::from_millis(1200)).then_some(*value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_and_end_where_they_should() {
        for curve in [EFFECTS, SPATIAL, LARGE] {
            assert!(along(curve, 0.0).abs() < 0.01);
            assert!((along(curve, 1.0) - 1.0).abs() < 0.01);
        }

        assert_eq!((effects(0.0), effects(1.0)), (0.0, 1.0));
        assert_eq!((spatial(0.0), spatial(1.0)), (0.0, 1.0));
    }

    #[test]
    fn only_the_spatial_curve_overshoots() {
        let highest = |curve| (0..=100).map(|step| along(curve, step as f32 / 100.0)).fold(0.0, f32::max);

        assert!(highest(SPATIAL) > 1.03);
        assert!(highest(EFFECTS) <= 1.001);
    }

    #[test]
    fn what_is_still_asked_for_is_kept_when_there_are_many() {
        let mut known = Known::new();

        let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();

        known.at(String::from("moving"), || 1, |_| true);
        known.at(String::from("come in"), || 3, |_| true);

        for index in 0..Known::<i32>::ROOM {
            known.at(format!("row {index}"), || 2, |_| true);
        }

        // the first time all of them are new, and there is more room for them
        assert_eq!((known.named.len(), known.named["moving"].0), (Known::<i32>::ROOM + 2, 1));
        assert!(known.room > Known::<i32>::ROOM);

        for (name, (_, asked)) in &mut known.named {
            if name != "moving" {
                *asked = long_ago;
            }
        }

        known.room = 0;

        // one of them would not come back as it is
        known.at(String::from("new"), || 2, |value| *value != 3);

        let mut left: Vec<&str> = known.named.keys().map(String::as_str).collect();

        left.sort_unstable();

        assert_eq!(left, ["come in", "moving", "new"]);
    }

    #[test]
    fn a_size_only_grows() {
        let sizes: Vec<f32> = (0..=100).map(|part| size(part as f32 / 100.0)).collect();

        assert!(sizes.windows(2).all(|two| two[0] <= two[1]));
        assert_eq!((sizes[0], sizes[100]), (0.0, 1.0));
    }
}
