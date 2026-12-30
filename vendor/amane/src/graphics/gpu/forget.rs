use std::sync::Arc;

use crate::graphics::image::{self, Picture};

use super::Painter;

// an image on screen, and how many windows it is in
pub(super) struct Shown {
    image: Arc<Picture>,
    windows: usize,
}

/*
 * a window draws everything it shows every frame, so an image it
 * didn't draw this frame is gone from it, like an old wallpaper
 */
impl Painter {
    pub(super) fn note_shown(&mut self, image: &Arc<Picture>) {
        let key = image.key();

        self.own.drawn.insert(key);

        if !self.own.shown.insert(key) {
            return;
        }

        self.shown
            .entry(key)
            .or_insert_with(|| Shown {
                image: Arc::clone(image),
                windows: 0,
            })
            .windows += 1;
    }

    pub(super) fn forget_unshown(&mut self) {
        let drawn = std::mem::take(&mut self.own.drawn);

        let unshown: Vec<usize> = self.own.shown.difference(&drawn).copied().collect();

        for key in unshown {
            self.own.shown.remove(&key);

            self.forget(key);
        }

        // emptied but not freed, the next frame fills it again
        self.own.drawn = drawn;

        self.own.drawn.clear();
    }

    // one window less shows it, and after the last one nothing of it stays here
    fn forget(&mut self, key: usize) {
        let Some(shown) = self.shown.get_mut(&key) else {
            return;
        };

        shown.windows -= 1;

        if shown.windows > 0 {
            return;
        }

        let Some(shown) = self.shown.remove(&key) else {
            return;
        };

        if let Some(image) = self.images.remove(&key) {
            self.vello().unregister_texture(image);
        }

        self.quads.forget(key);

        image::leave(&shown.image);
    }
}
