//! Trusted local bindings, configured before serving. Browsers can never choose
//! paths, change bindings or cause the worker to poll a new source.
use super::{
    Error, HELP, Result,
    store::{self, Store},
};
use serde_json::Value;
use sqlx::ConnectOptions;
use std::{
    collections::HashMap,
    ffi::OsString,
    path::Path,
    time::{Duration, SystemTime},
};
use telemetry::{FRESH, History, Source};
use tokio::sync::watch;

type Reading = Option<(SystemTime, Value)>;

#[derive(Default)]
pub struct Reports(HashMap<String, watch::Receiver<Reading>>);

struct Binding {
    id: String,
    generation: i64,
    source: Source,
    updates: watch::Sender<Reading>,
    last: SystemTime,
}

impl Reports {
    pub async fn start<'a>(
        store: &Store,
        dir: &Path,
        mut args: &'a [OsString],
    ) -> Result<(Self, &'a [OsString])> {
        let mut reports = Self::default();
        let mut bindings: Vec<Binding> = Vec::new();
        while let [flag, id, run, path, rest @ ..] = args {
            if flag != "--telemetry" {
                break;
            }
            let id = id
                .to_str()
                .filter(|id| store.instances.contains_key(*id))
                .ok_or(Error::invalid(HELP))?
                .to_owned();
            let generation = run
                .to_str()
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|n| *n > 0)
                .ok_or(Error::invalid(HELP))?;
            let source = Source::open(Path::new(path))?;
            if reports.0.contains_key(&id) || bindings.iter().any(|b| b.source.same(&source)) {
                return Err(Error::invalid("Duplicate telemetry binding"));
            }
            let (updates, reader) = watch::channel(None);
            reports.0.insert(id.clone(), reader);
            bindings.push(Binding {
                id,
                generation,
                source,
                updates,
                // A pre-existing file may belong to a previous launch.
                last: SystemTime::now(),
            });
            args = rest;
        }
        if !bindings.is_empty() {
            let db = store::options(dir).connect().await?;
            let history = History::open(db).await?;
            tokio::spawn(collect(history, bindings));
        }
        Ok((reports, args))
    }

    pub fn get(&self, id: &str) -> Option<Value> {
        let current = self.0.get(id)?.borrow();
        let (modified, report) = current.as_ref()?;
        // A heartbeat can carry the same file several times. Give the client
        // only the remainder of its lifetime, independent of clock offsets.
        let remaining = FRESH.checked_sub(modified.elapsed().ok()?)?.as_millis() as u64;
        if remaining == 0 {
            return None;
        }
        let mut report = report.clone();
        report["remaining_ms"] = remaining.into();
        Some(report)
    }
}

async fn collect(mut history: History, mut bindings: Vec<Binding>) {
    let mut poll = tokio::time::interval(Duration::from_secs(1));
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        poll.tick().await;
        for b in &mut bindings {
            if b.updates.is_closed() {
                return;
            }
            let Some((frame, modified)) = b.source.read() else {
                b.updates.send_replace(None);
                continue;
            };
            if modified <= b.last {
                continue;
            }
            match history.ingest(&b.id, b.generation, frame).await {
                Ok(Some(value)) => {
                    b.last = modified;
                    b.updates.send_replace(Some((modified, value)));
                }
                _ => {
                    b.updates.send_replace(None);
                }
            }
        }
    }
}
