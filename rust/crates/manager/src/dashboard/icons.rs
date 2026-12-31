//! Private, immutable thumbnails from the verified discovery snapshot.
//! Prototype paths are never accepted over HTTP or returned to the viewer.
use crate::{inspect::files, mods};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
pub struct Icons {
    pub ids: BTreeMap<String, usize>,
    images: Vec<String>,
}

impl Icons {
    pub fn image(&self, id: usize) -> Option<Vec<u8>> {
        STANDARD.decode(self.images.get(id)?).ok()
    }
}

enum Package {
    Directory(PathBuf),
    Archive(zip::ZipArchive<File>, String),
}

pub(super) fn mod_thumbnail(path: PathBuf) -> Option<String> {
    source(path)?.icon("thumbnail.png").and_then(thumbnail)
}

fn package(path: PathBuf) -> Option<(mods::Info, Package)> {
    let info = if path.is_dir() {
        files::json(&path, "info.json", "missing").ok()?
    } else if path.extension()?.to_str()?.eq_ignore_ascii_case("zip") {
        mods::info_zip(&path).ok()?
    } else {
        return None;
    };
    Some((info, source(path)?))
}

fn source(path: PathBuf) -> Option<Package> {
    if path.is_dir() {
        Some(Package::Directory(path))
    } else {
        let zip = zip::ZipArchive::new(File::open(&path).ok()?).ok()?;
        let prefix = zip.file_names().find_map(|name| {
            name.strip_suffix("/info.json")
                .filter(|dir| !dir.contains('/'))
                .map(str::to_owned)
        })?;
        Some(Package::Archive(zip, prefix))
    }
}

const MAX_PNG: u64 = 2 * 1024 * 1024;

fn read_png(reader: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_PNG + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= MAX_PNG as usize).then_some(bytes)
}

impl Package {
    fn icon(&mut self, path: &str) -> Option<Vec<u8>> {
        if !files::portable(path) || !path.ends_with(".png") {
            return None;
        }
        match self {
            Self::Directory(dir) => {
                read_png(File::open(files::file(dir, path, "missing").ok()?).ok()?)
            }
            Self::Archive(zip, prefix) => {
                let entry = zip.by_name(&format!("{prefix}/{path}")).ok()?;
                if !entry.is_file() || entry.is_symlink() || entry.size() > MAX_PNG {
                    return None;
                }
                read_png(entry)
            }
        }
    }
}

// Decode and re-encode pixels only. Older icon strips contain smaller mipmaps
// to the right of the full-size square.
fn thumbnail(bytes: Vec<u8>) -> Option<String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, size) = reader.info().size();
    if !(1..=512).contains(&size)
        || width < size
        || width > 2 * size
        || reader.info().animation_control.is_some()
    {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    reader.finish().ok()?;
    let mut pixels = Vec::new();
    let channels = info.color_type.samples();
    for y in 0..24 {
        for x in 0..24 {
            let i = ((y * size / 24) * width + x * size / 24) as usize * channels;
            pixels.extend_from_slice(buf.get(i..i + channels)?);
        }
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 24, 24);
    encoder.set_color(info.color_type);
    encoder
        .write_header()
        .ok()?
        .write_image_data(&pixels)
        .ok()?;
    Some(STANDARD.encode(out))
}

fn resolve(packages: &mut BTreeMap<String, Package>, reference: &str) -> Option<String> {
    let (owner, path) = reference.strip_prefix("__")?.split_once("__/")?;
    thumbnail(packages.get_mut(owner)?.icon(path)?)
}

pub fn build(
    dump: &Path,
    game: &Path,
    mods: &Path,
    active: &BTreeMap<String, String>,
) -> Option<Icons> {
    let mut packages = BTreeMap::new();
    for dir in [files::directory(game, "data").ok()?, mods.to_path_buf()] {
        for entry in fs::read_dir(&dir).ok()? {
            let name = entry.ok()?.file_name();
            let Some(path) = files::resolve(&dir, name.to_str()?).ok()? else {
                continue;
            };
            if let Some((info, package)) = package(path)
                && active.get(&info.name) == Some(&info.version)
            {
                packages.insert(info.name, package);
            }
        }
    }
    let file = File::open(dump).ok()?;
    if file.metadata().ok()?.len() > 256 * 1024 * 1024 {
        return None;
    }
    let raw: Value = serde_json::from_reader(std::io::BufReader::new(file)).ok()?;
    let mut icons = Icons::default();
    let mut known = BTreeMap::new();
    let mut bytes = 0;
    for (group, entries) in raw.as_object()? {
        for (name, proto) in entries.as_object()? {
            // All item-derived prototypes carry stack_size, including modded tools.
            let kind = match group.as_str() {
                "fluid" | "technology" | "resource" => group.as_str(),
                "item" | "tool" => "item",
                _ if proto["stack_size"].is_u64() => "item",
                _ => continue,
            };
            if name.len() > 200 || proto["name"] != *name || proto["type"] != *group {
                continue;
            }
            let Some(reference) = proto["icon"]
                .as_str()
                .or_else(|| proto["icons"][0]["icon"].as_str())
            else {
                continue;
            };
            if reference.len() > 512 {
                continue;
            }
            if known.len() >= 4096 || bytes >= 4 * 1024 * 1024 || icons.ids.len() >= 4096 {
                return Some(icons);
            }
            let index = known.entry(reference).or_insert_with(|| {
                let png = resolve(&mut packages, reference)?;
                bytes += png.len();
                icons.images.push(png);
                Some(icons.images.len() - 1)
            });
            if let Some(id) = *index {
                icons.ids.insert(format!("{kind}/{name}"), id);
            }
        }
    }
    Some(icons)
}
