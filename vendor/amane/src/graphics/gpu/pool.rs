use std::time::{Duration, Instant};

use vello::wgpu::{Texture, TextureUsages};

use super::bounds::Region;
use super::canvas::Canvas;
use super::{Painter, texture};

// long enough to be there for the next frame of whatever moves, and gone soon after it stops
pub(super) const KEPT: Duration = Duration::from_secs(3);

// a side is rounded up to this, so a shape that grows a little fits where it was before
const STEP: u32 = 64;

// a texture up to this much bigger than asked for is taken, in pixels
const ROOM: u64 = 512 * 512;

// a finished texture, and when it was given back
pub(super) struct Spare {
    texture: Texture,
    since: Instant,
}

/*
 * textures for a part of a window are needed several times a frame, so
 * finished ones are kept for a while and handed out again instead of allocated
 */
impl Painter {
    pub(super) fn take_canvas(&mut self, region: Region) -> Canvas {
        let texture = self.take(region, texture::CANVAS);

        Canvas::new(texture, region)
    }

    // vello overwrites every pixel of the part it is asked for, so no clearing needed
    pub(super) fn take_scratch(&mut self, region: Region) -> Texture {
        self.take(region, texture::SCRATCH)
    }

    pub(super) fn give_back(&mut self, texture: Texture) {
        self.spare.push(Spare {
            texture,
            since: Instant::now(),
        });
    }

    // the smallest spare one that is big enough, or a new one
    fn take(&mut self, region: Region, usage: TextureUsages) -> Texture {
        let width = region.width.next_multiple_of(STEP);
        let height = region.height.next_multiple_of(STEP);

        let pixels = |width: u32, height: u32| u64::from(width) * u64::from(height);

        let most = pixels(width, height) + ROOM;

        let fitting = self
            .spare
            .iter()
            .enumerate()
            .filter(|(_, spare)| {
                let texture = &spare.texture;

                texture.usage() == usage && texture.width() >= width && texture.height() >= height
            })
            .map(|(index, spare)| (pixels(spare.texture.width(), spare.texture.height()), index))
            .min();

        match fitting {
            Some((size, index)) if size <= most => self.spare.swap_remove(index).texture,

            _ => texture::create(&self.device, width, height, usage),
        }
    }

    // frees what nothing asked for lately, and says how long until there is more to free
    pub(super) fn drop_spares(&mut self) -> Option<Duration> {
        self.spare.retain(|spare| spare.since.elapsed() < KEPT);

        self.spare
            .iter()
            .map(|spare| KEPT.saturating_sub(spare.since.elapsed()))
            .min()
    }
}
