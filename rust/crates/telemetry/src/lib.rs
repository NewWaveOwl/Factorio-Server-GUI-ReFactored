//! Read-only, opt-in game snapshots. Server identity and launch generation
//! come from the operator or the owning runtime, never from an untrusted script-output file.
mod frame;
mod history;

pub use frame::Frame;
pub use history::History;
use same_file::Handle;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

pub const FILE: &str = "fsm-telemetry.json";
pub const MAX_BYTES: usize = 256 * 1024;
pub const FRESH: Duration = Duration::from_secs(6);

pub struct Source {
    root: PathBuf,
    directory: Handle,
}

impl Source {
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            directory: Handle::from_path(&root)?,
            root,
        })
    }

    pub fn same(&self, other: &Self) -> bool {
        self.directory == other.directory
    }

    pub fn read(&self) -> Option<(Frame, SystemTime)> {
        if Handle::from_path(&self.root).ok()? != self.directory {
            return None;
        }
        let path = self.root.join(FILE);
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
            return None;
        }
        let file = fs::File::open(path).ok()?;
        let modified = file.metadata().ok()?.modified().ok()?;
        if modified.elapsed().ok()? >= FRESH {
            return None;
        }
        let mut buf = Vec::new();
        (&file)
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut buf)
            .ok()?;
        if buf.len() as u64 != meta.len() || file.metadata().ok()?.modified().ok()? != modified {
            return None;
        }
        Some((Frame::parse(&buf)?, modified))
    }
}

#[cfg(test)]
mod tests;
