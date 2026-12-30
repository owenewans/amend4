//! The lock screen, and its way from the desktop and back.
//!
//! While the session is locked, the compositor shows nothing but the window of the lock. That one
//! closes over a picture of the screen, and opens the lock once the password was right. The rest of the
//! way belongs to a window over the desktop that looks the same by then: it opens on the real one.

mod front;
mod way;

use amane::{Center, Color, Full, Image, Key, Keyboard, Layer, LayerWindow, Lock, Monitor, Rectangle, Stack, TextInput, Widget, Zone, window_size};

use crate::config::{LockBack, LockForm, LockMove, LockScreen, Scene, Settings};
use crate::paths;
use crate::picture::brightness_in;
use crate::services::held::held;
use crate::services::locking::{self, Locking, closes, movement, takes};
use crate::theme::{Scheme, Theme, alpha, luminance, mix};
use crate::ui::shapes::Form;
use crate::ui::{Items, motion};

use super::background::{self, Backdrop};
use front::Front;
use way::{Stance, gone};

const NAMESPACE: &str = "amend4-unlock";

/// The field the password is typed into.
const INPUT: &str = "lock password";

/// How many seconds a scene goes on with every key.
const PUSH: f32 = 2.5;

/// From where to where something goes, across and down.
type Part = ((f32, f32), (f32, f32));

/// Where it is drawn.
#[derive(Clone, Copy)]
struct Screen<'a> {
    name: &'a str,
    size: (f32, f32),
    /// How small it is made afterwards, 1 for not at all.
    shrunk: f32,
}

impl<'a> From<&'a Monitor> for Screen<'a> {
    fn from(monitor: &'a Monitor) -> Self {
        Self { name: &monitor.name, size: (monitor.width as f32, monitor.height as f32), shrunk: 1.0 }
    }
}

/// The window of the lock itself.
pub fn view(monitor: &Monitor) -> LayerWindow {
    let lock = held::<Lock>();
    let locking = Locking::read();

    let screen = Screen::from(monitor);

    if let Some(since) = lock.since() {
        // nobody knows what was typed the last time and never sent
        way::once("lock clean", since, || TextInput::set_text(INPUT, ""));
    }

    let still = locking.stills.get(&monitor.name).filter(|still| Image::loaded(still));

    let stance = if let Some(accepted) = lock.accepted() {
        locking::leave_soon(accepted);

        Stance::opens(gone(&format!("{} accepted", monitor.name), accepted, locking::OPENS))
    } else if let Some(since) = lock.since().filter(|_| still.is_some() && movement() != LockMove::None) {
        Stance::comes(gone(&format!("{} locked", monitor.name), since, closes(movement()) + locking::OPENS), movement())
    } else {
        // without a picture of the desktop there is nothing to close over
        Stance::RESTS
    };

    let c = Theme::colors();

    let mut layers = stage(&c, screen, stance, lock.accepted().is_none(), still.map(|still| Image::stretch(still)));

    // behind everything, for the moment in which a picture is still being read
    layers.insert(0, Box::new(cover(screen.size).fill(c.surface_dim)));

    // the compositor stretches a lock screen over its monitor, whatever size it asks for
    LayerWindow::new()
        .width(1.0)
        .height(1.0)
        .on_held(|keys| Locking::note_caps(keys.caps))
        .on_key(|key| {
            if key == Key::Escape {
                TextInput::set_text(INPUT, "");
                Locking::typed(0);
            }
        })
        .child(Stack::new(layers))
}

/// The window over the desktop. It takes over from the lock, and shows what that looks like in the
/// settings.
pub fn over(monitor: &Monitor) -> LayerWindow {
    let away = || super::away(NAMESPACE, Layer::Overlay);

    let screen = Screen::from(monitor);

    let locking = Locking::read();

    if let Some(trial) = locking.trial {
        let stance = match trial.ends {
            Some(ends) => Stance::leaves(gone(&format!("{} ends", monitor.name), ends, locking::OPENS + takes(movement())), movement()),
            None => {
                let whole = closes(movement()) + locking::OPENS;

                Some(Stance::comes(gone(&format!("{} tries", monitor.name), trial.since, whole), movement()))
            }
        };

        return stance.map_or_else(away, |stance| window(screen, stance, stance == Stance::RESTS));
    }

    let lock = held::<Lock>();

    if movement() == LockMove::None {
        return away();
    }

    if let (Some(accepted), true) = (lock.accepted(), lock.unlocked()) {
        let part = gone(&format!("{} unlocked", monitor.name), accepted, takes(movement()));

        return Stance::leaves(motion::length(locking::OPENS) + part, movement()).map_or_else(away, |stance| window(screen, stance, false));
    }

    // from the first letter on it lies ready behind the lock, as that goes on when it is opened
    if lock.since().is_none() || !locking.touched {
        return away();
    }

    if window_size().0 >= screen.size.0 - 1.0 {
        locking::note_ready(&monitor.name);
    }

    window(screen, Stance::OPENED, false)
}

