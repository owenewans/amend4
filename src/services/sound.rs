//! The sounds of the shell. They are worked out here, so there is no file to find and nothing to
//! decode, and they go to the sound server through the library amane reads the volume with.

use std::f32::consts::TAU;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use amane::{Bus, Notifications, Service, Value};
use lewton::inside_ogg::OggStreamReader;
use libpulse_binding::context::{Context, FlagSet as ContextFlags, State as ContextState};
use libpulse_binding::mainloop::standard::Mainloop;
use libpulse_binding::operation;
use libpulse_binding::proplist::Proplist;
use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::{FlagSet, SeekMode, State, Stream};
use libpulse_binding::time::MicroSeconds;

use crate::config::{Settings, Sound};
use crate::i18n::t;
use crate::paths;

use super::held::{held, shared};

const RATE: u32 = 48_000;

/// How loud a sound is while it is at its loudest, and what no moment of it goes over. 1 is all there is.
const LOUD: f32 = 0.12;
const PEAK: f32 = 0.6;

/// Programs that make a sound of their own, as amane does not tell them that the shell makes one.
const RINGING: [&str; 5] = ["telegram", "64gram", "ayugram", "discord", "vesktop"];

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

    RINGING.iter().any(|name| program.contains(name))
}

/// Unimportant ones only show up, and the urgent ones are never held back.
fn rings(urgency: f64, quiet: bool) -> bool {
    urgency >= 2.0 || (urgency >= 1.0 && !quiet)
}

/// The sounds there are, as the settings call them.
pub fn names() -> Vec<(Sound, &'static str)> {
    let ours = [
        (Sound::Off, t("Off", "Нет")),
        (Sound::Bloom, t("Bloom", "Бутон")),
        (Sound::Chime, t("Chime", "Перезвон")),
        (Sound::Kalimba, t("Kalimba", "Калимба")),
        (Sound::Wood, t("Wood", "Дерево")),
        (Sound::Glass, t("Glass", "Стекло")),
        (Sound::Pop, t("Drop", "Капля")),
        (Sound::Knock, t("Knock", "Стук")),
    ];

    let system = [
        (Sound::Message, t("Message", "Сообщение")),
        (Sound::Arrival, t("Arrival", "Входящее")),
        (Sound::Complete, t("Complete", "Готово")),
        (Sound::Information, t("Information", "Сведения")),
        (Sound::Warning, t("Warning", "Внимание")),
        (Sound::Error, t("Error", "Ошибка")),
        (Sound::Plug, t("Plug in", "Подключение")),
        (Sound::Unplug, t("Unplug", "Отключение")),
        (Sound::Alarm, t("Alarm", "Будильник")),
        (Sound::Bell, t("Bell", "Звонок")),
    ];

    ours.into_iter().chain(system.into_iter().filter(|(sound, _)| file_of(*sound).is_some())).collect()
}

