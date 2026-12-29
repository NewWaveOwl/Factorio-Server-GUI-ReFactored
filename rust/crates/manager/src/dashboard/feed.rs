use crate::inspect::files;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{io::Read, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Process {
    Running,
    Stopped,
    Starting,
    Stopping,
    Unknown,
}

#[derive(Serialize, Deserialize)]
struct Frame {
    schema: u8,
    instance: String,
    source: String,
    generation: u64,
    sequence: u64,
    observed_at: u64,
    state: Process,
    players: Option<u32>,
    ups: Option<f32>,
    cpu_percent: Option<f32>,
    memory_mib: Option<u64>,
}

#[derive(Default)]
pub struct Feed {
    last: Option<Frame>,
    received: u64,
}

impl Feed {
    fn accept(&mut self, frame: Frame, id: &str, now: u64) {
        if frame.schema != 1
            || frame.instance != id
            || frame.source != "go-preview"
            || frame.observed_at > now
            || frame.sequence == 0
            || frame.generation == 0
            || frame
                .cpu_percent
                .is_some_and(|n| !(0.0..=100.0).contains(&n))
            || frame.ups.is_some_and(|n| !n.is_finite() || n < 0.)
        {
            return;
        }
        // The publication file is always a full snapshot. Even after a gap,
        // no partial event can be applied to the preceding generation.
        if self.last.as_ref().is_some_and(|old| {
            (frame.generation, frame.sequence) <= (old.generation, old.sequence)
                || frame.observed_at < old.observed_at
        }) {
            return;
        }
        self.received = now;
        self.last = Some(frame);
    }

    pub fn status(&mut self, dir: Option<&Path>, id: &str, now: u64) -> Value {
        if let Some(dir) = dir
            && let Ok(path) = files::file(dir, &format!("{id}.json"), "unavailable")
            && let Ok(file) = std::fs::File::open(path)
            && file.metadata().is_ok_and(|meta| meta.len() <= 8192)
            && let Ok(frame) = serde_json::from_reader(file.take(8193))
        {
            self.accept(frame, id, now)
        }
        let Some(last) = &self.last else {
            return json!({"state":"unknown","source":"none"});
        };
        let age = now.saturating_sub(last.observed_at);
        let mut result = json!(last);
        result["age"] = json!(age);
        result["received_at"] = json!(self.received);
        if age >= 6 || now.saturating_sub(self.received) >= 6 {
            result["state"] = json!("stale")
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_generations_and_missed_heartbeats_never_report_stopped() {
        let mut feed = Feed::default();
        assert_eq!(feed.status(None, "a", 10)["state"], "unknown");
        for (id, generation, sequence) in [
            ("a", 2, 1),
            ("a", 2, 6),
            ("a", 1, 7),
            ("b", 3, 1),
            ("a", 2, 6),
        ] {
            feed.accept(
                Frame {
                    instance: id.into(),
                    schema: 1,
                    generation,
                    sequence,
                    observed_at: 10,
                    source: "go-preview".into(),
                    state: Process::Running,
                    players: None,
                    ups: None,
                    cpu_percent: None,
                    memory_mib: None,
                },
                "a",
                10,
            );
        }
        assert_eq!(feed.status(None, "a", 15)["sequence"], 6);
        assert_eq!(feed.status(None, "a", 16)["state"], "stale");
    }
}
