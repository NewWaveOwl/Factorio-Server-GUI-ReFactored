use super::*;
use std::io::{Read, Seek, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

const INVALID: &str = "unsafe, corrupt or oversized package";
const LIMIT: u64 = 12 << 30;

#[derive(Default)]
struct Extraction {
    folder: Option<String>,
    count: usize,
    total: u64,
}

impl Extraction {
    // Accept one distribution root. Build fresh files ourselves, never
    // restore ownership, modes, hardlinks, symlinks or device entries.
    fn entry(
        &mut self,
        name: &str,
        folder: bool,
        size: u64,
        reader: impl Read,
        to: Option<&Path>,
    ) -> Check<()> {
        self.count += 1;
        self.total = self.total.checked_add(size).ok_or(INVALID)?;
        if self.count > 150_000 || self.total > LIMIT || name.len() > 2048 {
            return Err(INVALID);
        }
        let name = name.strip_suffix('/').unwrap_or(name);
        for part in name.split('/') {
            component(part)?;
        }
        let (top, tail) = name.split_once('/').unwrap_or((name, ""));
        if self.folder.get_or_insert_with(|| top.into()) != top {
            return Err(INVALID);
        }
        if folder {
            return if size == 0 { Ok(()) } else { Err(INVALID) };
        }
        if tail.is_empty() {
            return Err(INVALID);
        }
        let mut reader = reader.take(size + 1);
        let written = if let Some(dir) = to {
            let path = dir.join(tail);
            fs::create_dir_all(path.parent().ok_or(INVALID)?).map_err(|_| IO)?;
            let mut file = fs::File::create_new(path).map_err(|_| INVALID)?;
            io::copy(&mut reader, &mut file)
        } else {
            io::copy(&mut reader, &mut io::sink())
        }
        .map_err(|_| INVALID)?;
        if written != size {
            return Err(INVALID);
        }
        Ok(())
    }
}
pub(super) fn inspect_zip(path: &Path, to: Option<&Path>) -> Check<()> {
    let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
    let raw = rawzip::ZipArchive::from_file(fs::File::open(path).map_err(|_| IO)?, &mut buffer)
        .map_err(|_| INVALID)?;
    let mut entries = raw.entries(&mut buffer);
    let mut names = std::collections::HashSet::new();
    while let Some(entry) = entries.next_entry().map_err(|_| INVALID)? {
        let name = entry.file_path();
        let name = std::str::from_utf8(name.as_bytes()).map_err(|_| INVALID)?;
        if entry.flags().is_encrypted()
            || entry.mode().is_symlink()
            || name.len() > 2048
            || names.len() >= 150_000
            || !names.insert(name.to_lowercase())
        {
            return Err(INVALID);
        }
    }
    let mut archive =
        zip::ZipArchive::new(fs::File::open(path).map_err(|_| IO)?).map_err(|_| INVALID)?;
    let mut extraction = Extraction::default();
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|_| INVALID)?;
        let name = file.name().to_owned();
        extraction.entry(&name, file.is_dir(), file.size(), file, to)?;
    }
    Ok(())
}
pub(super) fn extract(path: &Path, to: &Path) -> Check<()> {
    let mut input = fs::File::open(path).map_err(|_| IO)?;
    let mut magic = [0; 2];
    input.read_exact(&mut magic).map_err(|_| INVALID)?;
    if &magic == b"PK" {
        return inspect_zip(path, Some(to));
    }
    input.rewind().map_err(|_| IO)?;
    let decoder = lzma_rust2::XzReader::new(input, false);
    let mut archive = tar::Archive::new(decoder.take(LIMIT + 256 * 1024 * 1024));
    let mut extraction = Extraction::default();
    for item in archive.entries().map_err(|_| INVALID)? {
        let entry = item.map_err(|_| INVALID)?;
        let kind = entry.header().entry_type();
        if !kind.is_file() && !kind.is_dir() {
            return Err(INVALID);
        }
        let name = entry.path_bytes();
        let name = std::str::from_utf8(&name).map_err(|_| INVALID)?.to_owned();
        extraction.entry(&name, kind.is_dir(), entry.size(), entry, Some(to))?;
    }
    io::copy(&mut archive.into_inner(), &mut io::sink()).map_err(|_| INVALID)?;
    Ok(())
}

impl State {
    // Resolve optional ZIPs exactly once for a share. Later library imports
    // can change an administrator's export but cannot expand an issued link.
    pub(super) fn export_files(&self, m: &Manifest) -> Check<Map<String>> {
        let mut files = Map::new();
        for (name, pin) in &m.mods {
            if let Some(asset) = self.artifact(m, name, pin)? {
                files.insert(format!("{name}_{}.zip", pin.version), asset.digest.clone());
            }
        }
        if let Some(key) = &m.settings {
            files.insert("mod-settings.dat".into(), key.clone());
        }
        Ok(files)
    }
}

impl Workshop {
    pub(super) fn export(
        &self,
        state: &State,
        m: &Manifest,
        files: &Map<String>,
    ) -> Check<fs::File> {
        let game = state.versions.get(&m.version).ok_or(BAD)?;
        let mut zip = ZipWriter::new(tempfile::tempfile().map_err(|_| IO)?);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("mod-list.json", options).map_err(|_| IO)?;
        serde_json::to_writer(&mut zip, &m.list(json!({}), game)?).map_err(|_| IO)?;
        zip.start_file("manifest.json", options).map_err(|_| IO)?;
        serde_json::to_writer(&mut zip, m).map_err(|_| IO)?;
        for (filename, key) in files {
            component(filename)?;
            zip.start_file(filename.as_str(), options).map_err(|_| IO)?;
            io::copy(
                &mut fs::File::open(self.blob(key)?).map_err(|_| IO)?,
                &mut zip,
            )
            .map_err(|_| IO)?;
        }
        let mut file = zip.finish().map_err(|_| IO)?;
        file.flush().map_err(|_| IO)?;
        file.rewind().map_err(|_| IO)?;
        Ok(file)
    }
}
