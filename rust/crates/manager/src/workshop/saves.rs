//! Parse the variable-length 2.x header, including custom scenario names.
use super::*;
use std::io::Read;
const INVALID: &str = "unsupported or damaged Factorio 2.x save header";
struct Header<'a>(&'a [u8]);
impl Header<'_> {
    fn bytes(&mut self, n: usize) -> Check<&[u8]> {
        let (head, tail) = self.0.split_at_checked(n).ok_or(INVALID)?;
        self.0 = tail;
        Ok(head)
    }
    fn number(&mut self, width: usize) -> Check<usize> {
        let n = self.bytes(1)?[0];
        if n != 255 {
            return Ok(n.into());
        }
        let mut full = [0; 4];
        full[..width].copy_from_slice(self.bytes(width)?);
        Ok(u32::from_le_bytes(full) as usize)
    }
    fn text(&mut self) -> Check<String> {
        let n = self.number(4)?;
        std::str::from_utf8(self.bytes(n)?)
            .map(String::from)
            .map_err(|_| INVALID)
    }
    fn version(&mut self) -> Check<String> {
        Ok(format!(
            "{}.{}.{}",
            self.number(2)?,
            self.number(2)?,
            self.number(2)?
        ))
    }
    fn manifest(&mut self) -> Check<Manifest> {
        let v = self.bytes(9)?;
        if v[..2] != [2, 0] {
            return Err(INVALID);
        }
        let game = format!(
            "2.{}.{}",
            u16::from_le_bytes([v[2], v[3]]),
            u16::from_le_bytes([v[4], v[5]])
        );
        for _ in 0..3 {
            self.text()?;
        }
        self.bytes(3)?;
        self.text()?;
        self.bytes(4)?;
        self.version()?;
        self.bytes(9)?;
        let count = self.number(4)?;
        if !(1..=2048).contains(&count) {
            return Err(INVALID);
        }
        let mut manifest = Manifest {
            version: game,
            channel: "pinned".into(),
            ..Default::default()
        };
        for _ in 0..count {
            let name = self.text()?;
            component(&name)?;
            let version = self.version()?;
            self.bytes(4)?;
            if manifest
                .mods
                .insert(
                    name,
                    Pin {
                        version,
                        enabled: true,
                    },
                )
                .is_some()
            {
                return Err(INVALID);
            }
        }
        if manifest
            .mods
            .get("base")
            .is_none_or(|p| p.version != manifest.version)
        {
            return Err(INVALID);
        }
        Ok(manifest)
    }
}

impl Workshop {
    pub(super) fn save_manifest(&self, id: &str, file: &str) -> Check<Manifest> {
        component(file)?;
        if !file.to_lowercase().ends_with(".zip") {
            return Err(INVALID);
        }
        let path = files::file(&self.instance(id)?, &format!("saves/{file}"), INVALID)?;
        save_archive::validate_publication(&path)?;
        let mut archive =
            zip::ZipArchive::new(fs::File::open(path).map_err(|_| IO)?).map_err(|_| INVALID)?;
        let mut result = None;
        for i in 0..archive.len() {
            let entry = archive.by_index(i).map_err(|_| INVALID)?;
            let mut bytes = Vec::new();
            match entry.name().rsplit('/').next() {
                Some("level.dat0") => flate2::read::ZlibDecoder::new(entry)
                    .take(1 << 20)
                    .read_to_end(&mut bytes),
                Some("level.dat" | "level-init.dat") => entry.take(1 << 20).read_to_end(&mut bytes),
                _ => continue,
            }
            .map_err(|_| INVALID)?;
            let m = Header(&bytes).manifest()?;
            if result.as_ref().is_some_and(|old| *old != m) {
                return Err("inconsistent save mod tables");
            }
            result = Some(m);
        }
        result.ok_or(INVALID)
    }
}
