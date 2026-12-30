//! Plays videos as the wallpaper. ffmpeg turns them into plain pictures, and those go straight to
//! the compositor: drawing them like the rest of the shell would keep every single one in memory.

use std::any::TypeId;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use amane::Watch;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_output, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use crate::shell::background::Backdrop;
use crate::shell::desktop::in_sight;

const RATE: u32 = 30;

/// Larger than this costs a lot and can hardly be told apart behind windows.
const MOST: (u32, u32) = (2560, 1440);

const PIXEL: usize = 4;

/// Runs for as long as the shell does.
pub fn serve() {
    std::thread::spawn(|| {
        let news = Watch::new([TypeId::of::<Backdrop>()]);

        loop {
            let wanted = Backdrop::read().movie();

            if let Some(path) = wanted
                && let Err(problem) = play(&path)
            {
                eprintln!("amend4: could not play {}: {problem}", path.display());

                // the same video would only fail again
                while Backdrop::read().movie().as_ref() == Some(&path) {
                    news.wait(None);
                }
            }

            if Backdrop::read().movie().is_none() {
                news.wait(None);
            }
        }
    });
}

struct Buffer {
    wire: wl_buffer::WlBuffer,
    /// The compositor is still reading it.
    busy: bool,
}

/// The video on one monitor.
struct Screen {
    output: wl_output::WlOutput,
    name: String,
    /// In real pixels.
    mode: (u32, u32),
    surface: Option<wl_surface::WlSurface>,
    layer: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    viewport: Option<wp_viewport::WpViewport>,
    /// The size the compositor gave it, once it has.
    given: Option<(u32, u32)>,
    memory: Option<File>,
    buffers: Vec<Buffer>,
    size: (u32, u32),
    film: Option<Film>,
    closed: bool,
}

