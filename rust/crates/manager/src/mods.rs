//! Resolve the installed set from each game's own data and mod directories.
use crate::inspect::{Check, files};
use flate2::read::DeflateDecoder;
use rawzip::{CompressionMethod, ZipArchive};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Read, path::Path};

const INVALID: &str = "invalid installed mod metadata";
const MISSING: &str = "missing or incompatible enabled mod dependency";

#[derive(Deserialize)]
struct List {
    mods: Vec<Choice>,
}
#[derive(Deserialize)]
struct Choice {
    name: String,
    enabled: bool,
    version: Option<String>,
}
#[derive(Deserialize, Serialize, Clone)]
pub(crate) struct Info {
    pub(crate) name: String,
    // Bundled core metadata has no version. Only enabled selections require one.
    #[serde(default)]
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) factorio_version: String,
    #[serde(default)]
    pub(crate) dependencies: Vec<String>,
}

pub(crate) fn info_zip(file: &Path) -> Check<Info> {
    let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
    let archive = ZipArchive::from_file(fs::File::open(file).map_err(|_| INVALID)?, &mut buffer)
        .map_err(|_| INVALID)?;
    let mut entries = archive.entries(&mut buffer);
    let mut result = None;
    while let Some(entry) = entries.next_entry().map_err(|_| INVALID)? {
        let path = entry.file_path();
        let name = std::str::from_utf8(path.as_bytes()).map_err(|_| INVALID)?;
        if name.split('/').count() != 2 || !name.ends_with("/info.json") {
            continue;
        }
        if result.is_some() || entry.mode().is_symlink() || entry.flags().is_encrypted() {
            return Err(INVALID);
        }
        let local = archive.get_entry(entry.wayfinder()).map_err(|_| INVALID)?;
        let mut bytes = Vec::new();
        let reader = local.reader();
        match entry.compression_method() {
            CompressionMethod::STORE => local
                .verifying_reader(reader)
                .take(1048577)
                .read_to_end(&mut bytes),
            CompressionMethod::DEFLATE => local
                .verifying_reader(DeflateDecoder::new(reader))
                .take(1048577)
                .read_to_end(&mut bytes),
            _ => return Err(INVALID),
        }
        .map_err(|_| INVALID)?;
        if bytes.len() > 1048576 {
            return Err(INVALID);
        }
        result = Some(serde_json::from_slice(&bytes).map_err(|_| INVALID)?);
    }
    result.ok_or(INVALID)
}

pub(crate) fn version(text: &str) -> Check<[u32; 3]> {
    let mut result = [0; 3];
    for (i, n) in text.split('.').enumerate() {
        *result.get_mut(i).ok_or(INVALID)? = n.parse().map_err(|_| INVALID)?;
    }
    Ok(result)
}

pub(crate) fn dependency(text: &str, active: &BTreeMap<String, String>) -> Check<()> {
    let text = text.trim();
    // The 2.1 lab loads successfully with absent "+" suggestions.
    let optional = text.starts_with(['?', '+']) || text.starts_with("(?)");
    let conflict = text.starts_with('!');
    let text = text
        .strip_prefix("(?)")
        .unwrap_or(text)
        .trim_start_matches(['?', '!', '~', '+'])
        .trim();
    let pos = text.find(['<', '>', '=']).unwrap_or(text.len());
    let (name, rule) = text.split_at(pos);
    let Some(found) = active.get(name.trim()) else {
        return if optional || conflict {
            Ok(())
        } else {
            Err(MISSING)
        };
    };
    let matches = if rule.is_empty() {
        true
    } else {
        let op =
            rule.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c.is_whitespace());
        let wanted = version(rule[op.len()..].trim())?;
        let actual = version(found)?;
        match op {
            ">=" => actual >= wanted,
            "<=" => actual <= wanted,
            "=" => actual == wanted,
            ">" => actual > wanted,
            "<" => actual < wanted,
            _ => return Err(INVALID),
        }
    };
    if matches == conflict {
        return Err(MISSING);
    }
    Ok(())
}

pub fn active(game: &Path, mods: &Path, pinned: &str) -> Check<BTreeMap<String, String>> {
    // Match the Go release selector against the pinned major.minor series.
    let [major, minor, _] = version(pinned)?;
    let series = format!("{major}.{minor}");
    let list: List = files::json(mods, "mod-list.json", INVALID)?;
    let mut available = Vec::new();
    for directory in [game.join("data"), mods.to_owned()] {
        for entry in fs::read_dir(&directory).map_err(|_| INVALID)? {
            let entry = entry.map_err(|_| INVALID)?;
            let name = entry.file_name().into_string().map_err(|_| INVALID)?;
            let path = files::resolve(&directory, &name)?.ok_or(INVALID)?;
            if path.is_dir() && files::resolve(&path, "info.json")?.is_some() {
                available.push(files::json::<Info>(&path, "info.json", INVALID)?)
            } else if path.is_file() && name.to_lowercase().ends_with(".zip") {
                available.push(info_zip(&path)?)
            }
        }
    }
    let mut active = BTreeMap::new();
    let mut deps = Vec::new();
    for choice in list.mods.into_iter().filter(|c| c.enabled) {
        let mut candidates = available.iter().filter(|m| {
            m.name == choice.name && choice.version.as_ref().is_none_or(|v| v == &m.version)
        });
        let info = candidates.next().ok_or(MISSING)?;
        version(&info.version)?;
        if !info.factorio_version.is_empty() && info.factorio_version != series {
            return Err("enabled mod targets a different Factorio version");
        }
        if candidates.next().is_some()
            || active
                .insert(info.name.clone(), info.version.clone())
                .is_some()
        {
            return Err("ambiguous enabled mod version");
        }
        deps.extend(&info.dependencies);
    }
    if active.get("base").map(String::as_str) != Some(pinned) {
        return Err("base version differs from server");
    }
    for dep in deps {
        dependency(dep, &active)?;
    }
    Ok(active)
}
