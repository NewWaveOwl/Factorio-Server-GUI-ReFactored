use super::{Health, Managed, Policy, State};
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
        if !matches!(self.state(), Ok(State::Running)) {
            self.health = Health::Unchecked;
            return;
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

pub(super) fn spawn(inner: Arc<Mutex<Managed>>) -> io::Result<mpsc::SyncSender<()>> {
    let (wake, rx) = mpsc::sync_channel(1);
    thread::Builder::new().spawn(move || {
        loop {
            let interval = match inner.lock() {
                Ok(server) => server.policy.watchdog,
                Err(_) => return,
            };
            if let Some(interval) = interval {
                match rx.recv_timeout(interval) {
                    Ok(()) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if let Ok(mut server) = inner.try_lock()
                    && server.policy.watchdog == Some(interval)
                {
                    server.probe();
                }
            } else if rx.recv().is_err() {
                return;
            }
        }
    })?;
    Ok(wake)
}
