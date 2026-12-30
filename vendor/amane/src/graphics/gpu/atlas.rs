use std::collections::HashMap;

use swash::FontRef;
use vello::wgpu::{
    Device, Extent3d, Origin3d, Queue, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
};

use crate::graphics::{Area, letter};

use super::texture;

// the letters of every window are in it, at one byte a pixel
const SIZE: u32 = 2048;

// a gap between letters, so none reads a neighbour's pixels
const PADDING: u32 = 1;

// where one letter's pixels are in the atlas, and where they sit from the pen on the baseline
#[derive(Clone, Copy)]
pub struct Letter {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub left: f32,
    pub top: f32,
}

impl Letter {
    // where it is drawn with the pen at x and y
    pub fn area(&self, x: f32, y: f32) -> Area {
        Area::new(
            x + self.left,
            y + self.top,
            self.width as f32,
            self.height as f32,
        )
    }
}

// what came of looking for a letter
pub enum Found {
    // in the atlas, ready to draw
    Ready(Letter),

    // no pixels, like a space
    Blank,

    // the atlas has no room for it before it is emptied; only the measures are right
    Full(Letter),
}

// the font, the letter and its size in pixels
type Key = (u64, u16, u32);

/*
 * every letter drawn so far, in one texture of coverage values; letters fill
 * it in rows, and whoever draws empties a full atlas, once the letters that
 * wait to be drawn have read their pixels
 */
pub struct Atlas {
    texture: Texture,
    view: TextureView,

    letters: HashMap<Key, Option<Letter>>,

    // the row being filled: its top, how far along it is and its tallest letter
    row_top: u32,
    row_x: u32,
    row_height: u32,
}

impl Atlas {
    pub fn new(device: &Device) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });

        Self {
            view: texture::view(&texture),
            texture,
            letters: HashMap::new(),
            row_top: 0,
            row_x: 0,
            row_height: 0,
        }
    }

    pub fn view(&self) -> &TextureView {
        &self.view
    }

    // everything that reads the old pixels has to be on its way to the gpu
    pub fn empty(&mut self) {
        self.letters.clear();

        self.row_top = 0;
        self.row_x = 0;
        self.row_height = 0;
    }

    pub fn letter(&mut self, queue: &Queue, font: FontRef<'static>, id: u16, size: f32) -> Found {
        let key = (font.key.value(), id, size.to_bits());

        if let Some(letter) = self.letters.get(&key) {
            return match letter {
                Some(letter) => Found::Ready(*letter),
                None => Found::Blank,
            };
        }

        let Some(pixels) = letter::rasterize(font, id, size) else {
            self.letters.insert(key, None);

            return Found::Blank;
        };

        let width = pixels.width;
        let height = pixels.height;

        // too big for the atlas at all, kept so it isn't turned into pixels every frame
        if width + PADDING > SIZE || height + PADDING > SIZE {
            self.letters.insert(key, None);

            return Found::Blank;
        }

        let mut letter = Letter {
            x: 0,
            y: 0,
            width,
            height,
            left: pixels.left,
            top: pixels.top,
        };

        // not kept, so it gets placed once the atlas is emptied
        let Some((x, y)) = self.place(width, height) else {
            return Found::Full(letter);
        };

        letter.x = x;
        letter.y = y;

        let target = TexelCopyTextureInfo {
            texture: &self.texture,
            mip_level: 0,
            origin: Origin3d { x, y, z: 0 },
            aspect: TextureAspect::All,
        };

        let layout = TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width),
            rows_per_image: Some(height),
        };

        let extent = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        queue.write_texture(target, &pixels.coverage, layout, extent);

        self.letters.insert(key, Some(letter));

        Found::Ready(letter)
    }

    // the next free spot in the rows, none once the atlas is full
    fn place(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if self.row_x + width + PADDING > SIZE {
            self.row_top += self.row_height + PADDING;
            self.row_x = 0;
            self.row_height = 0;
        }

        if self.row_top + height + PADDING > SIZE {
            return None;
        }

        let spot = (self.row_x, self.row_top);

        self.row_x += width + PADDING;
        self.row_height = self.row_height.max(height);

        Some(spot)
    }
}
