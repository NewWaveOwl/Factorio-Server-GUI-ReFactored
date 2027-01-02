//! A cache path alone is never permission to delete. Authenticate both
//! physical directory IDs, including across manager restarts.
use super::*;
use std::io::Write;

#[derive(Clone, Copy)]
pub(super) struct Kind(&'static str, &'static str);
pub(super) const ENGINE: Kind = Kind(".preview-mods-v1", "mods");
pub(super) const SELECTION: Kind = Kind(".selected-mods-v1", "selected-mods");
#[cfg(windows)]
type Id = (u64, u64);
#[cfg(unix)]
type Id = (u64, u64, Option<std::time::SystemTime>);

#[cfg(unix)]
fn identity(path: &Path) -> Option<Id> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::symlink_metadata(path).ok()?;
    // Include birth time where available to distinguish recycled inodes.
    Some((m.dev(), m.ino(), m.created().ok()))
}

#[cfg(windows)]
fn identity(path: &Path) -> Option<Id> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::*;
    let file = fs::File::options()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file stays open and info is writable for this call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return None;
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    (index != 0).then_some((info.dwVolumeSerialNumber.into(), index))
}

pub(super) struct Slot {
    host: PathBuf,
    kind: Kind,
    ids: (Id, Id),
    marker: String,
}

fn scope(host: &str, kind: Kind) -> String {
    format!("map-directory:{}:{host}", kind.0)
}

impl Slot {
    // Leave the source in the job directory when retention is unavailable.
    pub(super) fn store(host: &Host, kind: Kind, source: &Path) -> Option<Self> {
        let dir = host.root.join(kind.0);
        let payload = identity(source)?;
        fs::create_dir(&dir).ok()?;
        let ids = (identity(&dir)?, payload);
        let marker = crypto::seal(
            &host.maps.key,
            &scope(&host.id, kind),
            &serde_json::to_vec(&ids).ok()?,
        )
        .ok()?;
        fs::File::create_new(dir.join("owner"))
            .ok()?
            .write_all(marker.as_bytes())
            .ok()?;
        let slot = Self {
            host: host.root.clone(),
            kind,
            ids,
            marker,
        };
        let root = slot.root()?;
        if files::resolve(&root, kind.1).ok()?.is_some() {
            return None;
        }
        fs::rename(source, root.join(kind.1)).ok()?;
        Some(slot)
    }

    fn root(&self) -> Option<PathBuf> {
        let root = files::directory(&self.host, self.kind.0).ok()?;
        (identity(&root)? == self.ids.0
            && files::json_bytes(&root, "owner", INVALID).ok()? == self.marker.as_bytes())
        .then_some(root)
    }

    pub(super) fn mods(&self) -> Option<PathBuf> {
        let mods = files::directory(&self.root()?, self.kind.1).ok()?;
        (identity(&mods)? == self.ids.1).then_some(mods)
    }

    fn retire(&self) -> Option<()> {
        let root = self.root()?;
        // Detach first and recheck before recursive cleanup. Only remove
        // the outer directory if empty. Never let TempDir own a cache path.
        if files::resolve(&root, self.kind.1).ok()?.is_some() {
            let mods = self.mods()?;
            if files::resolve(&root, "retired").ok()?.is_some() {
                return None;
            }
            fs::rename(mods, root.join("retired")).ok()?;
        }
        if files::resolve(&self.root()?, "retired").ok()?.is_some() {
            let old = files::directory(&root, "retired").ok()?;
            if identity(&old)? != self.ids.1 {
                return None;
            }
            fs::remove_dir_all(old).ok()?;
        }
        fs::remove_file(self.root()?.join("owner")).ok()?;
        fs::remove_dir(root).ok()
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.retire();
    }
}

// Under the dashboard lease, retire interrupted copies without scanning temp.
pub(super) fn recover(host: &Host) {
    for kind in [ENGINE, SELECTION] {
        if let Ok(root) = files::directory(&host.root, kind.0)
            && let Ok(marker) = files::json_bytes(&root, "owner", INVALID)
            && let Ok(marker) = String::from_utf8(marker)
            && let Ok(bytes) = crypto::unseal(&host.maps.key, &scope(&host.id, kind), &marker)
            && let Ok(ids) = serde_json::from_slice(&bytes)
        {
            drop(Slot {
                host: host.root.clone(),
                kind,
                ids,
                marker,
            });
        }
    }
}
