//! Lifecycle decisions for one instance and isolated Factorio adapters.
//! The caller serializes commands and supplies a monotonic clock.
mod console;
pub mod control;
mod events;
pub mod game;
pub mod instance;
pub mod logs;
pub mod process;
mod publication;
mod rcon;
pub mod rehearsal;
mod selection;
pub use selection::{Selection, allowed as save_name_allowed, select_save};
pub mod fleet;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct Generation {
    instance: Arc<str>,
    sequence: u64,
}

impl PartialEq for Generation {
    fn eq(&self, other: &Self) -> bool {
        // A replacement owner can reuse a catalog ID and sequence, never this allocation.
        Arc::ptr_eq(&self.instance, &other.instance) && self.sequence == other.sequence
    }
}

impl Eq for Generation {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveRequest {
    game: Generation,
    attempt: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Starting,
    Running,
    Saving,
    Stopping,
    Failed,
    Unknown,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Busy,
    Stale,
    Timeout,
    Exhausted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    Acknowledged,
    CycleComplete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Wait,
    Publish,
    Saved,
    Quit,
}

#[derive(Debug)]
struct Pending {
    deadline: Instant,
    acknowledged: bool,
    complete: bool,
}

pub struct Lifecycle {
    game: Generation,
    state: State,
    attempt: u64,
    pending: Option<Pending>,
}

impl Lifecycle {
    /// Create once per instance, after establishing no process is running.
    pub fn stopped(instance: String) -> Self {
        Self {
            game: Generation {
                instance: instance.into(),
                sequence: 0,
            },
            state: State::Stopped,
            attempt: 0,
            pending: None,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn start(&mut self) -> Result<Generation, Error> {
        if !matches!(self.state, State::Stopped | State::Failed) {
            return Err(Error::Busy);
        }
        self.game.sequence = self.game.sequence.checked_add(1).ok_or(Error::Exhausted)?;
        self.state = State::Starting;
        Ok(self.game.clone())
    }

    pub fn ready(&mut self, game: &Generation) -> Result<(), Error> {
        if game != &self.game || self.state != State::Starting {
            return Err(Error::Stale);
        }
        self.state = State::Running;
        Ok(())
    }

    pub fn request_stop(&mut self, now: Instant) -> Result<SaveRequest, Error> {
        if self.state != State::Running {
            return Err(Error::Busy);
        }
        let deadline = now
            .checked_add(Duration::from_secs(90))
            .ok_or(Error::Exhausted)?;
        self.attempt = self.attempt.checked_add(1).ok_or(Error::Exhausted)?;
        self.pending = Some(Pending {
            deadline,
            acknowledged: false,
            complete: false,
        });
        self.state = State::Saving;
        Ok(SaveRequest {
            game: self.game.clone(),
            attempt: self.attempt,
        })
    }

    fn check(&self, request: &SaveRequest) -> Result<(), Error> {
        if request.game != self.game || request.attempt != self.attempt || self.pending.is_none() {
            return Err(Error::Stale);
        }
        Ok(())
    }

    pub fn cancel(&mut self, request: &SaveRequest) -> Result<(), Error> {
        self.check(request)?;
        self.pending = None;
        self.state = State::Running;
        Ok(())
    }

    pub fn tick(&mut self, now: Instant) -> Result<(), Error> {
        if self
            .pending
            .as_ref()
            .is_some_and(|save| now >= save.deadline)
        {
            self.pending = None;
            self.state = State::Running;
            return Err(Error::Timeout);
        }
        Ok(())
    }

    /// Requires already correlated evidence. A raw log line is never evidence.
    pub fn observe(
        &mut self,
        request: &SaveRequest,
        event: Evidence,
        now: Instant,
    ) -> Result<Decision, Error> {
        self.check(request)?;
        self.tick(now)?;
        let save = self.pending.as_mut().ok_or(Error::Stale)?;
        if save.acknowledged && save.complete {
            return Err(Error::Stale);
        }
        match event {
            Evidence::Acknowledged => save.acknowledged = true,
            Evidence::CycleComplete => save.complete = true,
        }
        if !(save.acknowledged && save.complete) {
            return Ok(Decision::Wait);
        }
        Ok(Decision::Publish)
    }

    /// Called only after validated publication. A save alone must never stop the game.
    pub fn published(
        &mut self,
        request: &SaveRequest,
        stop: bool,
        now: Instant,
    ) -> Result<Decision, Error> {
        self.check(request)?;
        self.tick(now)?;
        if !self
            .pending
            .as_ref()
            .is_some_and(|p| p.acknowledged && p.complete)
        {
            return Err(Error::Busy);
        }
        self.pending = None;
        if stop {
            self.state = State::Stopping;
            Ok(Decision::Quit)
        } else {
            self.state = State::Running;
            Ok(Decision::Saved)
        }
    }

    /// Losing the process handle is not proof of exit. Block all new starts.
    pub fn lost(&mut self, game: &Generation) -> Result<(), Error> {
        self.check_active(game)?;
        self.pending = None;
        self.state = State::Unknown;
        Ok(())
    }

    pub fn exited(&mut self, game: &Generation, success: bool) -> Result<(), Error> {
        self.check_active(game)?;
        self.pending = None;
        self.state = if success && self.state == State::Stopping {
            State::Stopped
        } else {
            State::Failed
        };
        Ok(())
    }

    fn check_active(&self, game: &Generation) -> Result<(), Error> {
        if game != &self.game || matches!(self.state, State::Stopped | State::Failed) {
            return Err(Error::Stale);
        }
        Ok(())
    }
}
