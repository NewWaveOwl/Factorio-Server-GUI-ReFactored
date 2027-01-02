//! Retain only the current world's discovery result, scoped to the initiating
//! session. Slow installations can take longer than a single browser request.
use super::*;
use std::time::Instant;

pub(super) struct Discovery {
    id: String,
    session: String,
    started: Instant,
    stage: &'static str,
    result: Option<Result<Value>>,
}

impl Discovery {
    pub(super) fn progress(&self) -> Value {
        json!({"stage":self.stage,"seconds":self.started.elapsed().as_secs()})
    }
}

impl Host {
    pub fn start_discovery(
        self: &Arc<Self>,
        ticket: ticket::Ticket,
        session: String,
        data: Value,
    ) -> String {
        let id = crypto::token();
        self.activity.lock().unwrap().discovery = Some(Discovery {
            id: id.clone(),
            session,
            started: Instant::now(),
            stage: "Checking server files",
            result: None,
        });
        let host = self.clone();
        tokio::task::spawn_blocking(move || {
            let result = host.world_job(&data).and_then(|job| match job {
                Job::Done(value) => Ok(value),
                Job::Register(_) => Err(Error::INTERNAL),
            });
            // The ticket excludes other jobs until the result is available.
            if let Some(job) = &mut host.activity.lock().unwrap().discovery {
                job.result = Some(result);
            }
            drop(ticket);
        });
        id
    }

    pub(super) fn discovery_stage(&self, stage: &'static str) {
        if let Some(job) = &mut self.activity.lock().unwrap().discovery {
            job.stage = stage;
        }
    }

    pub fn discovery_result(&self, session: &str, id: &str) -> Result<Value> {
        let activity = self.activity.lock().unwrap();
        let job = activity
            .discovery
            .as_ref()
            .filter(|job| job.session == session && job.id == id)
            .ok_or(Error(409, "Discovery no longer available"))?;
        // Wait for ticket release so a subsequent preview sees the new revision.
        if activity.pending.as_deref() == Some("discover") {
            return Ok(json!({"progress":job.progress()}));
        }
        job.result.clone().unwrap_or(Err(Error::INTERNAL))
    }
}
