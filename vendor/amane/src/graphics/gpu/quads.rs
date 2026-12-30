mod batch;
mod clip;
mod draw;
mod pipeline;

use std::collections::HashMap;

use vello::wgpu::{
    BindGroup, BindGroupLayout, PipelineLayout, RenderPipeline, Sampler, ShaderModule,
    TextureFormat,
};

use super::atlas::Atlas;
use super::bounds::Bounds;

pub use clip::{Clip, Clips, NO_CLIP};

// how many numbers one quad takes: Quad in quads.wgsl has nine rows of four
const QUAD_SIZE: usize = 9 * 4;

// what kind of quad it is, as quads.wgsl tells them apart
const SHAPE: f32 = 0.0;
const LETTER: f32 = 1.0;
const PICTURE: f32 = 2.0;

// quads next to each other that read the same image, drawn in one go
struct Run {
    // where the image lives, none for quads that read no image
    picture: Option<usize>,

    first: u32,
    count: u32,
}

/*
 * rounded rectangles, borders, letters and images gathered as they come and
 * drawn in one pass; this is most of what a shell shows, and the gpu draws
 * it far faster as plain triangles than vello does as vector shapes
 */
pub struct Quads {
    module: ShaderModule,
    layout: PipelineLayout,

    /*
     * a pipeline only draws onto one kind of texture, and windows need not hold the
     * kind amane keeps; true is for the one that erases, and each is made when first used
     */
    pipelines: HashMap<(TextureFormat, bool), RenderPipeline>,

    inputs: BindGroupLayout,
    picture_inputs: BindGroupLayout,

    sampler: Sampler,

    atlas: Atlas,

    // images already on the gpu, keyed by where the loaded image lives
    pictures: HashMap<usize, BindGroup>,

    // what quads that read no image bind in the image's place
    blank: BindGroup,

    // every quad's numbers one after another, as quads.wgsl reads them
    waiting: Vec<f32>,
    runs: Vec<Run>,

    // around everything that waits
    covered: Option<Bounds>,
}

impl Quads {
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    // something that waits is where the bounds are, so what is drawn there next has to come after it
    pub fn meet(&self, bounds: Bounds) -> bool {
        if !self.covered.is_some_and(|covered| covered.meets(bounds)) {
            return false;
        }

        self.waiting
            .as_chunks::<QUAD_SIZE>()
            .0
            .iter()
            .any(|quad| shown(quad).is_some_and(|shown| shown.meets(bounds)))
    }
}

// where the quad shows, read back from its numbers: its own area and both clips
fn shown(quad: &[f32; QUAD_SIZE]) -> Option<Bounds> {
    let area = |first: usize| Bounds {
        left: quad[first],
        top: quad[first + 1],
        right: quad[first] + quad[first + 2],
        bottom: quad[first + 1] + quad[first + 3],
    };

    let shown = area(0)
        .common(area(batch::CLIP))?
        .common(area(batch::INNER_CLIP))?;

    // soft edges reach past the area
    Some(shown.grow(1.0))
}
