use vello::wgpu::{Device, Queue, Texture};

use swash::FontRef;

use crate::graphics::gpu::atlas::{Found, Letter};
use crate::graphics::gpu::bounds::Bounds;
use crate::graphics::image::Picture;
use crate::graphics::{Area, Color, Corners};

use super::clip::NO_CLIP;
use super::pipeline::picture_group;
use super::{Clip, Clips, LETTER, PICTURE, QUAD_SIZE, Quads, Run, SHAPE};

// where the numbers of the two clips start in a quad's rows
pub const CLIP: usize = 4;
pub const INNER_CLIP: usize = 5 * 4;

impl Quads {
    // area and radius in canvas pixels
    pub fn rectangle(&mut self, area: Area, radius: Corners, color: Color, clips: Clips) {
        self.push(
            area,
            (radius, 0.0),
            rgba(color),
            clips,
            SHAPE,
            [0.0; 4],
            None,
        );
    }

    pub(super) fn mask(&mut self, shape: Clip, strength: f32) {
        self.push(
            shape.area,
            (shape.radius, 0.0),
            [1.0, 1.0, 1.0, strength],
            Clips::default(),
            SHAPE,
            [0.0; 4],
            None,
        );
    }

    pub fn border(
        &mut self,
        area: Area,
        radius: Corners,
        thickness: f32,
        color: Color,
        clips: Clips,
    ) {
        self.push(
            area,
            (radius, thickness),
            rgba(color),
            clips,
            SHAPE,
            [0.0; 4],
            None,
        );
    }

    // the letter's place in the atlas, which is made there the first time
    pub fn find(&mut self, queue: &Queue, font: FontRef<'static>, id: u16, size: f32) -> Found {
        self.atlas.letter(queue, font, id, size)
    }

    // everything that reads the atlas has to be on its way to the gpu before
    pub fn empty_atlas(&mut self) {
        self.atlas.empty();
    }

    // x and y are where the letter's baseline starts, on a whole pixel
    pub fn letter(&mut self, letter: Letter, color: Color, x: f32, y: f32, clips: Clips) {
        let texels = [
            letter.x as f32,
            letter.y as f32,
            (letter.x + letter.width) as f32,
            (letter.y + letter.height) as f32,
        ];

        self.push(
            letter.area(x, y),
            (Corners::default(), 0.0),
            rgba(color),
            clips,
            LETTER,
            texels,
            None,
        );
    }

    pub fn forget(&mut self, picture: usize) {
        self.pictures.remove(&picture);
    }

    pub fn holds(&self, image: &Picture) -> bool {
        self.pictures.contains_key(&image.key())
    }

    // binds an image's texture, for as long as it is not forgotten
    pub fn hold(&mut self, device: &Device, image: &Picture, texture: &Texture) {
        let group = picture_group(device, &self.picture_inputs, texture, &self.sampler);

        self.pictures.insert(image.key(), group);
    }

    // the whole image stretched over area, which the clip usually trims
    pub fn picture(&mut self, image: &Picture, area: Area, clips: Clips) {
        let key = image.key();

        // a flipped image has a side below zero, and is read from its other end
        let side = |start: f32, long: f32| match long < 0.0 {
            true => (start + long, -long, 1.0, 0.0),
            false => (start, long, 0.0, 1.0),
        };

        let (x, width, left, right) = side(area.x, area.width);
        let (y, height, top, bottom) = side(area.y, area.height);

        let area = Area::new(x, y, width, height);
        let corners = [left, top, right, bottom];

        self.push(
            area,
            (Corners::default(), 0.0),
            [1.0; 4],
            clips,
            PICTURE,
            corners,
            Some(key),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        area: Area,
        (radius, thickness): (Corners, f32),
        color: [f32; 4],
        clips: Clips,
        kind: f32,
        source: [f32; 4],
        picture: Option<usize>,
    ) {
        let outer = clips.outer.unwrap_or(NO_CLIP);
        let inner = clips.inner.unwrap_or(NO_CLIP);

        let index = (self.waiting.len() / QUAD_SIZE) as u32;

        // the fields of Quad in quads.wgsl, in the same order
        let area_row = [area.x, area.y, area.width, area.height];
        let clip_row = [
            outer.area.x,
            outer.area.y,
            outer.area.width,
            outer.area.height,
        ];
        let color_row = color;
        let shape_row = [thickness, 0.0, 0.0, kind];
        let source_row = source;
        let inner_clip_row = [
            inner.area.x,
            inner.area.y,
            inner.area.width,
            inner.area.height,
        ];
        let radius_row = radius.to_array();
        let clip_radius_row = outer.radius.to_array();
        let inner_radius_row = inner.radius.to_array();

        let rows = [
            area_row,
            clip_row,
            color_row,
            shape_row,
            source_row,
            inner_clip_row,
            radius_row,
            clip_radius_row,
            inner_radius_row,
        ];

        self.waiting.extend_from_slice(rows.as_flattened());

        let around = Bounds::area(area).grow(1.0);

        self.covered = Some(match self.covered {
            Some(covered) => covered.union(around),
            None => around,
        });

        // a quad reading the same image as the one before joins its run
        if let Some(run) = self.runs.last_mut()
            && run.picture == picture
        {
            run.count += 1;

            return;
        }

        self.runs.push(Run {
            picture,
            first: index,
            count: 1,
        });
    }
}

fn rgba(color: Color) -> [f32; 4] {
    [color.r, color.g, color.b, color.a].map(|channel| f32::from(channel) / 255.0)
}
