//! Whether niri shows its overview, and how far that has opened.
//!
//! niri only says when it begins to open or to close. How it goes on from there follows from its
//! settings, and is worked out here the way niri does it.

use std::time::{Duration, Instant};

use amane::Service;

use super::socket;
use super::windows::{Compositor, compositor};
use crate::services::held::shared;
use crate::shell::background::Backdrop;

use super::niri::{Motion, Rules};

/// What is drawn now is on screen with the next picture of niri, which is this much later.
const AHEAD: Duration = Duration::from_millis(10);

#[derive(Default)]
pub struct Overview {
    pub open: bool,
    turn: Option<Turn>,
}

/// On the way from one state to the other.
#[derive(Clone, Copy)]
struct Turn {
    since: Instant,
    from: f64,
    motion: Motion,
}

shared!(Overview);

impl Service for Overview {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        if compositor() != Compositor::Niri {
            return;
        }

        let mut first = true;

        for event in socket::niri_events() {
            if !event.starts_with("{\"OverviewOpenedOrClosed\"") {
                continue;
            }

            let now = Instant::now();
            let motion = Backdrop::read().rules().motion;

            let mut overview = Self::write();

            let from = overview.progress(now).0;

            overview.open = event.contains("true");

            // the first one only says how things are
            overview.turn = (!first).then_some(Turn { since: now, from, motion });

            first = false;
        }

        panic!("the compositor's event stream ended");
    }
}

impl Overview {
    /// Whether the windows are without the keyboard because of it, or have only just got that back.
    pub fn covers(&self) -> bool {
        const MOMENT: Duration = Duration::from_millis(400);

        let lately = !self.open && self.turn.is_some_and(|turn| turn.since.elapsed() < MOMENT);

        if lately {
            amane::request_frame();
        }

        self.open || lately
    }

    /// From 0 when it is closed to 1 when it is open, and whether it is still moving.
    fn progress(&self, now: Instant) -> (f64, bool) {
        let to = if self.open { 1.0 } else { 0.0 };

        self.turn.map_or((to, false), |turn| turn.motion.at(turn.from, to, now.saturating_duration_since(turn.since)))
    }

    /// How large the workspaces are drawn now. Asks for the next frame while that changes.
    pub fn zoom(&self, rules: &Rules) -> f32 {
        let (progress, moves) = self.progress(Instant::now() + AHEAD);

        if moves {
            amane::request_frame();
        }

        (1.0 - progress * (1.0 - rules.zoom)).max(0.0001) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_back_goes_on_from_where_it_was() {
        let now = Instant::now();
        let after = |milliseconds| now + Duration::from_millis(milliseconds);

        let motion = Motion::default();

        let mut overview = Overview { open: true, turn: Some(Turn { since: now, from: 0.0, motion }) };

        let (half, moves) = overview.progress(after(60));

        assert!(moves && half > 0.4 && half < 0.6);

        overview.turn = Some(Turn { since: after(60), from: half, motion });
        overview.open = false;

        assert_eq!(overview.progress(after(60)).0, half);
        assert_eq!(overview.progress(after(600)), (0.0, false));
    }
}
