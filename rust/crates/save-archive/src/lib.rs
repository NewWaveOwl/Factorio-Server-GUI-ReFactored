use flate2::{Decompress, FlushDecompress, Status, read::DeflateDecoder};
use rawzip::{CompressionMethod, ZipArchive};
use std::collections::HashSet;
use std::{
    fs,
    io::{self, BufRead, BufReader, Read},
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
    expected: Option<u64>,
    inflated: u64,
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
            && self.expected == Some(self.inflated)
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
        let split = publication.then_some(&mut split);
        match entry.compression_method() {
            CompressionMethod::STORE => verify(local.verifying_reader(reader), size, name, split)?,
            CompressionMethod::DEFLATE => verify(
                local.verifying_reader(DeflateDecoder::new(reader)),
                size,
                name,
                split,
            )?,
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

fn verify(reader: impl Read, size: u64, name: &str, split: Option<&mut SplitLevel>) -> Check<()> {
    // Read through the outer verifier to EOF for the ZIP CRC, allowing one
    // extra byte to detect entries that understate their length.
    let mut limited = reader.take(size + 1);
    match split {
        Some(level) if name == "level.datmetadata" => {
            let mut bytes = [0; 8];
            limited.read_exact(&mut bytes).map_err(|_| INVALID)?;
            let expected = u64::from_le_bytes(bytes);
            if !(1..=MAX_LEVEL_BYTES).contains(&expected) {
                return Err(INVALID);
            }
            level.expected = Some(expected);
        }
        Some(level) if is_segment(name) => {
            level.inflated += inflate(&mut limited, MAX_LEVEL_BYTES - level.inflated)?;
        }
        _ => {}
    }
    io::copy(&mut limited, &mut io::sink()).map_err(|_| INVALID)?;
    (limited.limit() == 1).then_some(()).ok_or(INVALID)
}

// Each numbered file is itself one complete zlib stream. Counting output
// alone misses a truncated trailer even if the ZIP entry has a valid CRC.
fn inflate(reader: impl Read, budget: u64) -> Check<u64> {
    let mut input = BufReader::new(reader);
    let mut z = Decompress::new(true);
    let mut output = [0; 16384];
    loop {
        let before = (z.total_in(), z.total_out());
        let chunk = input.fill_buf().map_err(|_| INVALID)?;
        let status = z
            .decompress(chunk, &mut output, FlushDecompress::None)
            .map_err(|_| INVALID)?;
        input.consume((z.total_in() - before.0) as usize);
        if z.total_out() > budget {
            return Err(INVALID);
        }
        if status == Status::StreamEnd {
            if z.total_out() == 0 || !input.fill_buf().map_err(|_| INVALID)?.is_empty() {
                return Err(INVALID);
            }
            return Ok(z.total_out());
        }
        if before == (z.total_in(), z.total_out()) {
            return Err(INVALID);
        }
    }
}
