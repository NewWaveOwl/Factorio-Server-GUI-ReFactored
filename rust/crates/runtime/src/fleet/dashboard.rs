//! One-way local handoff. Only the process owner can publish a running
//! generation. The game mod has no control over the status or instance ID.
use super::{Fleet, Managed, State};
use std::{fs, io, time::SystemTime};

impl Fleet {
    pub fn enable_dashboard(&mut self, id: &str, dashboard: String) -> io::Result<()> {
        if dashboard.is_empty()
            || dashboard.len() > 100
            || !dashboard
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || self
                .members
                .values()
                .any(|m| m.dashboard.as_ref() == Some(&dashboard))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let member = self.members.get_mut(id).ok_or(io::ErrorKind::NotFound)?;
        {
            let mut server = member.reserve()?;
            if server.state()? != State::Stopped || member.dashboard.is_some() {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let output = server.instance.root.join("script-output");
            match fs::create_dir(&output) {
                Ok(()) => (),
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        && fs::symlink_metadata(output)?.is_dir() => {}
                Err(e) => return Err(e),
            }
            server.publish(&dashboard)?;
        }
        member.dashboard = Some(dashboard);
        Ok(())
    }

    /// Call on the local control loop. Contention or a write failure leaves
    /// the previous heartbeat to expire and never interferes with shutdown.
    pub fn publish_dashboard(&self) {
        for member in self.members.values() {
            if let Some(key) = &member.dashboard
                && let Ok(mut server) = member.reserve()
            {
                let _ = server.publish(key);
            }
        }
    }
}

impl Managed {
    fn publish(&mut self, id: &str) -> io::Result<()> {
        self.instance.check_directories()?;
        let state = match self.state()? {
            State::Running => "running",
            State::Stopped => "stopped",
            State::Starting => "starting",
            State::Stopping => "stopping",
            _ => "unknown",
        };
        let launch = self.game.as_ref().and_then(|g| g.launch_id());
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let memory = self
            .game
            .as_ref()
            .and_then(|game| game.resources().ok()?.resident_bytes)
            .map(|bytes| bytes / 1048576);
        let report = serde_json::json!({"schema":1,"instance":id,"state":state,
            "launch":launch,"observed_ms":now.as_millis(),"memory_mib":memory});
        let mut file = tempfile::NamedTempFile::new_in(&self.instance.root)?;
        serde_json::to_writer(&mut file, &report)?;
        file.persist(self.instance.root.join(".runtime-status.json"))?;
        Ok(())
    }
}
