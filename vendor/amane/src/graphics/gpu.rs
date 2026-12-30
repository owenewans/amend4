mod atlas;
mod blur;
mod bounds;
mod canvas;
mod clip;
mod convert;
mod cut;
mod dispatch;
mod encoder;
mod flush;
mod forget;
mod glyph;
mod gradient;
mod group;
mod image;
mod paint;
mod painted;
mod pass;
mod picture;
mod pool;
mod present;
mod quads;
mod shade;
mod shader;
mod shadow;
mod shape;
mod shared;
mod target;
mod texture;
mod tidy;
mod wait;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;

use vello::Scene;
use vello::peniko::ImageData;
use vello::wgpu::{CommandEncoder, Device, Queue, Surface, SurfaceConfiguration, TextureFormat};

use crate::graphics::renderer::Command;

use pass::Pass;
use shader::Shader;
use shared::Shared;

pub use picture::send;
pub use present::Drawn;
pub use tidy::tidy;

// Outlives the backend so cached GPU resources are released after every window.
pub(crate) struct Session;

impl Drop for Session {
    fn drop(&mut self) {
        super::image::clear();

        shared::clear();
    }
}

/*
 * the only part of amane that knows how drawing is done,
 * vello draws the shapes and wgpu runs everything else on the gpu
 */
pub struct Gpu {
    surface: Surface<'static>,
    config: SurfaceConfiguration,

    // what every window draws with, see shared.rs
    painter: Rc<RefCell<Painter>>,

    // what the painter keeps for this window alone, lent to it for each frame
    own: Own,

    // what the window shows now, none while it is hidden
    showing: Option<Vec<Command>>,
}

/*
 * everything drawing takes, once for all windows: they draw one after another on
 * the same thread, and most of them show the same letters and use the same shaders
 */
pub struct Painter {
    device: Device,
    queue: Queue,

    // none until something is drawn as a vector shape, see `start_vello`
    vello: Option<vello::Renderer>,

    // kept empty, so its memory is used again
    scene: Scene,

    // images vello has drawn, keyed by where the loaded image lives
    images: HashMap<usize, ImageData>,

    // letters vello has drawn as pictures, none for letters without pixels like a space
    glyphs: HashMap<glyph::GlyphKey, Option<glyph::Glyph>>,

    // vello dropped its image atlas, and still counts the images in it as uploaded
    atlas_dropped: bool,

    quads: quads::Quads,

    // how many windows show each image
    shown: HashMap<usize, forget::Shown>,

    // custom shaders, compiled once for the kind of texture they are drawn onto, and to draw or to erase
    shaders: HashMap<(PathBuf, TextureFormat, bool), Shader>,

    // finished textures waiting to be reused
    spare: Vec<pool::Spare>,

    // the frame's jobs not mailed yet; none between frames and right after mailing
    pending: Option<CommandEncoder>,

    // made the first time each is needed, for the kind of texture it draws onto
    composite: HashMap<TextureFormat, Pass>,
    erase: HashMap<TextureFormat, Pass>,
    box_blur: Option<Pass>,

    // the window being drawn
    own: Own,
}

#[derive(Default)]
struct Own {
    // the images the window shows, and the ones it drew this frame
    shown: HashSet<usize>,
    drawn: HashSet<usize>,

    // vello's results the window shows, which are laid down again while nothing in them changes
    painted: Vec<painted::Painted>,
}

impl Gpu {
    // the pointers are libwayland's display and surface, which have to outlive the gpu
    pub fn new(display: *mut c_void, surface: *mut c_void) -> Self {
        let instance = shared::instance(display);

        let surface = target::create(&instance, display, surface);

        let Shared { adapter, painter } = shared::get(&instance, &surface);

        let config = target::configure(&surface, &adapter);

        Self {
            surface,
            config,
            painter,
            own: Own::default(),
            showing: None,
        }
    }
}

impl Painter {
    pub fn new(device: Device, queue: Queue) -> Self {
        let quads = quads::Quads::new(&device, &queue);

        Self {
            device,
            queue,
            vello: None,
            scene: Scene::new(),
            images: HashMap::new(),
            glyphs: HashMap::new(),
            atlas_dropped: false,
            quads,
            shown: HashMap::new(),
            shaders: HashMap::new(),
            spare: Vec::new(),
            pending: None,
            composite: HashMap::new(),
            erase: HashMap::new(),
            box_blur: None,
            own: Own::default(),
        }
    }
}