fn window(screen: Screen, stance: Stance, waits: bool) -> LayerWindow {
    let c = Theme::colors();

    let mut layers = stage(&c, screen, stance, false, None);

    if waits {
        layers.push(Box::new(cover(screen.size).on_click(|_| Locking::enough())));
    }

    let window = LayerWindow::new().width(Full).height(Full).layer(Layer::Overlay).space(Zone::Ignore).namespace(NAMESPACE);

    let window = if waits {
        window.keyboard(Keyboard::Exclusive).on_key(|_| Locking::enough())
    } else {
        // whoever has just unlocked it goes on with what they were doing
        window.keyboard(Keyboard::None).click_through()
    };

    window.child(Stack::new(layers))
}

/// The lock screen in small, as it looks at rest. Whatever it lies in has to clip it.
pub fn sample(c: &Scheme, name: &str, size: (f32, f32), width: f32) -> Rectangle {
    let zoom = width / size.0;

    let height = (size.1 * zoom).round();

    let layers = stage(c, Screen { name, size, shrunk: zoom }, Stance::RESTS, false, None);

    let whole = cover(size)
        .scale(zoom)
        .translate((width - size.0) / 2.0, (height - size.1) / 2.0)
        .child(Stack::new(layers).width(size.0).height(size.1));

    Rectangle::new().width(width).height(height).child(Stack::new(vec![Box::new(whole) as Box<dyn Widget>]))
}

fn cover((width, height): (f32, f32)) -> Rectangle {
    Rectangle::new().width(width).height(height)
}

/// Everything there is to see on the way between the desktop and the lock. `under` is a picture of the
/// desktop, where that itself is out of sight.
fn stage(c: &Scheme, screen: Screen, stance: Stance, live: bool, under: Option<Image>) -> Items {
    let settings = Settings::read();
    let config = &settings.config.lock;

    let (width, height) = screen.size;

    let (clock, status) = Front::places(config.place);

    let inks = (ink(c, config, clock), ink(c, config, status).0);

    let front = |stance: Stance| Front { c, config, screen, ink: inks.0, edge: inks.1, stance, live };

    let behind = |zoom: f32| back(c, config, screen, zoom);

    if stance.open <= 0.0 {
        let mut layers = behind(1.0);

        layers.extend(front(stance).drawn().parts);

        return layers;
    }

    let open = way::ease(stance.open);

    let mut layers: Items = under.map(|under| Box::new(cover(screen.size).fill(under)) as Box<dyn Widget>).into_iter().collect();

    let movement = match movement() {
        LockMove::Bloom if locking::bloom().is_none() => LockMove::Fade,
        movement => movement,
    };

    match movement {
        LockMove::Bloom => {
            let mut inside = behind(1.0 + 0.1 * open);

            let drawn = front(stance).drawn();

            inside.extend(drawn.parts);
            let [rings, hole] = way::bloom(c, form_of(config.form), drawn.middle, drawn.turn, screen.size, stance.open);

            inside.push(Box::new(rings));
            inside.extend(drawn.letter.map(|letter| Box::new(letter) as Box<dyn Widget>));
            inside.push(Box::new(hole));

            // the hole goes through all of this, and not through what is under it
            layers.push(Box::new(cover(screen.size).child(Stack::new(inside))));
        }
        LockMove::Curtain => {
            let mut inside = behind(1.0);

            inside.extend(front(stance).drawn().parts);

            let round = 64.0 * (open * 6.0).min(1.0);

            let curtain = cover(screen.size).radius_bottom_left(round).radius_bottom_right(round).clip().child(Stack::new(inside));

            layers.push(Box::new(curtain.translate(0.0, -(height + 1.0) * open)));
        }
        LockMove::Doors => {
            let half = width / 2.0;
            let round = 64.0 * (open * 6.0).min(1.0);

            for left in [true, false] {
                let mut inside = behind(1.0);

                inside.extend(front(stance).drawn().parts);

                let whole = cover(screen.size).translate(if left { 0.0 } else { -half }, 0.0).child(Stack::new(inside).width(width).height(height));

                let door = Rectangle::new().width(half).height(height);

                let door = if left {
                    door.radius_top_right(round).radius_bottom_right(round)
                } else {
                    door.radius_top_left(round).radius_bottom_left(round)
                };

                let at = if left { -(half + 1.0) * open } else { half + (half + 1.0) * open };

                layers.push(Box::new(door.clip().translate(at, 0.0).child(Stack::new(vec![Box::new(whole) as Box<dyn Widget>]))));
            }
        }
        LockMove::Fade | LockMove::None => {
            let mut inside = behind(1.0);

            inside.extend(front(stance).drawn().parts);

            layers.push(Box::new(cover(screen.size).scale(1.0 + 0.12 * open).opacity(1.0 - open).child(Stack::new(inside))));
        }
    }

    layers
}

