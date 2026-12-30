use super::{Check, files};
use save_archive::validate;
use serde::{Deserialize, Deserializer};
use std::{fs, path::Path};

// Go's parenthesized filename is a display hint. It may be stale by the
// time we take the snapshot. Keep the original catalog intact on disk.
pub(super) fn selection<'de, D: Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    let value = String::deserialize(input)?;
    if value.starts_with("Load Latest (") && value.ends_with(')') {
        Ok("Load Latest".into())
    } else {
        Ok(value)
    }
}

pub(super) fn check(dir: &Path, selected: &str) -> Check<usize> {
    let mut count = 0;
    let mut found = false;
    let latest = selected == "Load Latest";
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
