use super::{Health, Managed, Policy, READINESS_RETRY, State};
use std::{
    io,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

impl Policy {
    pub(super) fn validate(self) -> io::Result<()> {
        if self
            .watchdog
            .is_some_and(|d| d < Duration::from_millis(100) || d > Duration::from_secs(86400))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "watchdog must be 100 ms to 24 hours",
            ));
        }
        Ok(())
    }
}

impl Managed {
    fn probe(&mut self) {
        match self.state() {
            Ok(State::Starting) => {
                // Keep the original handle and retry on the next tick if still offline.
                let _ = self.await_ready(READINESS_RETRY);
                return;
            }
            Ok(State::Running) => {}
            _ => {
                self.health = Health::Unchecked;
                return;
            }
        }
        // Each players() call authenticates a fresh connection. Loss of RCON
        // does not imply an exit or authorize another launch.
        self.health = if self
            .game
            .as_mut()
            .is_some_and(|game| game.players().is_ok())
        {
            Health::Healthy
        } else {
            Health::Unreachable
        };
    }
}

// An idle watchdog must never compete with registration or autostart for
// the instance lock. Only a due probe can reserve a game.
pub(super) fn spawn(
    inner: Arc<Mutex<Managed>>,
    mut interval: Option<Duration>,
) -> io::Result<mpsc::Sender<Option<Duration>>> {
    let (wake, rx) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        loop {
            if let Some(delay) = interval {
                match rx.recv_timeout(delay) {
                    Ok(next) => interval = next,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Ok(mut server) = inner.try_lock()
                            && server.policy.watchdog == interval
                        {
                            server.probe();
                        }
                    }
                }
            } else if let Ok(next) = rx.recv() {
                interval = next;
            } else {
                return;
            }
        }
    })?;
    Ok(wake)
}
