//! The state file is the commit point. Before it changes, the journal and
//! runtime lease protect every rename. Recovery itself can be interrupted.
use super::*;
use crate::discovery;

#[derive(Deserialize)]
#[serde(untagged)]
enum Pending {
    Apply(Intent),
    Removal(versions::Removal),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    id: String,
    transaction: String,
    generation: u64,
}
impl Game {
    fn check_catalog(&self, version: &str, row: &inspect::Server) -> Check<()> {
        if row.version != version
            || row.paths.get("version_dir") != Some(&self.directory)
            || row.paths.get("factorio_binary") != Some(&self.binary)
            || row.paths.get("base_mod_dir").is_some_and(|path| {
                !path.is_empty() && path != &format!("{}/data/base", self.directory)
            })
        {
            return Err("installation changed outside workshop");
        }
        Ok(())
    }
}

impl Workshop {
    pub(super) fn recover(&self) -> Check<()> {
        let Some(pending) = files::resolve(&self.root, "pending.json")? else {
            return Ok(());
        };
        let state = self.read()?;
        match files::json(&self.root, "pending.json", IO)? {
            Pending::Apply(op) => self.reconcile_apply(&state, op)?,
            Pending::Removal(op) => self.reconcile_removal(&state, op)?,
        }
        fs::remove_file(pending).map_err(|_| IO)
    }
    fn reconcile_apply(&self, state: &State, op: Intent) -> Check<()> {
        component(&op.transaction)?;
        let server = state.server(&op.id)?;
        let instance = self.instance(&op.id)?;
        let dir = files::directory(&self.root, &format!("transactions/{}", op.transaction))?;
        let committed = state.last_transaction.as_ref() == Some(&op.transaction);
        if server.generation != op.generation + u64::from(committed) {
            return Err("unexpected generation during recovery");
        }
        let marker = files::resolve(&instance, ".runtime-owner")?;
        let ours = marker
            .as_ref()
            .is_some_and(|path| same_file::is_same_file(path, dir.join("lease")).unwrap_or(false));
        if !committed && files::resolve(&dir, "old")?.is_some() {
            if !ours {
                return Err(BUSY);
            }
            // Restore metadata first. The final rename consumes 'old', which
            // is also the marker that restoration is still needed.
            replace(
                &dir.join("servers.json"),
                &self.servers().join("servers.json"),
            )?;
            if let Some(ini) = files::resolve(&dir, "config.ini")? {
                replace(&ini, &instance.join("config/config.ini"))?;
            }
            if let Some(mods) = files::resolve(&instance, "mods")? {
                fs::rename(mods, dir.join("rejected")).map_err(|_| IO)?;
            }
            fs::rename(dir.join("old"), instance.join("mods")).map_err(|_| IO)?;
        }
        if ours {
            fs::remove_file(instance.join(".runtime-owner")).map_err(|_| IO)?;
        }
        Ok(())
    }
    pub(super) async fn apply(&self, state: &mut State, id: &str, rollback: bool) -> Check<Value> {
        let server = state.server(id)?;
        let manifest = if rollback {
            &server.backup
        } else {
            &server.desired
        }
        .clone()
        .ok_or("no manifest available")?;
        if !state.issues(&manifest).is_empty() {
            return Err("resolve preview conflicts before applying");
        }
        let op = Intent {
            id: id.to_owned(),
            transaction: token()?,
            generation: server.generation,
        };
        let dir = self.root.join("transactions").join(&op.transaction);
        fs::create_dir(&dir).map_err(|_| IO)?;
        atomic(&dir.join("lease"), &op)?;
        atomic(&self.root.join("pending.json"), &op)?;
        let result = self.publish(state, &op, &dir, manifest, rollback).await;
        self.recover()?;
        result
    }
    async fn publish(
        &self,
        state: &mut State,
        op: &Intent,
        dir: &Path,
        m: Manifest,
        rollback: bool,
    ) -> Check<Value> {
        let id = &op.id;
        let instance = self.instance(id)?;
        // Link a complete marker with create-new semantics. Never steal or
        // remove another process's reservation, including after a crash.
        fs::hard_link(dir.join("lease"), instance.join(".runtime-owner")).map_err(|_| BUSY)?;
        self.event(id, "staging", 0)?;
        let server = state.server(id)?;
        let old = files::directory(&instance, "mods")?;
        if Tree::read(&old)?.key() != server.fingerprint {
            return Err("installed mods changed outside this workshop");
        }
        let game = &state.versions[&m.version];
        let install = files::directory(&self.snapshot(), &game.directory)?;
        if Tree::read(&install)?.key() != game.digest {
            return Err("installation changed");
        }
        // Reverification runs discovery against the actual installed files.
        // It must not rewrite them or rotate away the last distinct backup.
        let changed = server.installed != m;
        let expected = if changed {
            self.validate_restore_point(state, server, &old, &m.version)?;
            let stage = dir.join("new");
            if rollback {
                let (backup, hash) = self.backup_source(server)?;
                let tree = Tree::read(&backup)?;
                if hash != tree.key() {
                    return Err("backup changed");
                }
                tree.copy(&backup, &stage)?;
            } else {
                self.stage(state, &m, &old, &stage, id)?;
            }
            let expected = Tree::read(&stage)?.key();
            mods::active(&install, &stage, &m.version)?;
            self.event(id, "publishing", 0)?;
            self.swap(dir, server, state, &m, id)?;
            expected
        } else {
            server.fingerprint.clone()
        };
        self.event(id, "discovering", 0)?;
        let cache = self.root.join("catalogs").join(&op.transaction);
        let result = discovery::discover_checked(&self.snapshot(), id, &cache, |row| {
            game.check_catalog(&m.version, row)
        })
        .await?;
        if Tree::read(&old)?.key() != expected {
            return Err("staged files changed");
        }
        self.event(id, "verifying", 0)?;
        let server = state.servers.get_mut(id).ok_or(MISSING)?;
        let mut catalog = json!({"transaction":op.transaction,"configuration":result});
        if changed {
            server.backup = Some(std::mem::replace(&mut server.installed, m));
            catalog["backup_transaction"] = json!(op.transaction);
            catalog["backup_hash"] = json!(server.fingerprint);
        } else if let Some(previous) = server.catalog.as_ref().filter(|_| server.backup.is_some()) {
            catalog["backup_transaction"] = backup_transaction(previous).clone();
            catalog["backup_hash"] = previous["backup_hash"].clone();
        }
        server.desired = Some(server.installed.clone());
        server.generation += 1;
        server.catalog = Some(catalog);
        server.fingerprint = expected;
        state.last_transaction = Some(op.transaction.clone());
        self.commit(state)?;
        Ok(json!({"revision":state.revision,"catalog":result}))
    }
    fn validate_restore_point(
        &self,
        state: &State,
        server: &Instance,
        old: &Path,
        target: &str,
    ) -> Check<()> {
        let m = &server.installed;
        if !state.issues(m).is_empty() {
            return Err("current installation cannot be restored");
        }
        let game = state.versions.get(&m.version).ok_or(BAD)?;
        let install = files::directory(&self.snapshot(), &game.directory)?;
        if m.version != target && Tree::read(&install)?.key() != game.digest {
            return Err("current installation changed");
        }
        mods::active(&install, old, &m.version)?;
        Ok(())
    }
    pub(super) fn backup_source<'a>(&self, server: &'a Instance) -> Check<(PathBuf, &'a str)> {
        let catalog = server.catalog.as_ref().ok_or(IO)?;
        let tx = backup_transaction(catalog).as_str().ok_or(IO)?;
        component(tx)?;
        let dir = files::directory(&self.root, &format!("transactions/{tx}/old"))?;
        Ok((dir, catalog["backup_hash"].as_str().ok_or(IO)?))
    }
    fn swap(
        &self,
        dir: &Path,
        server: &Instance,
        state: &State,
        m: &Manifest,
        id: &str,
    ) -> Check<()> {
        let instance = self.instance(id)?;
        let old = files::directory(&instance, "mods")?;
        let stage = dir.join("new");
        let catalog = self.servers().join("servers.json");
        fs::copy(&catalog, dir.join("servers.json")).map_err(|_| IO)?;
        let ini = files::resolve(&instance, "config/config.ini")?;
        if let Some(path) = &ini {
            fs::copy(path, dir.join("config.ini")).map_err(|_| IO)?;
        }
        let mut data: Value = files::json(dir, "servers.json", BAD)?;
        let row = data["servers"]
            .as_array_mut()
            .ok_or(BAD)?
            .iter_mut()
            .find(|s| s["id"] == *id)
            .ok_or(MISSING)?;
        let current = &server.installed.version;
        state.versions.get(current).ok_or(BAD)?.check_catalog(
            current,
            &serde_json::from_value(row.clone()).map_err(|_| BAD)?,
        )?;
        let game = &state.versions[&m.version];
        row["version"] = json!(m.version);
        row["version_channel"] = if m.channel == "pinned" || m.channel.is_empty() {
            json!(m.version)
        } else {
            json!(m.channel)
        };
        row["paths"]["version_dir"] = json!(game.directory);
        row["paths"]["factorio_binary"] = json!(game.binary);
        row["paths"]["base_mod_dir"] = json!(format!("{}/data/base", game.directory));
        fs::rename(&old, dir.join("old")).map_err(|_| IO)?;
        fs::rename(stage, old).map_err(|_| IO)?;
        atomic(&catalog, &data)?;
        if let Some(path) = ini {
            let next = dir.join("next.ini");
            fs::copy(&path, &next).map_err(|_| IO)?;
            policy::rebase_ini(
                &next,
                &instance,
                &self.snapshot().join(&game.directory).join("data"),
            )?;
            replace(&next, &path)?;
        }
        Ok(())
    }
    fn stage(&self, state: &State, m: &Manifest, old: &Path, stage: &Path, id: &str) -> Check<()> {
        fs::create_dir(stage).map_err(|_| IO)?;
        for (name, path) in inventory::entries(old)? {
            if name.to_lowercase().ends_with(".zip")
                || matches!(name.as_str(), "mod-list.json" | "mod-settings.dat")
            {
                continue;
            }
            if path.is_dir() {
                Tree::read(&path)?.copy(&path, &stage.join(name))?;
            } else {
                fs::copy(path, stage.join(name)).map_err(|_| IO)?;
            }
        }
        for (name, pin) in &m.mods {
            self.event(id, "staging", 0)?;
            let Some(asset) = state.artifact(m, name, pin)? else {
                continue;
            };
            let to = stage.join(format!("{name}_{}.zip", pin.version));
            fs::copy(self.blob(&asset.digest)?, &to).map_err(|_| IO)?;
            if digest(&to)? != asset.digest {
                return Err(IO);
            }
        }
        if let Some(key) = &m.settings {
            fs::copy(self.blob(key)?, stage.join("mod-settings.dat")).map_err(|_| IO)?;
            if digest(&stage.join("mod-settings.dat"))? != *key {
                return Err(IO);
            }
        }
        let list = m.list(
            files::json(old, "mod-list.json", BAD)?,
            &state.versions[&m.version],
        )?;
        atomic(&stage.join("mod-list.json"), &list)
    }
}
// Earlier workshops kept the backup beside the current discovery transaction.
fn backup_transaction(catalog: &Value) -> &Value {
    catalog
        .get("backup_transaction")
        .unwrap_or(&catalog["transaction"])
}

fn replace(source: &Path, dest: &Path) -> Check<()> {
    let tmp = tempfile::NamedTempFile::new_in(dest.parent().ok_or(IO)?).map_err(|_| IO)?;
    fs::copy(source, tmp.path()).map_err(|_| IO)?;
    tmp.persist(dest).map_err(|_| IO)?;
    Ok(())
}
