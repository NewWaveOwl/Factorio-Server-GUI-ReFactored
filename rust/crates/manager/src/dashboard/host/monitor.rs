//! One poll per hosted game, regardless of the number of dashboard clients.
use super::*;
use std::time::{Instant, SystemTime};
use telemetry::{FRESH, Source};

#[derive(Default)]
struct Sample {
    generation: u64,
    observed: Option<Instant>,
    cpu: Option<u64>,
    metrics: Value,
    frame: Option<(SystemTime, Value)>,
    ups: Option<f64>,
    since: Option<SystemTime>,
}

pub(super) struct Monitor {
    cap: u32,
    sample: Mutex<Sample>,
}

impl Monitor {
    pub fn new(cap: u32) -> Self {
        Self {
            cap,
            sample: Mutex::default(),
        }
    }
    pub fn reset(&self) {
        let mut s = self.sample.lock().unwrap();
        *s = Sample {
            generation: s.generation + 1,
            since: Some(SystemTime::now()),
            ..Default::default()
        };
    }
    pub fn attach(&self, status: &mut Value) {
        let s = self.sample.lock().unwrap();
        status["memory_limit_mib"] = self.cap.into();
        if s.observed.is_none_or(|at| at.elapsed() >= FRESH) {
            return;
        }
        for (k, v) in s.metrics.as_object().into_iter().flatten() {
            status[k] = v.clone()
        }
        if let Some((time, report)) = &s.frame
            && let Ok(age) = time.elapsed()
            && age < FRESH
        {
            status["telemetry"] = report.clone();
            status["telemetry"]["remaining_ms"] = json!((FRESH - age).as_millis());
            status["ups"] = json!(s.ups);
            status["ups_source"] = "telemetry".into();
        }
    }
}

impl Sample {
    fn record(&mut self, probe: &server_runtime::game::Probe, at: Instant, online: Option<u32>) {
        let current = probe.resources;
        let cpu = self.observed.zip(self.cpu).and_then(|(prev, n)| {
            let dt = at.duration_since(prev);
            if dt.is_zero() || dt > FRESH {
                return None;
            }
            let used = current.cpu_nanos?.checked_sub(n)? as f64;
            let cores = std::thread::available_parallelism().ok()?.get() as f64;
            Some(
                (used * 1000. / dt.as_nanos() as f64 / cores)
                    .round()
                    .min(1000.)
                    / 10.,
            )
        });
        self.metrics = json!({"memory_mib":current.resident_bytes.map(|b|b.div_ceil(1048576)),
            "cpu_percent":cpu,"uptime_seconds":probe.uptime.as_secs(),"players":online,"players_source":"rcon"});
        self.observed = Some(at);
        self.cpu = current.cpu_nanos;
    }
    fn update_frame(&mut self, mut frame: Value, time: SystemTime) {
        if self.since.is_none_or(|start| time <= start)
            || self.frame.as_ref().is_some_and(|(at, _)| time <= *at)
        {
            return;
        }
        self.ups = self.frame.as_ref().and_then(|(at, last)| {
            let elapsed = time.duration_since(*at).ok()?;
            if elapsed > FRESH || last["world"] != frame["world"] {
                return None;
            }
            let ticks = frame["tick"]
                .as_u64()?
                .checked_sub(last["tick"].as_u64()?)?;
            Some((ticks as f64 * 10. / elapsed.as_secs_f64()).round() / 10.)
        });
        frame["generation"] = self.generation.into();
        self.frame = Some((time, frame));
    }
}

pub(super) fn start(host: &Arc<Host>) {
    let weak = Arc::downgrade(host);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let Some(host) = weak.upgrade() else { break };
            let (probe, generation) = {
                let activity = host.activity.lock().unwrap();
                if matches!(
                    activity.pending.as_deref(),
                    Some("start" | "restart" | "stop" | "retry" | "save" | "backup" | "switch")
                ) {
                    continue;
                }
                let Ok(probe) = host.fleet.probe(&host.id) else {
                    continue;
                };
                (probe, host.monitor.sample.lock().unwrap().generation)
            };
            let at = Instant::now();
            let players = probe.online();
            let frame = files::directory(&host.root, "game/script-output")
                .ok()
                .and_then(|dir| Source::open(&dir).ok()?.read());
            let mut s = host.monitor.sample.lock().unwrap();
            if s.generation != generation {
                continue;
            }
            s.record(&probe, at, players);
            if let Some((frame, modified)) = frame
                && let Ok(report) = serde_json::to_value(frame)
            {
                s.update_frame(report, modified);
            }
        }
    });
}
