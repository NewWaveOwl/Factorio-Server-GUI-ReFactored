//! M5 works exclusively in a private, disposable copy. One writer per lab.
mod apply;
mod archive;
mod commands;
mod http;
#[cfg(feature = "dashboard")]
pub(crate) mod installed;
mod inventory;
mod plan;
pub(crate) mod portal;
mod saves;
pub(crate) mod settings;
mod versions;

use crate::{
    inspect::{self, Check, Config, files},
    migration::policy,
    mods::{self, Info},
    tree::{self, Tree},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::watch;

const IO: &str = "workshop storage failure";
const BAD: &str = "invalid workshop input";
const MISSING: &str = "unknown server";
const BUSY: &str = "instance busy or ownership unknown";
const CANCEL: &str = "operation canceled";
type Map<T> = BTreeMap<String, T>;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Pin {
    version: String,
    enabled: bool,
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: String,
    #[serde(default)]
    channel: String,
    mods: Map<Pin>,
    #[serde(default)]
    settings: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Instance {
    installed: Manifest,
    desired: Option<Manifest>,
    backup: Option<Manifest>,
    generation: u64,
    fingerprint: String,
    catalog: Option<Value>,
}
#[derive(Serialize, Deserialize, Clone)]
struct Asset {
    info: Info,
    digest: String,
}
#[derive(Serialize, Deserialize, Clone)]
struct Game {
    directory: String,
    binary: String,
    bundled: Map<Info>,
    digest: String,
}
#[derive(Serialize, Deserialize, Clone)]
struct SharedPack {
    key: String,
    files: Map<String>,
}
#[derive(Serialize, Deserialize, Clone, Default)]
struct State {
    revision: u64,
    servers: Map<Instance>,
    library: Map<Asset>,
    versions: Map<Game>,
    downloads: Map<String>,
    presets: Map<Manifest>,
    packs: Map<Manifest>,
    // Old token-only 'shares' cannot establish which files were authorized.
    // Deliberately ignore them when opening a pre-snapshot workshop.
    #[serde(default)]
    shared_packs: Map<SharedPack>,
    last_transaction: Option<String>,
}
impl State {
    fn server(&self, id: &str) -> Check<&Instance> {
        self.servers.get(id).ok_or(MISSING)
    }
    fn references(&self) -> impl Iterator<Item = &Manifest> {
        self.servers
            .values()
            .flat_map(|s| {
                std::iter::once(&s.installed)
                    .chain(&s.desired)
                    .chain(&s.backup)
            })
            .chain(self.presets.values())
            .chain(self.packs.values())
    }
}
struct Workshop {
    root: PathBuf,
    servers: String,
    _lock: fs::File,
    progress: watch::Sender<Value>,
    cancel: watch::Sender<bool>,
    viewers: std::sync::Mutex<Map<String>>,
    credentials: std::sync::Mutex<Option<portal::Credentials>>,
}
fn token() -> Check<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| IO)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}
fn digest(path: &Path) -> Check<String> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path).map_err(|_| IO)?, &mut hash).map_err(|_| IO)?;
    Ok(format!("{:x}", hash.finalize()))
}
fn atomic(path: &Path, data: &impl Serialize) -> Check<()> {
    let tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or(IO)?).map_err(|_| IO)?;
    serde_json::to_writer(tmp.as_file(), data).map_err(|_| IO)?;
    if tmp.as_file().metadata().map_err(|_| IO)?.len() > 8 << 20 {
        return Err("state too large");
    }
    tmp.as_file().sync_all().map_err(|_| IO)?;
    tmp.persist(path).map_err(|_| IO)?;
    Ok(())
}
fn component(name: &str) -> Check<()> {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if !files::portable(name)
        || name.len() > 240
        || name.contains(['/', '<', '>', '"', '|', '?', '*'])
        || name.chars().any(char::is_control)
        || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4
    {
        return Err(BAD);
    }
    Ok(())
}
fn version(v: &str) -> Check<()> {
    let [a, b, c] = mods::version(v)?;
    if format!("{a}.{b}.{c}") != v {
        return Err(BAD);
    }
    Ok(())
}
impl Workshop {
    fn snapshot(&self) -> PathBuf {
        self.root.join("snapshot")
    }
    fn servers(&self) -> PathBuf {
        self.snapshot().join(&self.servers)
    }
    fn instance(&self, id: &str) -> Check<PathBuf> {
        component(id)?;
        files::directory(&self.servers(), &format!("instances/{id}"))
    }
    fn read(&self) -> Check<State> {
        files::json(&self.root, "state.json", IO)
    }
    fn commit(&self, state: &mut State) -> Check<()> {
        state.revision += 1;
        atomic(&self.root.join("state.json"), state)
    }
    fn event(&self, server: &str, phase: &str, bytes: u64) -> Check<()> {
        if *self.cancel.borrow() {
            return Err(CANCEL);
        }
        self.progress
            .send_replace(json!({"server":server,"phase":phase,"bytes":bytes}));
        Ok(())
    }
    fn blob(&self, key: &str) -> Check<PathBuf> {
        if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(BAD);
        }
        let file = files::file(&self.root, &format!("objects/{key}"), IO)?;
        if digest(&file)? != key {
            return Err("library checksum mismatch");
        }
        Ok(file)
    }
    fn store(&self, path: &Path) -> Check<String> {
        let key = digest(path)?;
        let target = self.root.join("objects").join(&key);
        if !target.exists() {
            let tmp = tempfile::NamedTempFile::new_in(self.root.join("objects")).map_err(|_| IO)?;
            fs::copy(path, tmp.path()).map_err(|_| IO)?;
            tmp.persist_noclobber(target).map_err(|_| IO)?;
        }
        self.blob(&key)?;
        Ok(key)
    }
}

