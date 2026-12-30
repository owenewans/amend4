//! Things that can be taken hold of and moved.
//!
//! Amane says when something is pressed and that the pointer moves, but not when it is let go
//! somewhere else. So the piece that is taken only says that it was, and the ground it lies on
//! follows the pointer and sees where it ends up.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use amane::{Button, Point, Rectangle};

use super::motion;

/// Moving less than this is still a click.
const SLOP: f32 = 6.0;

#[derive(Clone)]
struct Held {
    id: String,
    // not known until the pointer moves, when a window opened right under it
    from: Option<Point>,
    now: Point,
    speed: f32,
    seen: Instant,
    /// Set once it went further than a click would.
    moved: bool,
    /// Everywhere it has been, for what is drawn by hand.
    trail: Vec<Point>,
}

#[derive(Default)]
struct Hand {
    /// The ground the pointer is on, and where on it.
    pointer: Option<(String, Point)>,
    held: Option<Held>,
    /// The pointer left while holding something. The press goes on, but it no longer counts.
    lost: bool,
}

thread_local! {
    static HAND: RefCell<Hand> = RefCell::new(Hand::default());
    static THROWN: RefCell<HashMap<String, (f32, Instant)>> = RefCell::new(HashMap::new());
}

/// How something was let go.
pub enum Release {
    /// Pressed and let go in place. The name is empty for a click beside every piece.
    Click { button: Button, id: String, at: Point },
    Drop { id: String, from: Point, at: Point, speed: f32, trail: Vec<Point> },
}

/// A piece that can be taken. It has to lie on a [`ground`].
pub fn piece(rectangle: Rectangle, id: &str) -> Rectangle {
    let id = String::from(id);

    rectangle.on_drag(move |_| {
        motion::press(&id);

        HAND.with_borrow_mut(|hand| {
            if hand.lost || hand.held.is_some() {
                return;
            }

            let from = hand.pointer.as_ref().map(|(_, at)| *at);

            hand.held = Some(Held {
                id: id.clone(),
                from,
                now: from.unwrap_or_default(),
                speed: 0.0,
                seen: Instant::now(),
                moved: false,
                trail: from.into_iter().collect(),
            });
        });
    })
}

/// What pieces lie on. It has to be larger than all of them, and hears when one is let go. With a
/// name it is told that the pointer left also when it is gone itself, with its whole window.
pub fn ground(name: &str, rectangle: Rectangle, done: impl Fn(Release) + Clone + 'static) -> Rectangle {
    let left = done.clone();

    let (moved, crossing) = (String::from(name), String::from(name));

    rectangle
        .name(name)
        .on_move(move |point| follow(&moved, point))
        .on_hover(move |inside| crossed(&crossing, inside, &left))
        .on_click(move |button| {
            motion::release();

            let (held, at) = HAND.with_borrow_mut(|hand| {
                hand.lost = false;

                (hand.held.take(), hand.pointer.as_ref().map(|(_, at)| *at).unwrap_or_default())
            });

            match held {
                Some(held) => finish(held, button, &done),
                None => done(Release::Click { button, id: String::new(), at }),
            }
        })
}

/// The pointer came to the ground or left it, and what it held is let go there.
pub fn crossed(name: &str, inside: bool, done: impl Fn(Release)) {
    // it can be told late that it left, and be somewhere else by then
    if !inside && HAND.with_borrow(|hand| hand.pointer.as_ref().is_some_and(|(on, _)| on != name)) {
        return;
    }

    motion::set_hovered("", true);

    let held = HAND.with_borrow_mut(|hand| {
        hand.pointer = None;
        hand.lost = !inside && hand.held.is_some();

        if inside { None } else { hand.held.take() }
    });

    if let Some(held) = held {
        finish(held, Button::Left, &done);
    }
}

