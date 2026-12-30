//! Trusted local bindings, configured before serving. Browsers can never choose
//! paths, change bindings or cause the worker to poll a new source.
use super::{
    Error, HELP, Result,
    runtime::Runtime,
    store::{self, Store},
};
use serde_json::Value;
use sqlx::ConnectOptions;
use std::{
    collections::HashMap,
    ffi::OsString,
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};
use telemetry::{FRESH, History, Source};
use tokio::sync::watch;

type Reading = Option<(SystemTime, Option<String>, Value)>;

struct Channel {
    runtime: Option<Arc<Runtime>>,
    reader: watch::Receiver<Reading>,
}

#[derive(Default)]
pub struct Reports(HashMap<String, Channel>);

struct Binding {
    id: String,
    generation: i64,
    runtime: Option<Arc<Runtime>>,
    launch: Option<String>,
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
        while let [flag, id, options @ ..] = args {
            if flag != "--telemetry" && flag != "--runtime" {
                break;
            }
            let id = id
                .to_str()
                .filter(|id| store.instances.contains_key(*id))
                .ok_or(Error::invalid(HELP))?
                .to_owned();
            let (generation, source, runtime, rest) = match options {
                [run, path, rest @ ..] if flag == "--telemetry" => {
                    let generation = run
                        .to_str()
                        .and_then(|s| s.parse::<i64>().ok())
                        .filter(|n| *n > 0)
                        .ok_or(Error::invalid(HELP))?;
                    (generation, Source::open(Path::new(path))?, None, rest)
                }
                [path, rest @ ..] if flag == "--runtime" => {
                    let (owner, source) = Runtime::open(Path::new(path), &id)?;
                    (0, source, Some(Arc::new(owner)), rest)
                }
                _ => return Err(Error::invalid(HELP)),
            };
            if reports.0.contains_key(&id) || bindings.iter().any(|b| b.source.same(&source)) {
                return Err(Error::invalid("Duplicate telemetry binding"));
            }
            let (updates, reader) = watch::channel(None);
            reports.0.insert(
                id.clone(),
                Channel {
                    runtime: runtime.clone(),
                    reader,
                },
            );
            bindings.push(Binding {
                id,
                generation,
                runtime,
                launch: None,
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

    pub fn attach(&self, id: &str, sampled: SystemTime, status: &mut Value) {
        let Some(channel) = self.0.get(id) else {
            return;
        };
        let mut launch = None;
        if let Some(owner) = &channel.runtime {
            *status = serde_json::json!({"state":"stale","source":"rust-runtime"});
            let Some(live) = owner.status(id, sampled) else {
                return;
            };
            status["state"] = live.state.into();
            status["age"] = live.age.into();
            if live.state != "running" {
                return;
            }
            if let Some(memory) = live.memory_mib {
                status["memory_mib"] = memory.into();
            }
            launch = live.launch;
        }
        if let Some(report) = channel.fresh(sampled, &launch) {
            if channel.runtime.is_some()
                && let Some(players) = report["players"].as_array()
            {
                status["players"] = players.len().into();
                status["players_source"] = "telemetry".into();
            }
            status["telemetry"] = report;
        }
    }
}

impl Channel {
    fn fresh(&self, sampled: SystemTime, launch: &Option<String>) -> Option<Value> {
        let current = self.reader.borrow();
        let (modified, owner, report) = current.as_ref()?;
        if launch != owner {
            return None;
        }
        // sampled_ms + remaining_ms is the original file's expiry on every delivery.
        let age = sampled.duration_since(*modified).ok()?;
        let remaining = FRESH.checked_sub(age)?.as_millis() as u64;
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
            if let Some(runtime) = &b.runtime {
                let Some(launch) = runtime.running(&b.id) else {
                    b.updates.send_replace(None);
                    b.last = SystemTime::now();
                    continue;
                };
                if b.launch.as_ref() != Some(&launch) {
                    b.updates.send_replace(None);
                    let Ok(generation) = history.generation(&b.id, &launch).await else {
                        continue;
                    };
                    b.generation = generation;
                    b.launch = Some(launch);
                    b.last = SystemTime::now();
                    continue;
                }
            }
            let Some((frame, modified)) = b.source.read() else {
                b.updates.send_replace(None);
                continue;
            };
            if modified <= b.last {
                continue;
            }
            if let Some(runtime) = &b.runtime
                && runtime.running(&b.id) != b.launch
            {
                continue;
            }
            match history.ingest(&b.id, b.generation, frame).await {
                Ok(Some(value)) => {
                    b.last = modified;
                    b.updates
                        .send_replace(Some((modified, b.launch.clone(), value)));
                }
                _ => {
                    b.updates.send_replace(None);
                }
            }
        }
    }
}
