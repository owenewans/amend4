//! What is being shown to other programs right now. Only niri tells.

use amane::Service;
use serde_json::Value;

use super::windows::text;
use crate::services::held::shared;

#[derive(Clone, PartialEq, Debug)]
pub struct Cast {
    pub stream: String,
    /// What several of them belong to, and what they are ended by.
    pub session: String,
}

#[derive(Default)]
pub struct Casts {
    pub list: Vec<Cast>,
}

shared!(Casts);

impl Service for Casts {
    fn new() -> Self {
        Self::default()
    }

    /// Whoever follows the windows tells about these too.
    fn listen() {}
}

impl Casts {
    /// Takes an event of niri, if it is about these.
    pub fn hear(event: &str) {
        if !event.starts_with("{\"Cast") {
            return;
        }

        let Ok(event) = serde_json::from_str::<Value>(event) else {
            return;
        };

        let mut list = Self::read().list.clone();

        after(&mut list, &event);

        if list != Self::read().list {
            Self::write().list = list;
        }
    }

    /// Ends all of them.
    pub fn stop() {
        for cast in &Self::read().list {
            amane::spawn(&format!("niri msg action stop-cast --session-id {}", super::quote(&cast.session)));
        }
    }
}

fn after(list: &mut Vec<Cast>, event: &Value) {
    // programs that copy the screen by themselves cannot be stopped, and our own recordings are among them
    let known = |cast: &Value| {
        (cast["kind"] == "PipeWire").then(|| Cast { stream: text(&cast["stream_id"]), session: text(&cast["session_id"]) })
    };

    if let Some(all) = event["CastsChanged"]["casts"].as_array() {
        *list = all.iter().filter_map(known).collect();
    }

    if let Some(cast) = known(&event["CastStartedOrChanged"]["cast"])
        && !list.contains(&cast)
    {
        list.push(cast);
    }

    let ended = &event["CastStopped"]["stream_id"];

    if !ended.is_null() {
        let ended = text(ended);

        list.retain(|cast| cast.stream != ended);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn casts_come_and_go() {
        let mut list = Vec::new();

        let cast = |stream: u64, kind: &str| json!({"stream_id": stream, "session_id": 7, "kind": kind, "is_active": true});

        after(&mut list, &json!({"CastsChanged": {"casts": [cast(1, "PipeWire"), cast(2, "WlrScreencopy")]}}));
        after(&mut list, &json!({"CastStartedOrChanged": {"cast": cast(3, "PipeWire")}}));
        after(&mut list, &json!({"CastStartedOrChanged": {"cast": cast(3, "PipeWire")}}));

        assert_eq!(list.iter().map(|cast| cast.stream.as_str()).collect::<Vec<_>>(), ["1", "3"]);

        after(&mut list, &json!({"CastStopped": {"stream_id": 1}}));

        assert_eq!(list, [Cast { stream: String::from("3"), session: String::from("7") }]);
    }
}
