use super::{Check, files};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};
use zip::ZipArchive;

const INVALID: &str = "invalid or incomplete save ZIP";
const MAX_LEVEL_BYTES: u64 = 512 * 1024 * 1024;

pub(super) fn check(dir: &Path, selected: &str) -> Check<usize> {
    let mut count = 0;
    let mut found = false;
    let latest = selected == "Load Latest" || selected.starts_with("Load Latest (");
    for entry in fs::read_dir(dir).map_err(|_| "cannot list saves")? {
        let entry = entry.map_err(|_| "cannot read save entry")?;
        let name = entry.file_name();
        let name = name.to_str().ok_or("invalid save filename")?;
        // Never descend into an unconfirmed .fsm-save-* recovery directory.
        if !name.to_ascii_lowercase().ends_with(".zip") || name.starts_with("Load Latest") {
            continue;
        }
        let path = files::file(dir, name, "missing save file")?;
        validate(&path)?;
        count += 1;
        found |= name == selected;
    }
    if selected.is_empty() || found || (latest && count > 0) {
        Ok(count)
    } else {
        Err("missing selected save")
    }
}

// Reading through EOF checks the ZIP checksum. An entry name alone is not
// evidence that the engine finished writing a level.
fn validate(path: &Path) -> Check<()> {
    let mut archive =
        ZipArchive::new(fs::File::open(path).map_err(|_| INVALID)?).map_err(|_| INVALID)?;
    let mut found = false;
    let mut remaining = MAX_LEVEL_BYTES;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|_| INVALID)?;
        let name = entry.enclosed_name().ok_or(INVALID)?;
        if !matches!(
            name.file_name().and_then(|s| s.to_str()),
            Some("level.dat" | "level-init.dat")
        ) {
            continue;
        }
        let size = entry.size();
        if !entry.is_file() || entry.is_symlink() || size == 0 || size > remaining {
            return Err(INVALID);
        }
        let read = io::copy(&mut entry.take(size + 1), &mut io::sink()).map_err(|_| INVALID)?;
        if read != size {
            return Err(INVALID);
        }
        remaining -= size;
        found = true;
    }
    found.then_some(()).ok_or(INVALID)
}
