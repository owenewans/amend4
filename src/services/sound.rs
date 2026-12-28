//! The sounds of the shell. They are worked out here, so there is no file to find and nothing to
//! decode, and they go to the sound server through the library amane reads the volume with.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use amane::{Bus, Notifications, Service, Value};
use libpulse_binding::context::{Context, FlagSet as ContextFlags, State as ContextState};
use libpulse_binding::mainloop::standard::Mainloop;
use libpulse_binding::operation;
use libpulse_binding::proplist::Proplist;
use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::{FlagSet, SeekMode, State, Stream};
use libpulse_binding::time::MicroSeconds;

use crate::config::{Settings, Sound};

use super::held::{held, shared};

const RATE: u32 = 48_000;

/// How loud the loudest moment is, where 1 is all there is.
const PEAK: f32 = 0.4;

/// Programs that make a sound of their own, as amane does not tell them that the shell makes one.
const LOUD: [&str; 5] = ["telegram", "64gram", "ayugram", "discord", "vesktop"];

/// How many sounds are being played.
static PLAYING: AtomicUsize = AtomicUsize::new(0);

/// Rings for new notifications.
pub struct Bell;

shared!(Bell);

impl Service for Bell {
    fn new() -> Self {
        Self
    }

    fn listen() {
        // amane answers these calls, and here they are only looked at, for the hints it leaves out
        for call in Bus::session().methods("/org/freedesktop/Notifications", "org.freedesktop.Notifications") {
            if call.name() == "Notify" && is_heard(call.arguments()) {
                let sound = Settings::read().config.notifications.sound;

                // several at once ring once
                if PLAYING.load(Ordering::Relaxed) == 0 {
                    play(sound);
                }
            }
        }
    }
}

fn is_heard(arguments: &[Value]) -> bool {
    let [program, replaces, _, _, _, _, hints, _] = arguments else {
        return false;
    };

    let replaced = held::<Notifications>().list().iter().any(|note| f64::from(note.id()) == replaces.number());

    // without the hint it is a normal one
    let urgency = if matches!(hints.get("urgency"), Value::Nothing) { 1.0 } else { hints.get("urgency").number() };

    let quiet = Settings::read().config.notifications.quiet;

    !replaced
        && !hints.get("suppress-sound").bool()
        && !is_loud(program.text())
        && !is_loud(hints.get("desktop-entry").text())
        && rings(urgency, quiet)
}

fn is_loud(program: &str) -> bool {
    let program = program.to_lowercase();

    LOUD.iter().any(|name| program.contains(name))
}

/// Unimportant ones only show up, and the urgent ones are never held back.
fn rings(urgency: f64, quiet: bool) -> bool {
    urgency >= 2.0 || (urgency >= 1.0 && !quiet)
}

pub fn play(sound: Sound) {
    start(match sound {
        Sound::Off => return,
        Sound::Pop => pop(),
        Sound::Chime => chime(),
        Sound::Glass => glass(),
        Sound::Wood => wood(),
    });
}

/// For a timer that is over. It is heard whatever the settings for notifications are.
pub fn alarm() {
    start(ringing());
}

fn start(samples: Vec<f32>) {
    std::thread::spawn(move || {
        PLAYING.fetch_add(1, Ordering::Relaxed);

        let _ = send(&samples);

        PLAYING.fetch_sub(1, Ordering::Relaxed);
    });
}

/// Plays it to the end. None when there is no sound server, or when it does not answer.
fn send(samples: &[f32]) -> Option<()> {
    const PATIENCE: Duration = Duration::from_secs(3);

    let end = Instant::now() + PATIENCE + Duration::from_secs_f32(samples.len() as f32 / RATE as f32);

    let mut mainloop = Mainloop::new()?;

    let mut about = Proplist::new()?;

    // a mixer then keeps the volume of all such sounds in one place
    about.set_str("media.role", "event").ok()?;

    let mut context = Context::new_with_proplist(&mainloop, "amend4", &about)?;

    context.connect(None, ContextFlags::NOAUTOSPAWN, None).ok()?;

    let mut step = || {
        let ran = mainloop.prepare(Some(MicroSeconds(100_000))).and_then(|()| mainloop.poll()).and_then(|_| mainloop.dispatch());

        (ran.is_ok() && Instant::now() < end).then_some(())
    };

    loop {
        match context.get_state() {
            ContextState::Ready => break,
            ContextState::Failed | ContextState::Terminated => return None,
            _ => step()?,
        }
    }

    let spec = Spec { format: Format::FLOAT32NE, channels: 1, rate: RATE };

    let mut stream = Stream::new_with_proplist(&mut context, "notification", &spec, None, &mut about)?;

    stream.connect_playback(None, None, FlagSet::NOFLAGS, None, None).ok()?;

    loop {
        match stream.get_state() {
            State::Ready => break,
            State::Failed | State::Terminated => return None,
            _ => step()?,
        }
    }

    let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_ne_bytes()).collect();

    stream.write(&bytes, None, 0, SeekMode::Relative).ok()?;

    let played = stream.drain(None);

    while played.get_state() == operation::State::Running {
        step()?;
    }

    Some(())
}

/// A part of a tone: how many times higher than the tone it is, how loud, and after how many
/// seconds there is a third of it left.
type Partial = (f32, f32, f32);

