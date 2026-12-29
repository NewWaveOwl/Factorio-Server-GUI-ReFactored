use super::{Check, files};
use save_archive::validate;
use std::{fs, path::Path};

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
