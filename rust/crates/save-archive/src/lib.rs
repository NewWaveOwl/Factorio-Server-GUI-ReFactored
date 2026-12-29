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

type Check<T> = Result<T, &'static str>;

fn is_segment(name: &str) -> bool {
    name.strip_prefix("level.dat")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}

// Iterate the central directory directly. A ZIP index keyed by name can hide
// an earlier duplicate even though the Go reader selects the first match.
pub fn validate(path: &Path) -> Check<()> {
    check(path, false)
}

/// A staged Factorio 2.1 save needs the complete split level, not just a
/// readable header. Also verify CRCs for ancillary files before replacement.
pub fn validate_publication(path: &Path) -> Check<()> {
    check(path, true)
}

#[derive(Default)]
struct SplitLevel {
    root: Option<String>,
    segments: usize,
    extra_bytes: u64,
    names: HashSet<String>,
}

impl SplitLevel {
    fn accept(&mut self, path: &str, name: &str, level: bool, size: u64) -> Check<()> {
        let (folder, tail) = path.split_once('/').ok_or(INVALID)?;
        if path.contains(':')
            || path.split('/').any(|s| s == ".")
            || folder.is_empty()
            || self.root.get_or_insert_with(|| folder.to_owned()) != folder
            || (level && tail.contains('/'))
            || (name == "level.datmetadata" && size != 8)
            || !self.names.insert(path.to_owned())
        {
            return Err(INVALID);
        }
        if is_segment(name) {
            self.segments += 1;
        }
        if !level {
            self.extra_bytes = self.extra_bytes.checked_add(size).ok_or(INVALID)?;
            if self.extra_bytes > MAX_LEVEL_BYTES {
                return Err(INVALID);
            }
        }
        Ok(())
    }

    fn complete(&self, levels: &HashSet<String>) -> bool {
        self.segments > 0
            && levels.contains("level-init.dat")
            && levels.contains("level.datmetadata")
            && (0..self.segments).all(|i| levels.contains(&format!("level.dat{i}")))
    }
}

fn check(path: &Path, publication: bool) -> Check<()> {
    let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
    let file = fs::File::open(path).map_err(|_| INVALID)?;
    let archive = ZipArchive::from_file(file, &mut buffer).map_err(|_| INVALID)?;
    let mut entries = archive.entries(&mut buffer);
    let mut seen = HashSet::new();
    let mut remaining = MAX_LEVEL_BYTES;
    let mut count = 0;
    let mut split = SplitLevel::default();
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
        let level = matches!(name, "level.dat" | "level-init.dat" | "level.datmetadata")
            || is_segment(name);
        if publication {
            if count > 65536
                || path.len() > 4096
                || entry.mode().is_symlink()
                || entry.flags().is_encrypted()
            {
                return Err(INVALID);
            }
            split.accept(path, name, level, entry.uncompressed_size_hint())?;
            if entry.is_dir() {
                if level || entry.uncompressed_size_hint() != 0 {
                    return Err(INVALID);
                }
                continue;
            }
        } else if !level {
            continue;
        }
        if level && !seen.insert(name.to_owned()) {
            return Err("duplicate level entry in save ZIP");
        }
        let size = entry.uncompressed_size_hint();
        if entry.is_dir()
            || entry.mode().is_symlink()
            || entry.flags().is_encrypted()
            || (level && (size == 0 || size > remaining))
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
        if level {
            remaining -= size;
        }
    }
    if publication && !split.complete(&seen) {
        return Err(INVALID);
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