fn follow(name: &str, point: Point) {
    HAND.with_borrow_mut(|hand| {
        let before = hand.pointer.replace((String::from(name), point)).filter(|(on, _)| on == name).map(|(_, at)| at);

        let Some(held) = &mut hand.held else {
            return;
        };

        let from = *held.from.get_or_insert(point);

        held.moved |= (point.x - from.x).hypot(point.y - from.y) > SLOP;
        held.now = point;

        // a line drawn for minutes still ends somewhere
        if held.trail.len() < 8000 {
            held.trail.push(point);
        }

        // smoothed, as single events come at uneven times
        let time = held.seen.elapsed().as_secs_f32().max(0.004);
        let speed = (point.x - before.map_or(point.x, |before| before.x)) / time;

        held.speed = held.speed * 0.6 + speed * 0.4;
        held.seen = Instant::now();
    });
}

fn finish(held: Held, button: Button, done: &impl Fn(Release)) {
    if !held.moved {
        done(Release::Click { button, id: held.id, at: held.now });

        return;
    }

    // held still before letting go means putting down, not throwing
    let speed = if held.seen.elapsed() > Duration::from_millis(80) { 0.0 } else { held.speed };

    done(Release::Drop { id: held.id, from: held.from.unwrap_or_default(), at: held.now, speed, trail: held.trail });
}

/// Where the pointer is on this ground, while it is there.
pub fn pointer(name: &str) -> Option<Point> {
    HAND.with_borrow(|hand| hand.pointer.as_ref().filter(|(on, _)| on == name).map(|(_, at)| *at))
}

/// How far a piece has been moved from where it was taken, while it is held.
pub fn moved(id: &str) -> Option<(f32, f32)> {
    HAND.with_borrow(|hand| {
        let held = hand.held.as_ref().filter(|held| held.id == id && held.moved)?;
        let from = held.from?;

        Some((held.now.x - from.x, held.now.y - from.y))
    })
}

/// The piece being moved, where it was taken and where the pointer is now.
pub fn held() -> Option<(String, Point, Point)> {
    HAND.with_borrow(|hand| {
        let held = hand.held.as_ref().filter(|held| held.moved)?;

        Some((held.id.clone(), held.from?, held.now))
    })
}

/// Everywhere the held piece has been.
pub fn trail() -> Vec<Point> {
    HAND.with_borrow(|hand| hand.held.as_ref().map(|held| held.trail.clone()).unwrap_or_default())
}

/// How far the pointer has to pull before a card comes loose.
const LOOSE: f32 = 56.0;

/// How long a thrown card takes to leave.
const LEAVES: u64 = 180;

/// Where a card that can be thrown aside is right now. It sticks at first, then comes loose.
pub fn swiped(id: &str, width: f32) -> f32 {
    let name = format!("swipe {id}");

    let thrown = THROWN.with_borrow_mut(|thrown| {
        // the same card can come back later, as a notification that was replaced
        thrown.retain(|_, (_, since)| since.elapsed() < Duration::from_secs(2));

        thrown.get(id).map(|(side, _)| *side)
    });

    if let Some(side) = thrown {
        return motion::glide(name, side * (width + 40.0), LEAVES);
    }

    match moved(id) {
        Some((by, _)) if by.abs() < LOOSE => motion::glide(name, by * 0.4, 60),
        Some((by, _)) => motion::glide(name, by, 90),
        None => motion::spring(name, 0.0),
    }
}

/// Whether letting go like this throws a card away. If it does, `gone` runs once it has left.
pub fn threw(id: &str, by: f32, speed: f32, width: f32, gone: impl FnOnce() + Send + 'static) -> bool {
    let far = by.abs() > width * 0.35;
    let fast = speed.abs() > 700.0 && speed.signum() == by.signum() && by.abs() > 24.0;

    if !far && !fast {
        return false;
    }

    THROWN.with_borrow_mut(|thrown| thrown.insert(String::from(id), (by.signum(), Instant::now())));

    if motion::still() {
        gone();
    } else {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(LEAVES));

            gone();
        });
    }

    true
}
