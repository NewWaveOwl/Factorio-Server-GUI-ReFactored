use super::{Check, files};
use flate2::read::DeflateDecoder;
use rawzip::{CompressionMethod, ZipArchive};
use std::collections::HashSet;
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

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

fn is_segment(name: &str) -> bool {
    name.strip_prefix("level.dat")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}

// Iterate the central directory directly. A ZIP index keyed by name can hide
// an earlier duplicate even though the Go reader selects the first match.
fn validate(path: &Path) -> Check<()> {
    let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
    let file = fs::File::open(path).map_err(|_| INVALID)?;
    let archive = ZipArchive::from_file(file, &mut buffer).map_err(|_| INVALID)?;
    let mut entries = archive.entries(&mut buffer);
    let mut seen = HashSet::new();
    let mut remaining = MAX_LEVEL_BYTES;
    let mut count = 0;
    while let Some(entry) = entries.next_entry().map_err(|_| INVALID)? {
        count += 1;
        let path = entry.file_path();
        let path = std::str::from_utf8(path.as_bytes()).map_err(|_| INVALID)?;
        if path.starts_with('/')
            || path.contains(['\\', '\0'])
            || path.split('/').any(|p| p == "..")
        {
            return Err(INVALID);
        }
        let name = path.rsplit('/').next().ok_or(INVALID)?;
        if !matches!(name, "level.dat" | "level-init.dat" | "level.datmetadata")
            && !is_segment(name)
        {
            continue;
        }
        if !seen.insert(name.to_owned()) {
            return Err("duplicate level entry in save ZIP");
        }
        let size = entry.uncompressed_size_hint();
        if entry.is_dir()
            || entry.mode().is_symlink()
            || entry.flags().is_encrypted()
            || size == 0
            || size > remaining
        {
            return Err(INVALID);
        }
        let local = archive.get_entry(entry.wayfinder()).map_err(|_| INVALID)?;
        let reader = local.reader();
        match entry.compression_method() {
            CompressionMethod::STORE => verify(local.verifying_reader(reader), size)?,
            CompressionMethod::DEFLATE => {
                verify(local.verifying_reader(DeflateDecoder::new(reader)), size)?
            }
            _ => return Err("unsupported save compression"),
        }
        remaining -= size;
    }
    if count != archive.entries_hint()
        || !(seen.contains("level.dat") || seen.contains("level-init.dat"))
    {
        return Err(INVALID);
    }
    Ok(())
}

fn verify(reader: impl Read, size: u64) -> Check<()> {
    // Allow the verifier to reach EOF for the CRC check, but bound output
    // even when an entry understates its uncompressed size.
    let read = io::copy(&mut reader.take(size + 1), &mut io::sink()).map_err(|_| INVALID)?;
    (read == size).then_some(()).ok_or(INVALID)
}