async fn initialize(source: &Path, lab: &Path) -> Check<()> {
    let source = tree::source(source)?;
    let lab = tree::outside(&source, lab)?;
    if lab.exists() || !inspect::snapshot(&source).await.ok() {
        return Err("need a clean source and a new workshop");
    }
    let tmp = tempfile::tempdir_in(lab.parent().ok_or(IO)?).map_err(|_| IO)?;
    let snapshot = tmp.path().join("snapshot");
    Tree::read(&source)?.copy(&source, &snapshot)?;
    let conf: Config = files::json(&snapshot, "conf.json", BAD)?;
    policy::isolate(&snapshot, &lab.join("snapshot"), &conf)?;
    for dir in ["objects", "transactions", "catalogs"] {
        fs::create_dir(tmp.path().join(dir)).map_err(|_| IO)?;
    }
    let workshop = open(tmp.path())?;
    let state = workshop.inventory(&conf).await?;
    atomic(&tmp.path().join("state.json"), &state)?;
    drop(workshop);
    fs::rename(tmp.path(), lab).map_err(|_| IO)
}

fn open(path: &Path) -> Check<Workshop> {
    let root = tree::source(path)?;
    let snapshot = files::directory(&root, "snapshot")?;
    let conf: Config = files::json(&snapshot, "conf.json", BAD)?;
    files::directory(&snapshot, &conf.servers_root)?;
    for name in ["objects", "transactions", "catalogs"] {
        files::directory(&root, name)?;
    }
    files::resolve(&root, "workshop.lock")?;
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("workshop.lock"))
        .map_err(|_| IO)?;
    lock.try_lock().map_err(|_| "workshop already open")?;
    Ok(Workshop {
        root,
        servers: conf.servers_root,
        _lock: lock,
        progress: watch::channel(json!({"phase":"idle"})).0,
        cancel: watch::channel(false).0,
        viewers: Default::default(),
        credentials: Default::default(),
    })
}
pub async fn serve(source: Option<&Path>, lab: &Path) -> Check<()> {
    if let Some(src) = source {
        initialize(src, lab).await?;
    }
    let workshop = open(lab)?;
    policy::verify_location(&workshop.snapshot())?;
    workshop.recover()?;
    workshop.reconcile_inventory()?;
    if !inspect::snapshot(&workshop.snapshot()).await.ok() {
        return Err("workshop inspection failed");
    }
    http::run(Arc::new(workshop)).await
}