/// One struck tone, `at` seconds after the start.
struct Tone {
    at: f32,
    pitch: f32,
    loud: f32,
    partials: &'static [Partial],
}

const BELL: &[Partial] = &[(1.0, 1.0, 0.24), (2.0, 0.22, 0.14), (3.0, 0.07, 0.08)];
const GLASS: &[Partial] = &[(1.0, 1.0, 0.3), (2.76, 0.3, 0.16), (5.4, 0.12, 0.07)];
const BAR: &[Partial] = &[(1.0, 1.0, 0.13), (3.93, 0.28, 0.035), (9.2, 0.08, 0.012)];

fn chime() -> Vec<f32> {
    mix(&[
        Tone { at: 0.0, pitch: 783.99, loud: 0.8, partials: BELL },
        Tone { at: 0.11, pitch: 1174.66, loud: 1.0, partials: BELL },
    ])
}

fn glass() -> Vec<f32> {
    mix(&[Tone { at: 0.0, pitch: 1318.51, loud: 1.0, partials: GLASS }])
}

fn wood() -> Vec<f32> {
    mix(&[
        Tone { at: 0.0, pitch: 523.25, loud: 0.8, partials: BAR },
        Tone { at: 0.09, pitch: 659.26, loud: 0.9, partials: BAR },
        Tone { at: 0.18, pitch: 783.99, loud: 1.0, partials: BAR },
    ])
}

fn ringing() -> Vec<f32> {
    const TIMES: u8 = 4;
    const EVERY: f32 = 0.9;

    let tones: Vec<Tone> = (0..TIMES)
        .flat_map(|time| {
            [(0.0, 880.0), (0.13, 1108.73), (0.26, 1318.51)].map(|(at, pitch)| Tone {
                at: f32::from(time) * EVERY + at,
                pitch,
                loud: 1.0,
                partials: BELL,
            })
        })
        .collect();

    mix(&tones)
}

/// A drop: one tone that quickly slides up.
fn pop() -> Vec<f32> {
    const LONG: f32 = 0.22;
    const LOW: f32 = 380.0;
    const HIGH: f32 = 980.0;

    let mut turn = 0.0;

    let samples = (0..(LONG * RATE as f32) as usize)
        .map(|index| {
            let time = index as f32 / RATE as f32;

            turn += (HIGH - (HIGH - LOW) * (-time / 0.03).exp()) / RATE as f32;

            (turn * TAU).sin() * struck(time) * (-time / 0.045).exp()
        })
        .collect();

    leveled(samples)
}

/// A tone starts within milliseconds, but not at once, which would click.
fn struck(time: f32) -> f32 {
    (time / 0.003).min(1.0)
}

fn mix(tones: &[Tone]) -> Vec<f32> {
    // by then a tone is a thousand times quieter
    const GONE: f32 = 7.0;

    let ends = tones.iter().flat_map(|tone| tone.partials.iter().map(|(.., fades)| tone.at + fades * GONE));

    let mut samples = vec![0.0; (ends.fold(0.0, f32::max) * RATE as f32) as usize];

    for tone in tones {
        for (index, sample) in samples.iter_mut().skip((tone.at * RATE as f32) as usize).enumerate() {
            let time = index as f32 / RATE as f32;

            let sum: f32 = tone
                .partials
                .iter()
                .map(|(ratio, loud, fades)| (time * tone.pitch * ratio % 1.0 * TAU).sin() * loud * (-time / fades).exp())
                .sum();

            *sample += sum * tone.loud * struck(time);
        }
    }

    leveled(samples)
}

fn leveled(mut samples: Vec<f32>) -> Vec<f32> {
    let most = samples.iter().fold(0.0_f32, |most, sample| most.max(sample.abs())).max(f32::EPSILON);

    for sample in &mut samples {
        *sample *= PEAK / most;
    }

    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_start_and_end_quietly() {
        for (name, samples) in [("pop", pop()), ("chime", chime()), ("glass", glass()), ("wood", wood()), ("alarm", ringing())] {
            let most = samples.iter().fold(0.0_f32, |most, sample| most.max(sample.abs()));

            assert!((most - PEAK).abs() < 1e-4, "{name} is {most} loud");
            assert!(samples[0].abs() < 1e-3, "{name} starts with a click");
            assert!(samples[samples.len() - 48..].iter().all(|sample| sample.abs() < 0.01), "{name} is cut off");
            assert!(samples.len() < RATE as usize * 5, "{name} is too long");
        }
    }

    #[test]
    fn only_urgent_ones_ring_when_it_is_quiet() {
        assert!(rings(1.0, false) && rings(2.0, false) && rings(2.0, true));
        assert!(!rings(1.0, true) && !rings(0.0, false));
    }

    #[test]
    fn programs_with_a_sound_of_their_own() {
        assert!(is_loud("Telegram Desktop") && is_loud("org.telegram.desktop") && is_loud("Discord"));
        assert!(!is_loud("Firefox") && !is_loud(""));
    }

    /// Says whether a sound was played to the end, and how long that took.
    #[test]
    #[ignore = "makes a sound"]
    fn heard() {
        let start = Instant::now();

        let played = send(&chime()).is_some();

        println!("played: {played}, after {:?}", start.elapsed());
    }
}
