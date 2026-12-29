//! Per-source and per-server indexes. Old dumps survive for diagnosis only.
//! Clear the ready flag before any refresh so failure cannot expose stale data.
mod game;
use crate::{
    inspect::{self, Catalog, Check, Config, files},
    mods,
    tree::{self, Tree},
};
pub(crate) use game::check_version;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

const ERROR: &str = "cannot publish discovery catalog";
const INVALID: &str = "invalid discovery source";

#[derive(Serialize)]
pub struct ResultInfo {
    slot: String,
    fingerprint: String,
    enabled_mods: usize,
    prototypes: usize,
}

fn publish(location: &Path, value: &impl Serialize) -> Check<()> {
    let file = tempfile::NamedTempFile::new_in(location).map_err(|_| ERROR)?;
    serde_json::to_writer(file.as_file(), value).map_err(|_| ERROR)?;
    file.persist(location.join("current.json"))
        .map_err(|_| ERROR)?;
    Ok(())
}

fn open_slot(cache: &Path, slot: &str) -> Check<(PathBuf, fs::File)> {
    if !cache.exists() {
        fs::create_dir(cache).map_err(|_| ERROR)?;
    }
    let location = cache.join(slot);
    let lock = if let Some(path) = files::resolve(cache, slot)? {
        fs::File::open(files::file(&path, "discovery.lock", ERROR)?).map_err(|_| ERROR)?
    } else {
        fs::create_dir(&location).map_err(|_| ERROR)?;
        fs::File::create_new(location.join("discovery.lock")).map_err(|_| ERROR)?
    };
    lock.try_lock().map_err(|_| "discovery already running")?;
    publish(&location, &json!({"state":"stale","writes_enabled":false}))?;
    Ok((location, lock))
}

pub(crate) fn slot_id(root: &Path, id: &str) -> String {
    format!("{:x}", Sha256::digest(format!("{}\0{id}", root.display())))
}

pub(crate) fn fingerprint(game: &Tree, mods: &Tree, version: &str, exe: &Path) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!(
            "{}{}{}:{}",
            game.key(),
            mods.key(),
            version,
            exe.display()
        ))
    )
}

fn catalog_server(root: &Path, id: &str) -> Check<inspect::Server> {
    let config: Config = files::json(root, "conf.json", INVALID)?;
    let catalog: Catalog = files::json(
        root,
        &format!("{}/servers.json", config.servers_root),
        INVALID,
    )?;
    catalog
        .servers
        .unwrap_or_default()
        .into_iter()
        .find(|s| s.id == id)
        .ok_or("unknown server")
}

pub async fn discover(source: &Path, id: &str, cache: &Path) -> Check<ResultInfo> {
    discover_checked(source, id, cache, |_| Ok(())).await
}

pub(crate) async fn discover_checked(
    source: &Path,
    id: &str,
    cache: &Path,
    validate: impl Fn(&inspect::Server) -> Check<()>,
) -> Check<ResultInfo> {
    let root = tree::source(source)?;
    let cache = tree::outside(&root, cache)?;
    let slot = slot_id(&root, id);
    let (location, _lock) = open_slot(&cache, &slot)?;
    if !inspect::snapshot(&root).await.ok() {
        return Err(INVALID);
    }
    let server = catalog_server(&root, id)?;
    validate(&server)?;
    let install = files::directory(&root, &server.paths["version_dir"])?;
    let mods = files::directory(&root, &server.paths["mods_dir"])?;
    let binary = files::file(&root, &server.paths["factorio_binary"], INVALID)?;
    let exe = binary.strip_prefix(&install).map_err(|_| INVALID)?;
    let game_tree = Tree::read(&install)?;
    let mod_tree = Tree::read(&mods)?;
    let fingerprint = fingerprint(&game_tree, &mod_tree, &server.version, exe);
    let lab = tempfile::tempdir().map_err(|_| ERROR)?;
    let work = lab.path();
    let game = work.join("game");
    game_tree.copy(&install, &game)?;
    mod_tree.copy(&mods, &work.join("mods"))?;
    let enabled = mods::active(&game, &work.join("mods"), &server.version)?;
    let prototypes = game::dump(work, &game.join(exe), &server.version)?;
    if mods::active(&game, &work.join("mods"), &server.version)? != enabled
        || game_tree != Tree::read(&install)?
        || mod_tree != Tree::read(&mods)?
    {
        return Err("discovery configuration changed");
    }
    let result = ResultInfo {
        slot,
        fingerprint,
        enabled_mods: enabled.len(),
        prototypes,
    };
    let output = tempfile::Builder::new()
        .prefix("catalog-")
        .tempdir_in(&location)
        .map_err(|_| ERROR)?;
    for name in ["data-raw-dump.json", "mod-settings-dump.json"] {
        let relative = format!("script-output/{name}");
        if name == "mod-settings-dump.json" && files::resolve(work, &relative)?.is_none() {
            continue;
        }
        let path = files::file(work, &relative, ERROR)?;
        fs::copy(path, output.path().join(name)).map_err(|_| ERROR)?;
    }
    // The catalog can change while the isolated game is running.
    validate(&catalog_server(&root, id)?)?;
    let directory = output.keep();
    publish(
        &location,
        &json!({
            "state": "ready",
            "server_id": id,
            "version": server.version,
            "configuration": result,
            "mods": enabled,
            "directory": directory.file_name().and_then(|s|s.to_str()).ok_or(ERROR)?,
            "writes_enabled": false,
            "runtime_available": false
        }),
    )?;
    Ok(result)
}
