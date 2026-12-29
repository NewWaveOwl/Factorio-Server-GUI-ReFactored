//! Publish the initial directory and its synced intent in a single rename.
use super::{CONFLICT, Check, IO, files};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

const BUSY: &str = "import already in progress";

fn write_intent(mut file: &fs::File, key: &str) -> Check<()> {
    file.write_all(key.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|_| IO)
}

fn initialize(output: &Path, key: &str) -> Check<()> {
    let pending = tempfile::Builder::new()
        .prefix(".initializing-")
        .tempdir_in(output.parent().ok_or(IO)?)
        .map_err(|_| IO)?;
    let file = fs::File::create_new(pending.path().join("intent")).map_err(|_| IO)?;
    write_intent(&file, key)?;
    drop(file);
    fs::rename(pending.path(), output).map_err(|_| IO)
}

// Older builds could stop between mkdir and writing intent. Never infer a
// source for an existing candidate, a nonempty journal or unrelated files.
fn recover_empty(output: &Path, key: &str, existing: Option<fs::File>) -> Check<fs::File> {
    let path = output.join("intent");
    for entry in fs::read_dir(output).map_err(|_| CONFLICT)? {
        if existing.is_none() || entry.map_err(|_| IO)?.file_name() != "intent" {
            return Err(CONFLICT);
        }
    }
    let next = tempfile::NamedTempFile::new_in(output.parent().ok_or(IO)?).map_err(|_| IO)?;
    write_intent(next.as_file(), key)?;
    next.as_file().try_lock().map_err(|_| BUSY)?;
    if let Some(previous) = existing {
        // Windows cannot replace a locked destination. Retire only the
        // empty file under lock. A crash here leaves the recoverable empty
        // directory, and no-clobber publication protects a competing retry.
        previous.try_lock().map_err(|_| BUSY)?;
        if fs::metadata(&path).map_err(|_| CONFLICT)?.len() != 0 {
            return Err(CONFLICT);
        }
        fs::remove_file(&path).map_err(|_| IO)?;
    }
    next.persist_noclobber(path).map_err(|_| IO)
}

pub(super) fn acquire(output: &Path, key: &str) -> Check<fs::File> {
    if !output.try_exists().map_err(|_| IO)? {
        initialize(output, key)?;
    }
    let Some(path) = files::resolve(output, "intent")? else {
        return recover_empty(output, key, None);
    };
    if !path.is_file() {
        return Err(CONFLICT);
    }
    let mut file = fs::File::open(path).map_err(|_| CONFLICT)?;
    if file.metadata().map_err(|_| IO)?.len() == 0 {
        return recover_empty(output, key, Some(file));
    }
    file.try_lock().map_err(|_| BUSY)?;
    let mut previous = String::new();
    (&mut file)
        .take(65)
        .read_to_string(&mut previous)
        .map_err(|_| CONFLICT)?;
    if previous != key {
        return Err(CONFLICT);
    }
    Ok(file)
}
