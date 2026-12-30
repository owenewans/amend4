use std::time::Duration;

use crate::graphics;

use super::WaylandState;
use super::surface::OpenWindow;

// a window that is opened again soon does not have to get everything back first
const REST_AFTER: Duration = Duration::from_secs(20);

impl WaylandState {
    /*
     * what a hidden window took to draw it and textures nothing uses go back to the
     * gpu; says how long until there is more to do, none when nothing is left
     */
    pub fn tidy(&mut self) -> Option<Duration> {
        let rests = self.windows.iter_mut().filter_map(OpenWindow::rest);

        let next_rest = rests.min();

        [next_rest, graphics::tidy()].into_iter().flatten().min()
    }
}

impl OpenWindow {
    // how long until it is time to, none for a window that shows or rests already
    fn rest(&mut self) -> Option<Duration> {
        let hidden = self.hidden?;

        if self.width > 0 {
            self.hidden = None;

            return None;
        }

        let left = REST_AFTER.saturating_sub(hidden.elapsed());

        if !left.is_zero() {
            return Some(left);
        }

        self.hidden = None;

        self.gpu.rest();

        None
    }
}