pub fn form_of(form: LockForm) -> Form {
    match form {
        LockForm::Cookie => Form::Cookie(9),
        LockForm::Clover => Form::Clover(4),
        LockForm::Sun => Form::Sunny(10),
        LockForm::Circle => Form::Circle,
    }
}

/// The scene behind the lock, if it is not a picture.
fn scene(config: &LockScreen) -> Option<Scene> {
    match config.back {
        LockBack::Waves => Some(Scene::Waves),
        LockBack::Shapes => Some(Scene::Shapes),
        LockBack::Contours => Some(Scene::Contours),
        LockBack::Wallpaper => Some(Settings::read().config.wallpaper.scene).filter(|scene| *scene != Scene::Picture),
        LockBack::Picture => None,
    }
}

fn back(c: &Scheme, config: &LockScreen, screen: Screen, zoom: f32) -> Items {
    let ground: Rectangle = if let Some(scene) = scene(config) {
        // every key pushes it a little further
        let pushed = motion::glide("lock pushed", (Locking::read().presses % 3600) as f32 * PUSH, 700);

        background::sample(c, scene, screen.size, pushed)
    } else {
        let path = match config.back {
            LockBack::Picture if !config.picture.trim().is_empty() => crate::services::scenery::still(&paths::expand(&config.picture)),
            _ => Backdrop::read().picture_on(screen.name).clone(),
        };

        cover(screen.size).fill(background::softened(Image::cover(path), config.blur))
    };

    // even, so the clock and the field are as readable everywhere
    let veil = cover(screen.size).fill(alpha(Color::BLACK, f32::from(config.dim.min(90)) / 100.0));

    vec![Box::new(ground.scale(zoom)), Box::new(veil)]
}

/// What the clock and the words are drawn with, which has to stand out on what they lie on. The part of
/// the screen they are in is given in fractions of it.
fn ink(c: &Scheme, config: &LockScreen, (x, y): Part) -> (Color, Color) {
    let light_theme = luminance(c.surface) > 0.5;

    let under = match scene(config) {
        // it is made of these
        Some(_) => luminance(c.primary_container),
        None if config.back == LockBack::Picture && !config.picture.trim().is_empty() => {
            brightness_in(&Locking::read().brightness, x, y).unwrap_or(0.0)
        }
        None => Theme::read().brightness_in(x, y).unwrap_or(0.0),
    };

    // the dimming is about the values of the colours, and those are not how bright they look
    let bright = under * (1.0 - f32::from(config.dim.min(90)) / 100.0).powf(2.2) > 0.3;

    match (bright, light_theme) {
        (false, false) => (mix(c.on_surface, c.primary, 0.3), c.primary),
        (false, true) => (mix(c.surface, c.primary_container, 0.5), c.primary_container),
        (true, true) => (mix(c.on_surface, c.primary, 0.35), c.primary),
        (true, false) => (mix(c.surface, c.primary, 0.12), c.primary_container),
    }
}

/// A box with something in the middle of it, by where that middle is.
fn around((x, y): (f32, f32), (width, height): (f32, f32), child: impl Widget + 'static) -> Rectangle {
    Rectangle::new().width(width).height(height).translate(x - width / 2.0, y - height / 2.0).align_child(Center, Center).child(child)
}
