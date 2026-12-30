//! Loudness in a few frequency bands, from what the speakers are playing.

use std::any::TypeId;
use std::f32::consts::TAU;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use amane::{Service, Watch};

use crate::config::{BarItem, Settings};
use crate::services::held::shared;
use crate::state::Panels;

use super::player::Media;

pub const BANDS: usize = 20;

const RATE: f32 = 22_050.0;

// about thirty readings a second
const SAMPLES: usize = 735;

#[derive(Default)]
pub struct Visualizer {
    pub bands: [f32; BANDS],
}

shared!(Visualizer);

impl Service for Visualizer {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        if !super::has("parec") {
            return;
        }

        let news = Watch::new([TypeId::of::<Settings>(), TypeId::of::<Panels>(), TypeId::of::<Media>()]);

        loop {
            if wanted() {
                follow();

                Self::write().bands = [0.0; BANDS];

                // when the recorder ended by itself, the next one would do so as well
                std::thread::sleep(Duration::from_millis(500));
            } else {
                news.wait(None);
            }
        }
    }
}

fn wanted() -> bool {
    let bar = Settings::read().config.bar.clone();

    let shown = [bar.left, bar.center, bar.right].concat().contains(&BarItem::Visualizer)
        || crate::state::Panels::read().is_open(crate::state::Panel::Media);

    shown && Media::read().playing()
}

struct Recorder(Child);

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn follow() {
    let recorder = Command::new("parec")
        .args(["-d", "@DEFAULT_MONITOR@", "--raw", "--format=s16le", "--channels=1", "--rate=22050", "--latency-msec=30"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();

    let Ok(mut recorder) = recorder.map(Recorder) else {
        return;
    };

    let Some(mut sound) = recorder.0.stdout.take() else {
        return;
    };

    let mut bytes = [0; SAMPLES * 2];
    let mut bands = [0.0_f32; BANDS];
    let mut round = 0_u32;

    while sound.read_exact(&mut bytes).is_ok() {
        round += 1;

        // looking at the settings and the player every frame would be a waste
        if round % 15 == 0 && !wanted() {
            return;
        }

        let samples: Vec<f32> =
            bytes.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0).collect();

        for (index, band) in bands.iter_mut().enumerate() {
            let level = loudness(&samples, frequency(index));

            // up at once, down slowly
            *band = if level > *band { level } else { *band * 0.82 + level * 0.18 };
        }

        // steps too small to see would redraw the bar thirty times a second through a silence
        let seen = bands.map(|band| (band * 32.0).round() / 32.0);

        if seen != Visualizer::read().bands {
            Visualizer::write().bands = seen;
        }
    }
}

// spaced the way we hear, from 60 Hz to 8 kHz
fn frequency(band: usize) -> f32 {
    60.0 * (8000.0_f32 / 60.0).powf(band as f32 / (BANDS - 1) as f32)
}

/// How strong one frequency is, from 0 to 1, with the Goertzel algorithm.
fn loudness(samples: &[f32], frequency: f32) -> f32 {
    let factor = 2.0 * (TAU * frequency / RATE).cos();

    let (mut last, mut before) = (0.0_f32, 0.0_f32);

    let count = samples.len() as f32;

    for (index, sample) in samples.iter().enumerate() {
        let window = 0.5 - 0.5 * (TAU * index as f32 / count).cos();

        (last, before) = (sample * window + factor * last - before, last);
    }

    let power = (last * last + before * before - factor * last * before).max(0.0).sqrt() * 4.0 / count;

    // decibels, with -60 dB as silence
    ((20.0 * power.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_loudest_in_its_own_band() {
        let tone = frequency(10);

        let samples: Vec<f32> = (0..SAMPLES).map(|index| (TAU * tone * index as f32 / RATE).sin()).collect();

        let levels: Vec<f32> = (0..BANDS).map(|band| loudness(&samples, frequency(band))).collect();

        let loudest = levels.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;

        assert_eq!(loudest, 10);
        assert!(levels[10] > 0.95 && levels[0] < 0.4, "{levels:?}");
    }
}
