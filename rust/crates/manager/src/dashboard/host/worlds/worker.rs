//! A lazy, dedicated preview worker per host. The gameplay process and its
//! ports never participate. The ticket admits only one foreground request,
//! even if a previous Factorio batch is still finishing speculative seeds.
use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use tokio::sync::oneshot;

#[derive(Default)]
pub(in crate::dashboard::host) struct Worker(Mutex<Option<mpsc::Sender<Task>>>);

struct Task {
    host: Arc<Host>,
    data: Value,
    reply: Reply,
}

pub(in crate::dashboard::host) struct Cancellation {
    session: String,
    seed: Option<u32>,
    request: String,
    terrain: String,
    stop: Arc<AtomicBool>,
}

pub(super) struct Reply {
    pub terrain: String,
    pending: Option<(ticket::Ticket, oneshot::Sender<Result<Value>>)>,
    stop: Arc<AtomicBool>,
}

impl Reply {
    pub fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Acquire)
            || self.pending.as_ref().is_some_and(|(_, tx)| tx.is_closed())
    }

    pub fn send(&mut self, value: Result<Value>) {
        if let Some((ticket, tx)) = self.pending.take() {
            // Rotate the revision before the client can request another seed.
            drop(ticket);
            let _ = tx.send(value);
        }
    }
}

impl Task {
    fn run(mut self) {
        let result = self.host.run_world(&self.data, Some(&mut self.reply));
        let value = if self.reply.cancelled() {
            Ok(json!({"cancelled":true}))
        } else {
            result.and_then(|job| match job {
                Job::Done(value) => Ok(value),
                Job::Register(_) => Err(Error::INTERNAL),
            })
        };
        self.reply.send(value);
    }
}

impl Host {
    pub fn start_preview(
        self: &Arc<Self>,
        ticket: ticket::Ticket,
        session: String,
        data: Value,
    ) -> Result<oneshot::Receiver<Result<Value>>> {
        let (tx, rx) = oneshot::channel();
        let request = data["render_id"].as_str().unwrap_or_default().to_owned();
        let terrain = terrain::batch_key(&data);
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut activity = self.activity.lock().unwrap();
            if activity
                .cancelled_previews
                .contains(&(session.clone(), request.clone()))
            {
                drop(activity);
                drop(ticket);
                let _ = tx.send(Ok(json!({"cancelled":true})));
                return Ok(rx);
            }
            activity.preview = Some(Cancellation {
                session,
                request,
                terrain: terrain.clone(),
                seed: data["draft"]["settings"]["seed"]
                    .as_u64()
                    .and_then(|s| s.try_into().ok()),
                stop: stop.clone(),
            });
        }
        let task = Task {
            host: self.clone(),
            data,
            reply: Reply {
                terrain,
                pending: Some((ticket, tx)),
                stop,
            },
        };
        let mut worker = self.previews.0.lock().unwrap();
        if worker.is_none() {
            let (sender, jobs) = mpsc::channel::<Task>();
            std::thread::Builder::new()
                .name("spawn-preview".into())
                .spawn(move || {
                    for job in jobs {
                        job.run();
                    }
                })?;
            *worker = Some(sender);
        }
        worker
            .as_ref()
            .unwrap()
            .send(task)
            .map_err(|_| Error::INTERNAL)?;
        Ok(rx)
    }

    // A newly queued operation should not wait for unrelated speculative work.
    pub(super) fn superseded(&self, seed: u32, terrain: &str) -> bool {
        let state = self.activity.lock().unwrap();
        match state.pending.as_deref() {
            None => false,
            Some("preview") => state.preview.as_ref().is_some_and(|next| {
                next.stop.load(Ordering::Acquire)
                    || next.terrain != terrain
                    || !next
                        .seed
                        .is_some_and(|s| [seed, seed + 2, seed + 4, seed + 6].contains(&s))
            }),
            _ => true,
        }
    }

    pub fn cancel_preview(&self, session: &str, revision: &str, request: &str) -> Result<Value> {
        let mut activity = self.activity.lock().unwrap();
        let stale = Error(409, "Preview no longer active");
        if activity.revision != revision {
            return Err(stale);
        }
        if let Some(job) = &activity.preview {
            if job.session != session || job.request != request {
                return Err(stale);
            }
            job.stop.store(true, Ordering::Release);
        } else {
            // Different HTTP connections may deliver cancel before preview.
            // Store only bounded, identified requests until this revision ends.
            if activity.pending.is_some() || !(1..=128).contains(&request.len()) {
                return Err(stale);
            }
            let key = (session.to_owned(), request.to_owned());
            let early = &mut activity.cancelled_previews;
            if early.len() >= 32 && !early.contains(&key) {
                return Err(stale);
            }
            early.insert(key);
        }
        Ok(json!({"cancelled":true}))
    }
}
