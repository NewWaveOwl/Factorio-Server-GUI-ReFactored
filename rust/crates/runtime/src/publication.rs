use same_file::Handle;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub fn nonce() -> io::Result<String> {
    let mut buf = [0; 16];
    getrandom::fill(&mut buf).map_err(|_| io::Error::other("randomness unavailable"))?;
    Ok(format!("{:032x}", u128::from_le_bytes(buf)))
}

pub fn regular(path: &Path) -> io::Result<Handle> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other("expected regular file"));
    }
    Handle::from_path(path)
}

pub struct Stage {
    pub target: PathBuf,
    pub relative: String,
    dir: Handle,
    parent: Handle,
    original: Handle,
    destination: PathBuf,
}

impl Stage {
    pub fn new(world: &Path, owner: &Handle) -> io::Result<Self> {
        let saves = world.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let original = regular(world)?;
        if &original != owner {
            return Err(io::Error::other("world was replaced"));
        }
        let parent = Handle::from_path(saves)?;
        let name = format!(".fsm-save-{}", nonce()?);
        let folder = saves.join(&name);
        fs::create_dir(&folder)?;
        let dir = Handle::from_path(&folder)?;
        Ok(Self {
            target: folder.join("World.zip"),
            relative: format!("{name}/World.zip"),
            dir,
            parent,
            original,
            destination: world.to_owned(),
        })
    }

    fn check(&self) -> io::Result<()> {
        let dir = self.target.parent().unwrap();
        if !fs::symlink_metadata(dir)?.is_dir()
            || Handle::from_path(dir)? != self.dir
            || Handle::from_path(dir.parent().unwrap())? != self.parent
            || regular(&self.destination)? != self.original
        {
            return Err(io::Error::other("save ownership changed"));
        }
        Ok(())
    }

    // Never remove the old destination first. A failed rename leaves both files for review.
    pub fn publish(
        self,
        probe: impl FnOnce() -> io::Result<()>,
        before_commit: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<Handle> {
        self.check()?;
        let file = regular(&self.target)?;
        if file == self.original {
            return Err(io::Error::other("staged file aliases destination"));
        }
        let writer = fs::OpenOptions::new().write(true).open(&self.target)?;
        writer.sync_all()?;
        drop(writer);
        let stamp = fs::metadata(&self.target)?.modified()?;
        save_archive::validate_publication(&self.target).map_err(io::Error::other)?;
        probe()?;
        self.check()?;
        if file != regular(&self.target)? || stamp != fs::metadata(&self.target)?.modified()? {
            return Err(io::Error::other("staged file changed"));
        }
        // Drain after all blocking probes and file checks, directly before replacement.
        before_commit(&self.target)?;
        fs::rename(&self.target, &self.destination)?;
        let _ = fs::remove_dir(self.target.parent().unwrap());
        Ok(file)
    }
}