fn file_of(sound: Sound) -> Option<PathBuf> {
    let name = match sound {
        Sound::Message => "message",
        Sound::Arrival => "message-new-instant",
        Sound::Complete => "complete",
        Sound::Information => "dialog-information",
        Sound::Warning => "dialog-warning",
        Sound::Error => "suspend-error",
        Sound::Plug => "power-plug",
        Sound::Unplug => "power-unplug",
        Sound::Alarm => "alarm-clock-elapsed",
        Sound::Bell => "bell",
        _ => return None,
    };

    [paths::data("")]
        .into_iter()
        .chain(paths::folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share"))
        .flat_map(|folder| ["oga", "ogg"].map(|kind| folder.join(format!("sounds/freedesktop/stereo/{name}.{kind}"))))
        .find(|file| file.is_file())
}

fn recorded(sound: Sound) -> Option<Vec<f32>> {
    const LONGEST: usize = 10;

    let mut reader = OggStreamReader::new(BufReader::new(File::open(file_of(sound)?).ok()?)).ok()?;

    let rate = reader.ident_hdr.audio_sample_rate;
    let channels = usize::from(reader.ident_hdr.audio_channels);

    if rate == 0 || channels == 0 {
        return None;
    }

    let mut sides: Sides = [Vec::new(), Vec::new()];

    while let Some(packet) = reader.read_dec_packet_generic::<Vec<Vec<f32>>>().ok()? {
        for (index, side) in sides.iter_mut().enumerate() {
            side.extend(packet.get(index.min(channels - 1))?);
        }

        if sides[0].len() > LONGEST * rate as usize {
            break;
        }
    }

    if sides[0].is_empty() {
        return None;
    }

    Some(finished(sides.map(|side| stretched(&eased(side, rate), rate))))
}

fn eased(mut side: Vec<f32>, rate: u32) -> Vec<f32> {
    let edge = (rate as usize / 500).min(side.len());

    for (index, sample) in side.iter_mut().take(edge).enumerate() {
        *sample *= index as f32 / edge as f32;
    }

    side.extend(vec![0.0; rate as usize / 20]);

    side
}

fn stretched(side: &[f32], rate: u32) -> Vec<f32> {
    const REACH: isize = 16;

    if rate == RATE {
        return side.to_vec();
    }

    let step = f64::from(rate) / f64::from(RATE);
    let cut = (1.0 / step).min(1.0) as f32;

    (0..(side.len() as f64 / step) as usize)
        .map(|index| {
            let place = index as f64 * step;
            let middle = place as isize;

            (middle - REACH + 1..=middle + REACH)
                .filter_map(|near| {
                    let sample = side.get(usize::try_from(near).ok()?)?;

                    let far = (place - near as f64) as f32;
                    let turn = far * cut * TAU / 2.0;
                    let wave = if turn.abs() < 1e-4 { 1.0 } else { turn.sin() / turn };
                    let window = (far / REACH as f32 * TAU / 4.0).cos().powi(2);

                    Some(sample * wave * window * cut)
                })
                .sum()
        })
        .collect()
}

pub fn play(sound: Sound) {
    if sound != Sound::Off {
        start(move || made(sound));
    }
}

/// For a timer that is over. It is heard whatever the settings for notifications are.
pub fn alarm() {
    start(ringing);
}

fn start(make: impl FnOnce() -> Vec<f32> + Send + 'static) {
    std::thread::spawn(move || {
        PLAYING.fetch_add(1, Ordering::Relaxed);

        let _ = send(&make());

        PLAYING.fetch_sub(1, Ordering::Relaxed);
    });
}

/// Plays it to the end. None when there is no sound server, or when it does not answer.
fn send(samples: &[f32]) -> Option<()> {
    const PATIENCE: Duration = Duration::from_secs(3);

    let end = Instant::now() + PATIENCE + Duration::from_secs_f32(samples.len() as f32 / (RATE * 2) as f32);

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

    let spec = Spec { format: Format::FLOAT32NE, channels: 2, rate: RATE };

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

/// Something that is struck.
struct Voice {
    partials: &'static [Partial],
    /// Seconds until a tone is at its loudest. What starts slower sounds softer.
    rise: f32,
    /// How loud the mallet itself is.
    knock: f32,
    /// How far the two halves of a tone are apart in Hz, which makes it shimmer.
    beat: f32,
}

const BELL: Voice = Voice { partials: &[(1.0, 1.0, 0.42), (2.0, 0.16, 0.22), (3.0, 0.05, 0.1), (4.2, 0.03, 0.05)], rise: 0.004, knock: 0.03, beat: 0.7 };

/// The tines of a kalimba, which have a short overtone that belongs to no chord.
const TINE: Voice = Voice { partials: &[(1.0, 1.0, 0.34), (2.0, 0.1, 0.2), (5.9, 0.07, 0.03)], rise: 0.0025, knock: 0.16, beat: 0.4 };

/// The bars of a marimba are cut so that their overtone is two octaves up.
const BAR: Voice = Voice { partials: &[(1.0, 1.0, 0.17), (4.0, 0.2, 0.045), (9.8, 0.05, 0.012)], rise: 0.0025, knock: 0.24, beat: 0.0 };

const GLASS: Voice = Voice { partials: &[(1.0, 1.0, 0.75), (2.32, 0.13, 0.3), (4.25, 0.045, 0.1)], rise: 0.012, knock: 0.0, beat: 1.3 };

/// No more than a breath of a tone, to lie under the others.
const AIR: Voice = Voice { partials: &[(1.0, 1.0, 0.4), (2.0, 0.12, 0.3)], rise: 0.09, knock: 0.0, beat: 0.9 };

/// One tone, so many seconds after the start, heard from the left at -1 and from the right at 1.
struct Tone {
    at: f32,
    pitch: f32,
    loud: f32,
    side: f32,
    voice: &'static Voice,
}

fn tone(voice: &'static Voice, at: f32, pitch: f32, loud: f32, side: f32) -> Tone {
    Tone { at, pitch, loud, side, voice }
}

fn made(sound: Sound) -> Vec<f32> {
    match sound {
        Sound::Off => Vec::new(),
        Sound::Bloom => mixed(0.3, &[
            tone(&AIR, 0.0, 329.63, 0.35, 0.0),
            tone(&BELL, 0.0, 659.26, 0.75, -0.35),
            tone(&BELL, 0.1, 987.77, 0.85, 0.3),
            tone(&BELL, 0.22, 1318.51, 0.6, -0.1),
        ]),
        Sound::Chime => mixed(0.28, &[tone(&BELL, 0.0, 783.99, 0.8, -0.3), tone(&BELL, 0.13, 1174.66, 1.0, 0.3)]),
        Sound::Kalimba => mixed(0.2, &[
            tone(&TINE, 0.0, 587.33, 0.9, -0.3),
            tone(&TINE, 0.1, 880.0, 0.8, 0.35),
            tone(&TINE, 0.2, 739.99, 0.75, -0.1),
            tone(&TINE, 0.34, 1174.66, 0.9, 0.15),
        ]),
        Sound::Wood => mixed(0.16, &[
            tone(&BAR, 0.0, 523.25, 0.8, -0.35),
            tone(&BAR, 0.09, 659.26, 0.9, 0.0),
            tone(&BAR, 0.18, 783.99, 1.0, 0.35),
        ]),
        Sound::Glass => mixed(0.32, &[tone(&GLASS, 0.0, 987.77, 1.0, -0.15), tone(&GLASS, 0.02, 1479.98, 0.45, 0.25)]),
        Sound::Pop => drops(),
        Sound::Knock => mixed(0.14, &[tone(&BAR, 0.0, 246.94, 0.8, -0.2), tone(&BAR, 0.12, 329.63, 1.0, 0.2)]),
        _ => recorded(sound).unwrap_or_else(|| made(Sound::default())),
    }
}

fn ringing() -> Vec<f32> {
    const TIMES: u8 = 4;
    const EVERY: f32 = 0.9;

    let tones: Vec<Tone> = (0..TIMES)
        .flat_map(|time| {
            let start = f32::from(time) * EVERY;

            [(0.0, 880.0, -0.3), (0.13, 1108.73, 0.0), (0.26, 1318.51, 0.3)].map(|(at, pitch, side)| tone(&BELL, start + at, pitch, 1.0, side))
        })
        .collect();

    mixed(0.25, &tones)
}

/// Both sides of a sound.
type Sides = [Vec<f32>; 2];

fn silence(seconds: f32) -> Sides {
    let long = (seconds * RATE as f32) as usize;

    [vec![0.0; long], vec![0.0; long]]
}

/// How loud it is on both sides.
fn panned(side: f32) -> [f32; 2] {
    let turn = (side + 1.0) * TAU / 16.0;

    [turn.cos(), turn.sin()]
}

/// The tones in a room, which gives back this much of them.
fn mixed(room: f32, tones: &[Tone]) -> Vec<f32> {
    // by then a tone is a thousand times quieter
    const GONE: f32 = 7.0;

    let ends = tones.iter().flat_map(|tone| tone.voice.partials.iter().map(|(.., fades)| tone.at + tone.voice.rise + fades * GONE));

    let mut sides = silence(ends.fold(0.0, f32::max));

    // where in its turn each part begins does not matter, but it has to be the same every time
    let mut chance = Chance(1);

    for Tone { at, pitch, loud, side, voice } in tones {
        let shares = panned(*side);

        let mut thud = 0.0;

        for index in (at * RATE as f32) as usize..sides[0].len() {
            let time = index as f32 / RATE as f32 - at;

            let sum: f32 = voice
                .partials
                .iter()
                .map(|(ratio, part, fades)| {
                    let wave = |hertz: f32| (time * hertz % 1.0 * TAU).sin();

                    let (low, high) = (pitch * ratio - voice.beat / 2.0, pitch * ratio + voice.beat / 2.0);

                    (wave(low) + wave(high)) / 2.0 * part * (-time / fades).exp()
                })
                .sum();

            // the mallet is a short dull noise
            if voice.knock > 0.0 && time < 0.04 {
                thud += (chance.next() - thud) * 0.16;
            } else {
                thud = 0.0;
            }

            let sample = (sum + thud * voice.knock * 4.0 * (-time / 0.006).exp()) * loud * risen(time, voice.rise);

            for (side, share) in sides.iter_mut().zip(shares) {
                side[index] += sample * share;
            }
        }
    }

    finished(echoed(sides, room))
}

/// Two bubbles in water. A bubble gets higher while it goes away.
fn drops() -> Vec<f32> {
    let mut sides = silence(0.5);

    for (at, low, climbs, fades, loud, side) in [(0.0, 540.0, 9.0, 0.045, 1.0, -0.25), (0.105, 860.0, 7.0, 0.038, 0.7, 0.3)] {
        let shares = panned(side);

        let mut turn = 0.0;

        for index in (at * RATE as f32) as usize..sides[0].len() {
            let time = index as f32 / RATE as f32 - at;

            // it stops climbing when there is nothing left of it
            turn += low * (1.0 + climbs * time.min(0.16)) / RATE as f32;

            let sample = ((turn * TAU).sin() + 0.12 * (turn * 2.0 * TAU).sin()) * loud * risen(time, 0.005) * (-time / fades).exp();

            for (side, share) in sides.iter_mut().zip(shares) {
                side[index] += sample * share;
            }
        }
    }

    finished(echoed(sides, 0.3))
}

/// A tone that began at full strength would click.
fn risen(time: f32, rise: f32) -> f32 {
    let part = (time / rise).clamp(0.0, 1.0);

    part * part * (3.0 - 2.0 * part)
}

/// Even noise from -1 to 1.
struct Chance(u32);

impl Chance {
    fn next(&mut self) -> f32 {
        // xorshift
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;

        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// Puts a sound into a small room, after Schroeder: walls that give it back again and again, each
/// time duller, and two steps that blur what they give back.
fn echoed(dry: Sides, much: f32) -> Sides {
    /// Seconds until the room is silent again, and until it answers at all.
    const TAIL: f32 = 0.75;
    const FIRST: f32 = 0.011;

    const WALLS: [f32; 4] = [0.0297, 0.0371, 0.0411, 0.0437];
    const BLURS: [f32; 2] = [0.005, 0.0017];

    let samples = |seconds: f32| (seconds * RATE as f32) as usize;

    let long = dry[0].len() + samples(TAIL);

    let from = |index: usize| {
        index.checked_sub(samples(FIRST)).and_then(|index| Some((dry[0].get(index)? + dry[1].get(index)?) / 2.0)).unwrap_or(0.0)
    };

    // the walls are a little further on one side, so the two do not hear the same
    [0.0, 0.0007].map(|further| {
        let mut wet = vec![0.0; long];

        for wall in WALLS {
            let wall = wall + further;

            let back = 0.001_f32.powf(wall / TAIL);

            let mut line = vec![0.0; samples(wall)];
            let mut dull = 0.0;

            for (index, wet) in wet.iter_mut().enumerate() {
                let place = index % line.len();
                let heard = line[place];

                dull += (heard - dull) * 0.55;
                line[place] = from(index) + dull * back;

                *wet += heard / WALLS.len() as f32;
            }
        }

        for blur in BLURS {
            const KEPT: f32 = 0.6;

            let mut line = vec![0.0; samples(blur + further / 4.0)];

            for (index, wet) in wet.iter_mut().enumerate() {
                let place = index % line.len();
                let heard = line[place];

                line[place] = *wet + heard * KEPT;
                *wet = heard - *wet * KEPT;
            }
        }

        wet
    })
    .into_iter()
    .zip(dry)
    .map(|(wet, dry)| wet.into_iter().enumerate().map(|(index, wet)| wet * much * 2.0 + dry.get(index).copied().unwrap_or(0.0)).collect())
    .collect::<Vec<Vec<f32>>>()
    .try_into()
    .unwrap_or_else(|_| silence(0.0))
}

/// As loud as the others, whatever it is made of, with both sides in turns as the server wants them.
fn finished(sides: Sides) -> Vec<f32> {
    /// What the ear puts together into one loudness, in seconds.
    const HEARD: f32 = 0.06;

    /// Low tones seem quieter than they are.
    const LOW: f32 = 500.0;

    let window = (HEARD * RATE as f32) as usize;
    let less = 1.0 - (-TAU * LOW / RATE as f32).exp();

    let mut low = [0.0; 2];
    let mut strengths = Vec::new();

    for (index, (left, right)) in sides[0].iter().zip(&sides[1]).enumerate() {
        if index % window == 0 {
            strengths.push(0.0);
        }

        for (low, sample) in low.iter_mut().zip([left, right]) {
            *low += (sample - *low) * less;

            if let Some(strength) = strengths.last_mut() {
                *strength += (sample - *low).powi(2) / (window * 2) as f32;
            }
        }
    }

    let loudest = strengths.into_iter().fold(0.0_f32, f32::max).sqrt().max(f32::EPSILON);
    let most = sides.iter().flatten().fold(0.0_f32, |most, sample| most.max(sample.abs())).max(f32::EPSILON);

    let gain = (LOUD / loudest).min(PEAK / most);

    // the very end is let down to nothing
    let (long, end) = (sides[0].len(), (0.05 * RATE as f32) as usize);

    let [left, right] = sides;

    left.into_iter()
        .zip(right)
        .enumerate()
        .flat_map(|(index, (left, right))| {
            let gain = gain * ((long - index) as f32 / end as f32).min(1.0);

            [left * gain, right * gain]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<(String, Vec<f32>)> {
        let sounds = names().into_iter().filter(|(sound, _)| *sound != Sound::Off).map(|(sound, _)| (format!("{sound:?}"), made(sound)));

        sounds.chain([(String::from("alarm"), ringing())]).collect()
    }

    #[test]
    fn sounds_start_and_end_quietly() {
        for (name, samples) in all() {
            let most = samples.iter().fold(0.0_f32, |most, sample| most.max(sample.abs()));

            assert!(samples.iter().all(|sample| sample.is_finite()), "{name} is broken");
            assert!((0.15..=PEAK + 1e-4).contains(&most), "{name} is {most} loud");
            assert!(samples[0].abs() < 1e-3 && samples[1].abs() < 1e-3, "{name} starts with a click");
            assert!(samples[samples.len() - 96..].iter().all(|sample| sample.abs() < 0.002), "{name} is cut off");
            assert!(samples.len() < RATE as usize * 2 * 8, "{name} is too long");
        }
    }

    #[test]
    fn a_sound_does_not_jump() {
        let recorded: Vec<String> = names().iter().filter(|(sound, _)| file_of(*sound).is_some()).map(|(sound, _)| format!("{sound:?}")).collect();

        for (name, samples) in all().into_iter().filter(|(name, _)| !recorded.contains(name)) {
            let sides = [0, 1].map(|side| samples.iter().skip(side).step_by(2).copied().collect::<Vec<f32>>());

            for side in sides {
                let step = side.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);

                // the highest part that is worth hearing goes from one end to the other in more steps than that
                assert!(step < 0.25, "{name} jumps by {step}");
            }
        }
    }

    #[test]
    fn another_rate_keeps_the_pitch() {
        let wave = |rate: u32| -> Vec<f32> { (0..rate / 4).map(|index| (index as f32 / rate as f32 * 440.0 * TAU).sin()).collect() };

        let (turned, wanted) = (stretched(&wave(44_100), 44_100), wave(RATE));

        assert!(turned.len().abs_diff(wanted.len()) <= 1);

        for index in 100..turned.len() - 100 {
            assert!((turned[index] - wanted[index]).abs() < 0.01, "{index}: {} for {}", turned[index], wanted[index]);
        }
    }

    #[test]
    fn a_sound_that_is_not_installed_is_not_offered() {
        for (sound, _) in names() {
            assert!(file_of(sound).is_none() || recorded(sound).is_some(), "{sound:?} cannot be read");
        }

        assert!(names().len() >= 8);
    }

    #[test]
    #[ignore = "writes files"]
    fn saved() {
        let folder = PathBuf::from(std::env::var("SOUNDS").unwrap());

        for (name, samples) in all() {
            let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();

            std::fs::write(folder.join(format!("{name}.f32")), bytes).unwrap();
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

        let played = send(&made(Sound::Bloom)).is_some();

        println!("played: {played}, after {:?}", start.elapsed());
    }
}
