use super::Check;
use serde::de::DeserializeOwned;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const UNSAFE: &str = "unsafe snapshot path or link";
const MAX_JSON: u64 = 8 * 1024 * 1024;

pub(crate) fn portable(relative: &str) -> bool {
    relative.split('/').all(|part| {
        !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains([':', '\\', '\0'])
    })
}

// Rebased snapshot paths use '/' on both platforms. Walk components before any
// file open so a link cannot redirect inspection into a production directory.
pub(crate) fn resolve(root: &Path, relative: &str) -> Check<Option<PathBuf>> {
    if !portable(relative) {
        return Err(UNSAFE);
    }
    let mut path = root.to_owned();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            // Optional files can be absent, but all existing ancestors must be safe.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("cannot inspect snapshot path"),
        };
        if metadata.is_symlink() {
            return Err(UNSAFE);
        }
        if parts.peek().is_some() && !metadata.is_dir() {
            return Err("expected directory");
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            // Junctions and other reparse points need not be symlinks.
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(UNSAFE);
            }
        }
    }
    Ok(Some(path))
}

pub(crate) fn directory(root: &Path, relative: &str) -> Check<PathBuf> {
    let path = resolve(root, relative)?.ok_or("missing directory")?;
    path.is_dir().then_some(path).ok_or("expected directory")
}

pub(crate) fn file(root: &Path, relative: &str, missing: &'static str) -> Check<PathBuf> {
    let path = resolve(root, relative)?.ok_or(missing)?;
    path.is_file().then_some(path).ok_or(missing)
}

pub(crate) fn json_bytes(root: &Path, name: &str, error: &'static str) -> Check<Vec<u8>> {
    let path = file(root, name, error)?;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(MAX_JSON + 1).read_to_end(&mut bytes))
        .map_err(|_| error)?;
    if bytes.len() as u64 > MAX_JSON {
        return Err("JSON exceeds size limit");
    }
    Ok(bytes)
}

pub(crate) fn json<T: DeserializeOwned>(root: &Path, name: &str, error: &'static str) -> Check<T> {
    serde_json::from_slice(&json_bytes(root, name, error)?).map_err(|_| error)
}

#[cfg(test)]
mod tests {
    use super::portable;

    #[test]
    fn only_accept_rebased_snapshot_names_on_every_platform() {
        for bad in [
            "",
            "/home",
            "../test",
            "a/../b",
            "a//b",
            "a/.",
            "a/.. /b",
            "C:/data",
            r"\\host\share",
            "file:stream",
        ] {
            assert!(!portable(bad), "{bad}");
        }
        assert!(portable("instances/2/saves/Factory 2.zip"));
    }
}
