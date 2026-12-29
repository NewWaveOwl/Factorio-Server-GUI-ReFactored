use super::{Check, Server, saves};
use serde::de::DeserializeOwned;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const UNSAFE: &str = "unsafe snapshot path or link";
const MAX_JSON: u64 = 8 * 1024 * 1024;

fn portable(relative: &str) -> bool {
    relative.split('/').all(|part| {
        !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains([':', '\\', '\0'])
    })
}

// Rebased snapshot paths use '/' on both platforms. Walk components before any
// file open so a link cannot redirect inspection into a production directory.
fn resolve(root: &Path, relative: &str, missing: &'static str) -> Check<PathBuf> {
    if !portable(relative) {
        return Err(UNSAFE);
    }
    let mut path = root.to_owned();
    for part in relative.split('/') {
        path.push(part);
        let metadata = fs::symlink_metadata(&path).map_err(|_| missing)?;
        if metadata.is_symlink() {
            return Err(UNSAFE);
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
    Ok(path)
}

pub(super) fn directory(root: &Path, relative: &str) -> Check<PathBuf> {
    let path = resolve(root, relative, "missing directory")?;
    path.is_dir().then_some(path).ok_or("expected directory")
}

pub(super) fn file(root: &Path, relative: &str, missing: &'static str) -> Check<PathBuf> {
    let path = resolve(root, relative, missing)?;
    path.is_file().then_some(path).ok_or(missing)
}

pub(super) fn json<T: DeserializeOwned>(root: &Path, name: &str, error: &'static str) -> Check<T> {
    let path = file(root, name, error)?;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(MAX_JSON + 1).read_to_end(&mut bytes))
        .map_err(|_| error)?;
    if bytes.len() as u64 > MAX_JSON {
        return Err("JSON exceeds size limit");
    }
    serde_json::from_slice(&bytes).map_err(|_| error)
}

pub(super) fn instance(root: &Path, servers: &Path, server: &Server) -> Check<usize> {
    if server
        .paths
        .values()
        .any(|path| !path.is_empty() && !portable(path))
    {
        return Err(UNSAFE);
    }
    let field = |name: &str| server.paths.get(name).ok_or("missing catalog path");
    let instance = directory(root, field("root")?)?;
    let version = directory(root, field("version_dir")?)?;
    let saves = directory(root, field("saves_dir")?)?;
    let mods = directory(root, field("mods_dir")?)?;
    let binary = file(
        root,
        field("factorio_binary")?,
        "missing pinned game binary",
    )?;
    let settings = file(root, field("settings_file")?, "missing settings")?;
    if server.id.contains(['/', '\\', ':'])
        || server.version.contains(['/', '\\', ':'])
        || instance != servers.join("instances").join(&server.id)
        || version != servers.join("versions").join(&server.version)
        || !(binary == version.join("bin/x64/factorio")
            || binary == version.join("bin/x64/factorio.exe"))
        || saves != instance.join("saves")
        || mods != instance.join("mods")
        || settings != instance.join("config/server-settings.json")
    {
        return Err("inconsistent instance or version reference");
    }
    saves::check(&saves, &server.last_save)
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
