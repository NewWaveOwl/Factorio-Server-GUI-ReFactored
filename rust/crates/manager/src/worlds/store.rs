use crate::{
    inspect::{Check, files},
    mods,
    tree::{self, Tree},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

pub type Table<T> = BTreeMap<String, T>;
pub const MISSING: &str = "unknown or missing world data";
pub const BUSY: &str = "world operation already in progress";
const MAX_BYTES: u64 = 1024 * 1024 * 1024;

pub trait Storage<T> {
    fn disk(self) -> Check<T>;
}
impl<T, E> Storage<T> for Result<T, E> {
    fn disk(self) -> Check<T> {
        self.map_err(|_| "world storage unavailable or write failed")
    }
}

pub fn id() -> Check<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).disk()?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

pub fn key(name: &str) -> Check<&str> {
    if name.len() != 32 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid storage identity");
    }
    Ok(name)
}

pub fn now() -> Check<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .disk()?
        .as_secs())
}

pub fn digest(data: &impl Serialize) -> Check<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(data).disk()?)
    ))
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Configuration {
    pub version: String,
    pub mods: Table<String>,
    pub installation: String,
    pub mod_files: String,
}

#[derive(Serialize, Deserialize)]
pub struct Server {
    pub install: PathBuf,
    pub config: Configuration,
    pub cap_mib: u32,
    pub saves: Table<Blob>,
    pub selected: Option<String>,
    pub schedule: Option<super::backup::Schedule>,
    pub settings: serde_json::Value,
    pub catalog: Option<super::map::Catalog>,
    pub preview: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Blob {
    pub key: String,
    pub sha256: String,
    pub created: u64,
    pub subsec_nanos: u32,
    pub bytes: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Index {
    pub version: u32,
    pub lab: String,
    pub servers: Table<Server>,
    pub backups: Table<super::backup::Backup>,
}

pub struct Lab {
    pub root: PathBuf,
    pub index: Index,
    pub trust: bool,
    _lock: File,
}

impl Lab {
    pub fn open(path: &Path, init: bool, trust: bool) -> Check<Self> {
        if init {
            fs::create_dir(path).map_err(|_| "choose a new private lab directory")?;
            for name in ["instances", "vault", "exports", "runs"] {
                fs::create_dir(path.join(name)).disk()?;
            }
            File::create_new(path.join("worlds.lock")).disk()?;
        }
        let root = tree::source(path)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .open(files::file(&root, "worlds.lock", MISSING)?)
            .disk()?;
        lock.try_lock().map_err(|_| BUSY)?;
        let index = if init {
            Index {
                version: 1,
                lab: id()?,
                servers: Table::new(),
                backups: Table::new(),
            }
        } else {
            files::json(&root, "worlds.json", "invalid world index")?
        };
        if index.version != 1 {
            return Err("unsupported world index");
        }
        Ok(Self {
            root,
            index,
            trust,
            _lock: lock,
        })
    }

    fn prepare_index(&self) -> Check<NamedTempFile> {
        let file = NamedTempFile::new_in(&self.root).disk()?;
        let bytes = serde_json::to_vec(&self.index).disk()?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("world index full");
        }
        io::Write::write_all(&mut file.as_file(), &bytes).disk()?;
        file.as_file().sync_all().disk()?;
        Ok(file)
    }

    pub fn commit(&self) -> Check<()> {
        self.prepare_index()?
            .persist(self.root.join("worlds.json"))
            .disk()?;
        sync_dir(&self.root)
    }

    // Reserve space for the exact index, including the next due time, before
    // copying a potentially large ZIP. Only an unpublished index permits rollback.
    pub fn commit_archive(&self, blob: &Blob, source: &Path, dir: &Path) -> Check<()> {
        let index = self.prepare_index()?;
        let path = blob.publish(source, dir)?;
        if index.persist(self.root.join("worlds.json")).is_err() {
            fs::remove_file(path).disk()?;
            return Err("could not publish world index");
        }
        sync_dir(&self.root)
    }

    pub fn server(&self, s: &str) -> Check<&Server> {
        self.index.servers.get(key(s)?).ok_or(MISSING)
    }

    pub fn edit(&mut self, s: &str) -> Check<&mut Server> {
        self.index.servers.get_mut(key(s)?).ok_or(MISSING)
    }

    pub fn dir(&self, s: &str) -> Check<PathBuf> {
        files::directory(&self.root, &format!("instances/{}", key(s)?))
    }

    // Recovery must still work after a save is lost. Only the component
    // walk's NotFound result means absence. Links, unreadable entries and
    // changes between inspection and opening must block the identity check.
    pub(super) fn live_identity(
        &self,
        server: &str,
        save: &Blob,
    ) -> Check<Option<same_file::Handle>> {
        let relative = format!("instances/{}/{}.zip", key(server)?, key(&save.key)?);
        let Some(path) = files::resolve(&self.root, &relative)? else {
            return Ok(None);
        };
        if !path.is_file() {
            return Err("expected regular live save");
        }
        let file = File::open(path).map_err(|_| "cannot inspect live save")?;
        same_file::Handle::from_file(file).map(Some).disk()
    }

    pub fn stopped(&self, s: &str) -> Check<()> {
        self.server(s)?;
        if files::resolve(&self.dir(s)?, ".runtime-owner")?.is_some()
            || files::resolve(&self.root, &format!("runs/{s}"))?.is_some()
        {
            return Err("busy or interrupted game job requires reconciliation");
        }
        Ok(())
    }

    pub fn configuration(&self, s: &str, install: &Path, version: &str) -> Check<Configuration> {
        let pack = files::directory(&self.dir(s)?, "mods")?;
        Ok(Configuration {
            version: version.into(),
            mods: mods::active(install, &pack, version)?,
            installation: Tree::read(install)?.key(),
            mod_files: Tree::read(&pack)?.key(),
        })
    }

    pub fn checked(&self, s: &str) -> Check<&Server> {
        self.stopped(s)?;
        let server = self.server(s)?;
        if self.configuration(s, &server.install, &server.config.version)? != server.config {
            return Err("configuration changed, register a new isolated instance");
        }
        Ok(server)
    }

    pub fn vault(&self) -> Check<PathBuf> {
        files::directory(&self.root, "vault")
    }

    pub fn save(&self, s: &str, name: &str) -> Check<(&str, &Blob)> {
        let server = self.server(s)?;
        let selected = if name == "Load Latest" {
            server
                .saves
                .iter()
                .min_by_key(|(n, b)| (std::cmp::Reverse((b.created, b.subsec_nanos)), *n))
        } else {
            server.saves.get_key_value(name)
        };
        selected.map(|(n, b)| (n.as_str(), b)).ok_or(MISSING)
    }

    pub fn available(&self, s: &str, name: &str) -> Check<()> {
        if !server_runtime::save_name_allowed(name)
            || name.len() > 100
            || self
                .server(s)?
                .saves
                .keys()
                .any(|n| n.eq_ignore_ascii_case(name))
        {
            return Err("choose an unused ZIP filename");
        }
        Ok(())
    }

    pub fn insert(
        &mut self,
        s: &str,
        name: &str,
        path: &Path,
        expected: Option<&str>,
    ) -> Check<Blob> {
        self.stopped(s)?;
        self.available(s, name)?;
        let blob = Blob::plan(path, expected)?;
        self.edit(s)?.saves.insert(name.into(), blob.clone());
        self.commit_archive(&blob, path, &self.dir(s)?)?;
        Ok(blob)
    }
}

fn sync_dir(dir: &Path) -> Check<()> {
    #[cfg(unix)]
    File::open(dir).and_then(|f| f.sync_all()).disk()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn hash(path: &Path) -> Check<String> {
    let mut sha = Sha256::new();
    let mut input = File::open(path).disk()?.take(MAX_BYTES + 1);
    if io::copy(&mut input, &mut sha).disk()? > MAX_BYTES {
        return Err("archive exceeds 1 GiB");
    }
    Ok(format!("{:x}", sha.finalize()))
}

impl Blob {
    pub fn validate_copy(&self, path: &Path) -> Check<()> {
        if hash(path)? != self.sha256 {
            return Err("world hash mismatch");
        }
        save_archive::validate_publication(path)
    }

    pub fn path(&self, dir: &Path) -> Check<PathBuf> {
        files::file(dir, &format!("{}.zip", key(&self.key)?), MISSING)
    }

    pub fn verify(&self, dir: &Path) -> Check<PathBuf> {
        let path = self.path(dir)?;
        self.validate_copy(&path)?;
        Ok(path)
    }

    pub fn plan(source: &Path, expected: Option<&str>) -> Check<Self> {
        let meta = fs::symlink_metadata(source).disk()?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err("invalid or oversized archive");
        }
        let before = hash(source)?;
        if expected.is_some_and(|h| h != before) {
            return Err("source archive hash mismatch");
        }
        let created = SystemTime::now().duration_since(UNIX_EPOCH).disk()?;
        Ok(Self {
            key: id()?,
            sha256: before,
            created: created.as_secs(),
            subsec_nanos: created.subsec_nanos(),
            bytes: meta.len(),
        })
    }

    fn publish(&self, source: &Path, dir: &Path) -> Check<PathBuf> {
        let mut tmp = NamedTempFile::new_in(dir).disk()?;
        let bytes = io::copy(
            &mut File::open(source).disk()?.take(MAX_BYTES + 1),
            &mut tmp,
        )
        .disk()?;
        tmp.as_file().sync_all().disk()?;
        if bytes != self.bytes || hash(source)? != self.sha256 {
            return Err("save changed during transfer");
        }
        self.validate_copy(tmp.path())?;
        let path = dir.join(format!("{}.zip", key(&self.key)?));
        tmp.persist_noclobber(&path).disk()?;
        if let Err(error) = sync_dir(dir) {
            fs::remove_file(path).disk()?;
            return Err(error);
        }
        Ok(path)
    }
}

pub fn stage(source: &Path, dir: &Path, expected: Option<&str>) -> Check<Blob> {
    let blob = Blob::plan(source, expected)?;
    blob.publish(source, dir)?;
    Ok(blob)
}
