//! Only enumerate scenarios inside the selected, verified installation and pack.
use super::*;
use std::io::Read;

fn segment(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id.len() <= 160
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
}

fn describe(owner: &str, id: &str, meta: &[u8], locale: &[u8]) -> Option<Value> {
    if !segment(id) || !segment(owner) || (owner == "base" && id == "freeplay") {
        return None;
    }
    let meta: Value = serde_json::from_slice(meta).ok()?;
    let text = std::str::from_utf8(locale).unwrap_or_default();
    let field = |key: &str, default: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .unwrap_or(default)
            .chars()
            .take(1200)
            .collect::<String>()
            .replace("\\n", "\n")
    };
    Some(
        json!({"id":format!("{owner}/{id}"),"title":field("scenario-name=",id),
        "description":field("description=","Scenario rules and starting conditions are managed in game."),
        "multiplayer":meta["multiplayer-compatible"]==true,"order":meta["order"]}),
    )
}

fn bytes(path: &Path, name: &str) -> Option<Vec<u8>> {
    let file = files::file(path, name, INVALID).ok()?;
    let mut buf = Vec::new();
    fs::File::open(file)
        .ok()?
        .take(65536)
        .read_to_end(&mut buf)
        .ok()?;
    Some(buf)
}

fn folder(path: &Path, owner: &str, out: &mut Vec<Value>) -> Result<()> {
    let Ok(dir) = files::directory(path, "scenarios") else {
        return Ok(());
    };
    for entry in fs::read_dir(&dir)?.take(128) {
        let id = entry?.file_name().to_string_lossy().into_owned();
        if !segment(&id) {
            continue;
        }
        let root = files::directory(&dir, &id)?;
        if files::file(&root, "control.lua", INVALID).is_err() {
            continue;
        }
        let desc = bytes(&root, "description.json").unwrap_or_default();
        let locale = bytes(&root, &format!("locale/en/{id}.cfg")).unwrap_or_default();
        if let Some(row) = describe(owner, &id, &desc, &locale) {
            out.push(row)
        }
    }
    Ok(())
}

fn archive(path: &Path, owner: &str, out: &mut Vec<Value>) -> Option<()> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path).ok()?).ok()?;
    let entries: Vec<_> = zip
        .file_names()
        .filter_map(|name| {
            let path = name.strip_suffix("/control.lua")?;
            let (prefix, id) = path.split_once("/scenarios/")?;
            (!prefix.contains('/') && segment(id)).then(|| (path.to_owned(), id.to_owned()))
        })
        .take(128)
        .collect();
    for (dir, id) in entries {
        let mut read = |name: &str| {
            let mut buf = Vec::new();
            zip.by_name(&format!("{dir}/{name}"))
                .ok()?
                .take(65536)
                .read_to_end(&mut buf)
                .ok()?;
            Some(buf)
        };
        let Some(desc) = read("description.json") else {
            continue;
        };
        let locale = read(&format!("locale/en/{id}.cfg")).unwrap_or_default();
        if let Some(row) = describe(owner, &id, &desc, &locale) {
            out.push(row)
        }
    }
    Some(())
}

pub(super) fn discover(install: &Path, dir: &Path, version: &str) -> Result<Vec<Value>> {
    let packages = crate::mods::packages(install, dir)?;
    let selected = crate::mods::selected(&packages, dir, version)?;
    let mut rows = Vec::new();
    for package in packages {
        let info = package.info;
        if selected.get(&info.name) != Some(&info.version) {
            continue;
        }
        if package.path.is_dir() {
            folder(&package.path, &info.name, &mut rows)?
        } else {
            archive(&package.path, &info.name, &mut rows);
        }
        if rows.len() > 256 {
            return Err(Error::invalid("Too many scenarios"));
        }
    }
    rows.sort_by_key(|v| (v["order"].to_string(), v["id"].to_string()));
    Ok(rows)
}
