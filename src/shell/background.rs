//! The wallpaper, and the way one turns into the next.

use std::path::PathBuf;
use std::time::Duration;

use amane::{
    Animation, Easing, Full, Image, Layer, LayerWindow, Monitor, Parent, Rectangle, Service, Stack, Widget, Zone,
};

use crate::config::{Settings, Transition};
use crate::paths;
use crate::theme::Theme;

/// The picture on screen, the one it replaces, and how far along that is.
pub struct Backdrop {
    current: PathBuf,
    previous: PathBuf,
    progress: Animation,
}

impl Backdrop {
    /// The wallpaper on screen, or the one on its way there.
    pub fn path(&self) -> &PathBuf {
        &self.current
    }
}

fn progress(milliseconds: u64) -> Animation {
    Animation::new(0.0).duration(Duration::from_millis(milliseconds)).easing(Easing::InOut)
}

impl Service for Backdrop {
    fn new() -> Self {
        let current = paths::expand(&Settings::read().config.wallpaper.path);

        Self { previous: current.clone(), current, progress: progress(0) }
    }

    fn interval() -> Duration {
        Duration::from_millis(60)
    }

    fn update(&mut self) -> bool {
        let settings = Settings::read();

        let wanted = paths::expand(&settings.config.wallpaper.path);

        let still = !settings.config.motion || settings.config.wallpaper.transition == Transition::None;

        drop(settings);

        if wanted == self.current {
            return false;
        }

        // the change starts once the picture is ready, not while it is still being decoded
        if wanted.is_file() && !Image::loaded(&wanted) {
            return false;
        }

        self.previous = std::mem::replace(&mut self.current, wanted);

        self.progress = progress(if still { 0 } else { 700 });
        self.progress.to(1.0);

        true
    }
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    super::note(monitor);

    let c = Theme::colors();
    let backdrop = Backdrop::read();
    let settings = Settings::read();

    if !settings.config.wallpaper.draw {
        return super::away("amend4-wallpaper", Layer::Background);
    }

    let (width, height) = (monitor.width as f32, monitor.height as f32);

    let progress = backdrop.progress.value();

    let picture = |path: &PathBuf| Rectangle::new().width(width).height(height).fill(Image::cover(path));

    let mut layers: Vec<Box<dyn Widget>> = vec![Box::new(Rectangle::new().width(Parent).height(Parent).fill(c.surface_dim))];

    if progress < 1.0 {
        layers.push(Box::new(picture(&backdrop.previous)));
    }

    let current = picture(&backdrop.current);

    if progress >= 1.0 {
        layers.push(Box::new(current));
    } else {
        layers.push(match settings.config.wallpaper.transition {
            Transition::Grow => {
                let size = width.hypot(height) * progress;
                let (left, top) = ((width - size) / 2.0, (height - size) / 2.0);

                Box::new(
                    Rectangle::new()
                        .width(size)
                        .height(size)
                        .radius(Full)
                        .clip()
                        .translate(left, top)
                        .child(current.translate(-left, -top)),
                )
            }
            Transition::Slide => Box::new(current.translate(0.0, height * (1.0 - progress))),
            Transition::Fade | Transition::None => Box::new(current.opacity(progress)),
        });
    }

    // the desktop itself ends where the dock begins, and beside the dock there is only this
    layers.push(Box::new(super::desktop::ground(&monitor.name, width, height, crate::panels::desktop_origin())));

    LayerWindow::new()
        .width(Full)
        .height(Full)
        .layer(Layer::Background)
        .space(Zone::Ignore)
        .namespace("amend4-wallpaper")
        .child(Stack::new(layers))
}
