//! Sound outputs, inputs and the programs playing sound. Only read while the sound page is open.

use std::any::TypeId;
use std::time::Duration;

use amane::{Service, Watch};
use serde_json::Value;

use super::quote;
use crate::panels::control::{self, Control, Page};
use crate::services::held::shared;
use crate::state::Panels;

#[derive(Clone, PartialEq, Default)]
pub struct Device {
    pub name: String,
    pub label: String,
    pub current: bool,
}

#[derive(Clone, PartialEq, Default)]
pub struct Stream {
    pub id: u64,
    pub label: String,
    /// From 0 to 1.
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, PartialEq, Default)]
pub struct Devices {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub streams: Vec<Stream>,
}

shared!(Devices);

impl Service for Devices {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let news = Watch::new([TypeId::of::<Panels>(), TypeId::of::<Control>()]);

        loop {
            if !control::shows(Page::Sound) {
                news.wait(None);

                continue;
            }

            let fresh = read();

            if *Self::read() != fresh {
                *Self::write() = fresh;
            }

            std::thread::sleep(Duration::from_millis(700));
        }
    }
}

fn read() -> Devices {
    let ask = |what: &str| {
        serde_json::from_str::<Value>(&amane::output(&format!("LC_ALL=C pactl -f json {what}"))).unwrap_or_default()
    };

    let info = ask("info");

    Devices {
        outputs: devices(&ask("list sinks"), &info["default_sink_name"]),
        inputs: devices(&ask("list sources"), &info["default_source_name"]),
        streams: streams(&ask("list sink-inputs")),
    }
}

fn devices(answer: &Value, current: &Value) -> Vec<Device> {
    answer
        .as_array()
        .into_iter()
        .flatten()
        // a monitor is an output listening to itself
        .filter(|device| !device["name"].as_str().unwrap_or("").ends_with(".monitor"))
        .map(|device| Device {
            name: String::from(device["name"].as_str().unwrap_or("")),
            label: String::from(device["description"].as_str().unwrap_or("")),
            current: device["name"] == *current,
        })
        .collect()
}

fn streams(answer: &Value) -> Vec<Stream> {
    answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|stream| {
            let channel = stream["volume"].as_object()?.values().next()?;

            let properties = &stream["properties"];

            let label = properties["application.name"].as_str().or(properties["media.name"].as_str())?;

            Some(Stream {
                id: stream["index"].as_u64()?,
                label: String::from(label),
                volume: channel["value"].as_f64()? as f32 / 65_536.0,
                muted: stream["mute"] == true,
            })
        })
        .collect()
}

pub fn use_output(name: &str) {
    amane::spawn(&format!("pactl set-default-sink {}", quote(name)));
}

pub fn use_input(name: &str) {
    amane::spawn(&format!("pactl set-default-source {}", quote(name)));
}

pub fn set_stream(id: u64, volume: f32) {
    amane::spawn(&format!("pactl set-sink-input-volume {id} {}%", (volume.clamp(0.0, 1.0) * 100.0).round()));
}
