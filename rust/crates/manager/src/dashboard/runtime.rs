//! Observe an explicitly paired M3 control loop, never a game-supplied path.
//! The heartbeat must agree with the lease still present in that same root.
use super::{Error, Result};
use crate::inspect::files;
use same_file::Handle;
use serde::Deserialize;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};
use telemetry::{FRESH, Source};

pub struct Runtime {
    root: PathBuf,
    handle: Handle,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Heartbeat {
    schema: u8,
    instance: String,
    state: String,
    launch: Option<String>,
    observed_ms: u64,
    memory_mib: Option<u64>,
}

pub struct Status {
    pub state: &'static str,
    pub launch: Option<String>,
    pub age: u64,
    pub memory_mib: Option<u64>,
}

impl Runtime {
    pub fn open(path: &Path, id: &str) -> Result<(Self, Source)> {
        let root = crate::tree::source(path)?;
        let owner = Self {
            handle: Handle::from_path(&root)?,
            root,
        };
        if owner.heartbeat(id).is_none() {
            return Err(Error::invalid("Missing or mismatched M3 dashboard binding"));
        }
        let output = files::directory(&owner.root, "script-output")?;
        Ok((owner, Source::open(&output)?))
    }

    fn heartbeat(&self, id: &str) -> Option<Heartbeat> {
        if Handle::from_path(&self.root).ok()? != self.handle {
            return None;
        }
        let path = files::file(&self.root, ".runtime-status.json", "missing").ok()?;
        let file = File::open(path).ok()?;
        if file.metadata().ok()?.len() > 2048 {
            return None;
        }
        let frame: Heartbeat = serde_json::from_reader(file.take(2049)).ok()?;
        (frame.schema == 1 && frame.instance == id).then_some(frame)
    }

    fn leased(&self, token: &str) -> Option<()> {
        if token.len() != 32 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let path = files::file(&self.root, ".runtime-owner", "missing").ok()?;
        let mut file = File::open(path).ok()?;
        let mut first = [0; 39];
        file.read_exact(&mut first).ok()?;
        if first.as_slice() != format!("{token} start\n").as_bytes() {
            return None;
        }
        // A save, quit or loss of world ownership can start between heartbeats.
        // Check the most recent lease phase without reading the full journal.
        let len = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(256))).ok()?;
        let mut tail = Vec::new();
        file.take(257).read_to_end(&mut tail).ok()?;
        if tail.len() > 256 || !tail.ends_with(b"\n") {
            return None;
        }
        let last = tail[..tail.len() - 1].rsplit(|b| *b == b'\n').next()?;
        (last.ends_with(b" running") || last.ends_with(b" published")).then_some(())
    }

    pub fn status(&self, id: &str, sampled: SystemTime) -> Option<Status> {
        let frame = self.heartbeat(id)?;
        let ms = sampled
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_millis() as u64;
        let age = ms.checked_sub(frame.observed_ms)?;
        if age >= FRESH.as_millis() as u64 {
            return None;
        }
        let state = match frame.state.as_str() {
            "running" => {
                self.leased(frame.launch.as_deref()?)?;
                "running"
            }
            "stopped" if files::resolve(&self.root, ".runtime-owner").ok()?.is_none() => "stopped",
            "starting" => "starting",
            "stopping" => "stopping",
            _ => "unknown",
        };
        Some(Status {
            state,
            launch: frame.launch,
            age: age / 1000,
            memory_mib: frame.memory_mib,
        })
    }

    pub fn running(&self, id: &str) -> Option<String> {
        self.status(id, SystemTime::now())
            .filter(|s| s.state == "running")?
            .launch
    }
}

#[test]
fn stale_or_superseded_runtime_cannot_authorize_a_reading() {
    use std::{fs, time::Duration};
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("script-output")).unwrap();
    let token = "a".repeat(32);
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
    let frame = serde_json::json!({"schema":1,"instance":"a","state":"running","launch":token,"observed_ms":100000});
    fs::write(root.path().join(".runtime-status.json"), frame.to_string()).unwrap();
    let (owner, _) = Runtime::open(root.path(), "a").unwrap();
    let marker = root.path().join(".runtime-owner");
    assert!(owner.status("a", at).is_none());
    fs::write(&marker, format!("{token} start\n12 running\n")).unwrap();
    assert_eq!(owner.status("a", at).unwrap().state, "running");
    assert!(owner.status("a", at + FRESH).is_none());
    assert!(owner.status("b", at).is_none());
    for phase in ["world-unconfirmed", "published-quit", "publishing"] {
        fs::write(&marker, format!("{token} start\n12 running\n12 {phase}\n")).unwrap();
        assert!(owner.status("a", at).is_none());
    }
    fs::write(marker, format!("{} start\n13 running\n", "b".repeat(32))).unwrap();
    assert!(owner.status("a", at).is_none());
}
