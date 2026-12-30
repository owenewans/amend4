use std::mem;

use vello::wgpu::{CurrentSurfaceTexture, SurfaceTexture};

use crate::graphics::renderer::Command;

use super::bounds::Region;
use super::canvas::Canvas;
use super::flush::Look;
use super::{Gpu, Painter, shade};

// what became of a frame
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drawn {
    // on its way to the screen, and the surface was committed with it
    Shown,

    // the window shows exactly this already
    Same,

    // the window can't take a frame now
    Missed,
}

impl Gpu {
    pub fn draw(&mut self, commands: Vec<Command>, width: u32, height: u32) -> Drawn {
        let resized = self.config.width != width || self.config.height != height;

        if !resized && self.showing.as_ref() == Some(&commands) && !shade::read_time(&commands) {
            return Drawn::Same;
        }

        // let go before drawing, an image only the last frame showed is free to go after this one
        self.showing = None;

        if resized {
            self.config.width = width;
            self.config.height = height;

            self.configure();
        }

        let Some(frame) = self.next_frame() else {
            return Drawn::Missed;
        };

        let mut painter = self.painter.borrow_mut();

        mem::swap(&mut painter.own, &mut self.own);

        painter.draw(
            &commands,
            Canvas::new(frame.texture.clone(), Region::whole(width, height)),
        );

        mem::swap(&mut painter.own, &mut self.own);

        // presenting attaches the frame to the wayland surface and commits it
        painter.queue.present(frame);

        drop(painter);

        self.showing = Some(commands);

        Drawn::Shown
    }

    /*
     * the window is hidden, so whatever comes next is drawn even if it is the
     * same as before; what it takes to draw it stays for a while, see `rest`
     */
    pub fn hide(&mut self) {
        self.showing = None;
    }

    // hidden for long enough: its frames, images and shapes are given back until it shows again
    pub fn rest(&mut self) {
        let mut painter = self.painter.borrow_mut();

        mem::swap(&mut painter.own, &mut self.own);

        painter.leave();

        mem::swap(&mut painter.own, &mut self.own);

        drop(painter);

        // the smallest frames there are, in place of ones as big as the screen
        if self.config.width > 1 || self.config.height > 1 {
            self.config.width = 1;
            self.config.height = 1;

            self.configure();
        }
    }

    fn configure(&self) {
        let device = &self.painter.borrow().device;

        self.surface.configure(device, &self.config);
    }

    fn next_frame(&mut self) -> Option<SurfaceTexture> {
        match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => Some(frame),

            CurrentSurfaceTexture::Suboptimal(frame) => Some(frame),

            // the swapchain no longer fits the surface, a fresh one takes its place
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost => {
                self.configure();

                match self.surface.get_current_texture() {
                    CurrentSurfaceTexture::Success(frame) => Some(frame),

                    _ => None,
                }
            }

            // a hidden or busy window skips this frame, the next redraw catches up
            CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Occluded => None,

            // already reported to the gpu error log, and the next redraw tries again
            CurrentSurfaceTexture::Validation => None,
        }
    }
}

// a closed window shows nothing anymore
impl Drop for Gpu {
    fn drop(&mut self) {
        let mut painter = self.painter.borrow_mut();

        mem::swap(&mut painter.own, &mut self.own);

        painter.leave();
    }
}

impl Painter {
    fn draw(&mut self, commands: &[Command], frame: Canvas) {
        /*
         * a blur reads what was drawn before it, which a window's own frame does
         * not allow; everything else goes straight onto the frame
         */
        let reads_canvas = commands
            .iter()
            .any(|command| matches!(command, Command::Blur { .. }));

        if reads_canvas {
            let canvas = self.take_canvas(frame.region);

            self.run(commands, &canvas);

            self.lay_canvas(canvas, &frame, Look::default());
        } else {
            self.run(commands, &frame);
        }

        self.settle(&frame);

        self.submit();

        self.forget_unshown();

        self.forget_unpainted();

        self.drop_spares();
    }

    // the window shows nothing anymore
    fn leave(&mut self) {
        self.own.drawn.clear();

        self.forget_unshown();

        self.forget_unpainted();
    }
}
