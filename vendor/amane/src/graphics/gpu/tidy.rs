use std::time::Duration;

use vello::wgpu::PollType;

use super::{Painter, shared};

/*
 * run between events: gives back textures that lie around unused, and says when
 * to come again; none when nothing is left to do, so an idle shell stays asleep
 */
pub fn tidy() -> Option<Duration> {
    let painter = shared::painter()?;

    painter.borrow_mut().tidy()
}

impl Painter {
    fn tidy(&mut self) -> Option<Duration> {
        if self.spare.is_empty() {
            return None;
        }

        let before = self.spare.len();

        let next = self.drop_spares();

        // a freed texture only goes once wgpu sees that the gpu is done with it
        if self.spare.len() < before {
            let _ = self.device.poll(PollType::Poll);
        }

        next
    }
}