/// ffmpeg at work.
struct Film {
    process: Child,
    frames: ChildStdout,
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Film {
    fn start(path: &Path, (width, height): (u32, u32)) -> Result<Self, String> {
        // the size and the colours are changed in one go, which is most of the work
        let shape = format!(
            "fps={RATE},scale={width}:{height}:force_original_aspect_ratio=increase:flags=fast_bilinear,\
             format=bgr0,crop={width}:{height}"
        );

        let mut process = Command::new("ffmpeg")
            .args(["-v", "error", "-stream_loop", "-1", "-threads", "1", "-i"])
            .arg(path)
            .args(["-an", "-sn", "-vf", &shape, "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => String::from("ffmpeg is not installed"),
                _ => error.to_string(),
            })?;

        let frames = process.stdout.take().ok_or("ffmpeg has no output")?;

        Ok(Self { process, frames })
    }
}

#[derive(Default)]
struct Stage {
    screens: Vec<Screen>,
}

fn play(path: &Path) -> Result<(), String> {
    let wire = Connection::connect_to_env().map_err(|error| error.to_string())?;

    let (globals, mut events) = registry_queue_init::<Stage>(&wire).map_err(|error| error.to_string())?;

    let queue = events.handle();

    let missing = |error: wayland_client::globals::BindError| error.to_string();

    let compositor: wl_compositor::WlCompositor = globals.bind(&queue, 4..=6, ()).map_err(missing)?;
    let shm: wl_shm::WlShm = globals.bind(&queue, 1..=1, ()).map_err(missing)?;
    let shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals.bind(&queue, 1..=4, ()).map_err(missing)?;
    let viewporter: wp_viewporter::WpViewporter = globals.bind(&queue, 1..=1, ()).map_err(missing)?;

    let mut stage = Stage::default();

    globals.contents().with_list(|list| {
        for global in list.iter().filter(|global| global.interface == wl_output::WlOutput::interface().name) {
            let output = globals.registry().bind(global.name, global.version.min(4), &queue, stage.screens.len());

            stage.screens.push(Screen {
                output,
                name: String::new(),
                mode: (0, 0),
                surface: None,
                layer: None,
                viewport: None,
                given: None,
                memory: None,
                buffers: Vec::new(),
                size: (0, 0),
                film: None,
                closed: false,
            });
        }
    });

    // the first answer names the outputs
    events.roundtrip(&mut stage).map_err(|error| error.to_string())?;

    for (index, screen) in stage.screens.iter_mut().enumerate() {
        let surface = compositor.create_surface(&queue, ());

        // clicks go to the wallpaper under it
        let nowhere = compositor.create_region(&queue, ());

        surface.set_input_region(Some(&nowhere));

        nowhere.destroy();

        let layer = shell.get_layer_surface(
            &surface,
            Some(&screen.output),
            zwlr_layer_shell_v1::Layer::Background,
            String::from("amend4-movie"),
            &queue,
            index,
        );

        layer.set_anchor(zwlr_layer_surface_v1::Anchor::all());
        layer.set_exclusive_zone(-1);

        screen.viewport = Some(viewporter.get_viewport(&surface, &queue, ()));

        surface.commit();

        screen.surface = Some(surface);
        screen.layer = Some(layer);
    }

    events.roundtrip(&mut stage).map_err(|error| error.to_string())?;

    let every = Duration::from_secs(1) / RATE;

    let mut next = Instant::now();
    let mut asked = Instant::now();
    let mut shown: Vec<bool> = Vec::new();

    loop {
        // neither changes many times a second
        if shown.is_empty() || asked.elapsed() > Duration::from_millis(250) {
            if Backdrop::read().movie().as_deref() != Some(path) {
                return Ok(());
            }

            shown = stage.screens.iter().map(|screen| in_sight(&screen.name)).collect();

            asked = Instant::now();
        }

        for index in 0..stage.screens.len() {
            let first = stage.screens[index].film.is_none();

            // one frame has to be there, whatever is in front of it
            if first || shown.get(index).copied().unwrap_or(true) {
                stage.screens[index].step(path, &shm, &queue, index)?;
            }
        }

        settle(&wire, &mut events, &mut stage)?;

        next += every;

        // after a rest it goes on from here instead of making up for it
        next = next.max(Instant::now());

        std::thread::sleep(next.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
    }
}

/// Sends what is waiting and takes in what has come, without waiting for more.
fn settle(wire: &Connection, events: &mut EventQueue<Stage>, stage: &mut Stage) -> Result<(), String> {
    let text = |error: &dyn std::fmt::Display| error.to_string();

    events.dispatch_pending(stage).map_err(|error| text(&error))?;

    wire.flush().map_err(|error| text(&error))?;

    if let Some(guard) = events.prepare_read() {
        match guard.read() {
            Ok(_) => {}
            Err(wayland_client::backend::WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => return Err(text(&error)),
        }
    }

    events.dispatch_pending(stage).map_err(|error| text(&error))?;

    Ok(())
}

impl Screen {
    /// Shows the next frame, if there is somewhere to put it.
    fn step(&mut self, path: &Path, shm: &wl_shm::WlShm, queue: &QueueHandle<Stage>, index: usize) -> Result<(), String> {
        let Some(given) = self.given.filter(|_| !self.closed) else {
            return Ok(());
        };

        if self.film.is_none() {
            self.prepare(path, shm, queue, index)?;
        }

        let Some(at) = self.buffers.iter().position(|buffer| !buffer.busy) else {
            return Ok(());
        };

        let bytes = self.size.0 as usize * self.size.1 as usize * PIXEL;

        let mut frame = vec![0; bytes];

        let film = self.film.as_mut().expect("the film was started above");

        film.frames.read_exact(&mut frame).map_err(|_| String::from("ffmpeg cannot read it"))?;

        let memory = self.memory.as_ref().expect("the memory comes with the film");

        std::os::unix::fs::FileExt::write_all_at(memory, &frame, (at * bytes) as u64).map_err(|error| error.to_string())?;

        let (Some(surface), Some(viewport)) = (&self.surface, &self.viewport) else {
            return Ok(());
        };

        self.buffers[at].busy = true;

        viewport.set_destination(given.0 as i32, given.1 as i32);

        surface.attach(Some(&self.buffers[at].wire), 0, 0);
        surface.damage_buffer(0, 0, self.size.0 as i32, self.size.1 as i32);
        surface.commit();

        Ok(())
    }

    fn prepare(&mut self, path: &Path, shm: &wl_shm::WlShm, queue: &QueueHandle<Stage>, index: usize) -> Result<(), String> {
        const BUFFERS: usize = 3;

        let given = self.given.unwrap_or(MOST);

        // a monitor on its side has its mode the other way round
        let turned = (self.mode.0 > self.mode.1) != (given.0 > given.1);

        let real = match self.mode {
            (0, _) => given,
            (width, height) if turned => (height, width),
            mode => mode,
        };

        let shrink = (MOST.0.max(MOST.1) as f32 / real.0.max(real.1) as f32).min(1.0);

        // even numbers, which is what videos are made of
        let even = |length: u32| ((length as f32 * shrink) as u32 / 2 * 2).max(2);

        self.size = (even(real.0), even(real.1));

        let stride = self.size.0 as usize * PIXEL;
        let bytes = stride * self.size.1 as usize;

        let memory = shared_memory(bytes * BUFFERS).map_err(|error| error.to_string())?;

        let pool = shm.create_pool(memory.as_fd(), (bytes * BUFFERS) as i32, queue, ());

        self.buffers = (0..BUFFERS)
            .map(|at| Buffer {
                wire: pool.create_buffer(
                    (at * bytes) as i32,
                    self.size.0 as i32,
                    self.size.1 as i32,
                    stride as i32,
                    wl_shm::Format::Xrgb8888,
                    queue,
                    (index, at),
                ),
                busy: false,
            })
            .collect();

        pool.destroy();

        self.memory = Some(memory);
        self.film = Some(Film::start(path, self.size)?);

        Ok(())
    }
}

/// Memory the compositor can look into.
pub fn shared_memory(bytes: usize) -> std::io::Result<File> {
    unsafe extern "C" {
        fn memfd_create(name: *const std::ffi::c_char, flags: std::ffi::c_uint) -> std::ffi::c_int;
    }

    const CLOSE_ON_EXEC: std::ffi::c_uint = 1;

    // SAFETY: the name is a terminated string that outlives the call
    let descriptor = unsafe { memfd_create(c"amend4-movie".as_ptr(), CLOSE_ON_EXEC) };

    if descriptor < 0 {
        return Err(std::io::Error::last_os_error());
    }

    // SAFETY: it was just opened, and nobody else knows of it
    let file = File::from(unsafe { OwnedFd::from_raw_fd(descriptor) });

    file.set_len(bytes as u64)?;

    Ok(file)
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Stage {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, usize> for Stage {
    fn event(
        stage: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(screen) = stage.screens.get_mut(*index) else {
            return;
        };

        match event {
            wl_output::Event::Name { name } => screen.name = name,
            wl_output::Event::Mode { width, height, .. } => screen.mode = (width.max(0) as u32, height.max(0) as u32),
            _ => {}
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, usize> for Stage {
    fn event(
        stage: &mut Self,
        layer: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(screen) = stage.screens.get_mut(*index) else {
            return;
        };

        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                layer.ack_configure(serial);

                let given = (width.max(1), height.max(1));

                // another size needs frames of another size
                if screen.given.is_some_and(|before| before != given) {
                    screen.film = None;
                }

                screen.given = Some(given);
            }
            zwlr_layer_surface_v1::Event::Closed => screen.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, (usize, usize)> for Stage {
    fn event(
        stage: &mut Self,
        wire: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        (screen, at): &(usize, usize),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let buffer = stage.screens.get_mut(*screen).and_then(|screen| screen.buffers.get_mut(*at));

        // it may be from before the size changed
        if let (wl_buffer::Event::Release, Some(buffer)) = (event, buffer)
            && buffer.wire == *wire
        {
            buffer.busy = false;
        }
    }
}

delegate_noop!(Stage: wl_compositor::WlCompositor);
delegate_noop!(Stage: wl_region::WlRegion);
delegate_noop!(Stage: wl_shm_pool::WlShmPool);
delegate_noop!(Stage: wp_viewporter::WpViewporter);
delegate_noop!(Stage: wp_viewport::WpViewport);
delegate_noop!(Stage: zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(Stage: ignore wl_shm::WlShm);
delegate_noop!(Stage: ignore wl_surface::WlSurface);

/// Everything ffmpeg needs is there.
pub fn works() -> bool {
    super::has("ffmpeg")
}
