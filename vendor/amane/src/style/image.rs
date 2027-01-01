use std::path::{Path, PathBuf};

use crate::graphics::image::Kept;
use crate::graphics::{Area, image};

pub struct Image {
    pub(crate) path: PathBuf,
    pub(crate) fit: Fit,

    // the size it is shrunk to cover when decoded, none keeps every pixel
    pub(crate) thumbnail: Option<(u32, u32)>,

    // how far the decoded copy is blurred, in its own pixels
    pub(crate) blur: u32,

    // whether left and right, or top and bottom, change places
    pub(crate) flipped: (bool, bool),

    // drawn at exactly the pixels it takes on the screen
    pub(crate) sharp: bool,

    // shown until this one is ready
    pub(crate) before: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    // fills the rectangle exactly, bending the image's shape to match
    Stretch,

    // fills the whole rectangle, cutting off what spills past the edges
    Cover,

    // shows the whole image, leaving the rest of the rectangle uncovered
    Contain,
}

impl Image {
    pub fn cover(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            fit: Fit::Cover,
            thumbnail: None,
            blur: 0,
            flipped: (false, false),
            sharp: false,
            before: None,
        }
    }

    pub fn contain(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            fit: Fit::Contain,
            thumbnail: None,
            blur: 0,
            flipped: (false, false),
            sharp: false,
            before: None,
        }
    }

    pub fn stretch(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            fit: Fit::Stretch,
            thumbnail: None,
            blur: 0,
            flipped: (false, false),
            sharp: false,
            before: None,
        }
    }

    /*
     * keeps a small copy big enough to cover width by height, for pictures
     * shown far smaller than their file, like a list of wallpapers
     */
    pub fn thumbnail(mut self, width: u32, height: u32) -> Self {
        self.thumbnail = Some((width, height));

        self
    }

    /*
     * blurs the decoded copy once, radius counted in its own pixels; with a
     * small thumbnail stretched far bigger, like a blurred backdrop, it
     * looks smooth instead of blocky and costs nothing per frame
     */
    pub fn blurred(mut self, radius: u32) -> Self {
        self.blur = radius;

        self
    }

    // for icons: a copy is made for the very size it has on the screen
    pub fn sharp(mut self) -> Self {
        self.sharp = true;

        self
    }

    // the picture that was here before, which stays until this one is ready
    pub fn after(mut self, before: Option<PathBuf>) -> Self {
        self.before = before;

        self
    }

    // a reflection, for a picture that goes on past its edges
    pub fn flipped(mut self, across: bool, down: bool) -> Self {
        self.flipped = (across, down);

        self
    }

    /*
     * starts decoding the file if nothing asked for it yet, and says whether
     * it is ready to draw; a file that can't be read never becomes ready
     */
    pub fn loaded(path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();

        image::load(path, Kept::Whole, 0).is_some()
    }
}

impl Fit {
    pub fn place(self, area: Area, image_width: f32, image_height: f32) -> Area {
        let horizontal_scale = area.width / image_width;
        let vertical_scale = area.height / image_height;

        let scale = match self {
            Fit::Stretch => return area,
            Fit::Cover => f32::max(horizontal_scale, vertical_scale),
            Fit::Contain => f32::min(horizontal_scale, vertical_scale),
        };

        let width = image_width * scale;
        let height = image_height * scale;

        let x = area.x + (area.width - width) / 2.0;
        let y = area.y + (area.height - height) / 2.0;

        Area::new(x, y, width, height)
    }
}
