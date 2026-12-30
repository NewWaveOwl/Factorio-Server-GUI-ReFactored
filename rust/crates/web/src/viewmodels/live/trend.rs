//! One session of process readings. No interpolation over stale intervals.
use serde_json::Value;
use std::{collections::VecDeque, fmt::Write};

const WINDOW: u64 = 600_000;

#[derive(Default)]
pub struct Trend {
    samples: VecDeque<(u64, [Option<f64>; 2])>,
}

impl Trend {
    pub fn record(&mut self, status: &Value) {
        let Some(now) = status["sampled_ms"].as_u64() else {
            return;
        };
        if status["state"] != "running" {
            self.samples.clear();
            return;
        }
        let values = [
            status["cpu_percent"].as_f64(),
            status["memory_mib"].as_f64(),
        ];
        if self.samples.back().is_some_and(|(ts, _)| now < ts + 1000) {
            return;
        }
        while self
            .samples
            .front()
            .is_some_and(|(ts, _)| now.saturating_sub(*ts) > WINDOW)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((now, values));
    }

    pub fn paths(&self) -> ([String; 2], f64) {
        let memory = self
            .samples
            .iter()
            .filter_map(|(_, v)| v[1])
            .fold(1., f64::max);
        let mut paths: [String; 2] = Default::default();
        let Some(&(now, _)) = self.samples.back() else {
            return (paths, memory);
        };
        let mut last = [None; 2];
        for &(ts, values) in &self.samples {
            for (i, value) in values.into_iter().enumerate() {
                let Some(value) = value else {
                    last[i] = None;
                    continue;
                };
                let x = (WINDOW - (now - ts)) as f64 / 1000.;
                let y = 100. - (value / [100., memory][i] * 100.).clamp(0., 100.);
                let op = if last[i].is_some_and(|prev: u64| ts - prev <= 6000) {
                    'L'
                } else {
                    'M'
                };
                let _ = write!(paths[i], "{op}{x:.1} {y:.2} ");
                last[i] = Some(ts);
            }
        }
        (paths, memory)
    }
}

#[test]
fn bounded_session_trend_breaks_at_gaps() {
    let mut trend = Trend::default();
    for ms in [0, 1000, 2000, 9000, 601000] {
        trend.record(&serde_json::json!({"sampled_ms":ms,"state":"running","memory_mib":64}));
    }
    let ([cpu, ram], peak) = trend.paths();
    assert_eq!(peak, 64.);
    assert!(cpu.is_empty());
    assert_eq!(ram.matches('M').count(), 3);
    assert_eq!(ram.matches('L').count(), 1);
    trend.record(&serde_json::json!({"sampled_ms":602000,"state":"stale"}));
    assert!(trend.paths().0[1].is_empty());
}
