//! The state file is the commit point. Before it changes, the journal and
//! runtime lease protect every rename. Recovery itself can be interrupted.
use super::*;
use crate::discovery;

#[derive(Serialize, Deserialize)]
struct Intent {
    id: String,
    transaction: String,
    generation: u64,
}
impl Workshop {
    pub(super) fn recover(&self) -> Check<()> {
        let Some(pending) = files::resolve(&self.root, "pending.json")? else {
            return Ok(());
        };
        let op: Intent = files::json(&self.root, "pending.json", IO)?;
        component(&op.transaction)?;
        let state = self.read()?;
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
        fs::remove_file(pending).map_err(|_| IO)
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
        let stage = dir.join("new");
        if rollback {
            let last = server
                .catalog
                .as_ref()
                .and_then(|c| c["transaction"].as_str())
                .ok_or(IO)?;
            component(last)?;
            let backup = files::directory(&self.root, &format!("transactions/{last}/old"))?;
            let tree = Tree::read(&backup)?;
            if server.catalog.as_ref().unwrap()["backup_hash"] != tree.key() {
                return Err("backup changed");
            }
            tree.copy(&backup, &stage)?;
        } else {
            self.stage(state, &m, &old, &stage, id)?;
        }
        let expected = Tree::read(&stage)?;
        mods::active(&install, &stage, &m.version)?;
        self.event(id, "publishing", 0)?;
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
        if row["version"] != server.installed.version {
            return Err("version changed outside workshop");
        }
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
        fs::rename(stage, &old).map_err(|_| IO)?;
        atomic(&catalog, &data)?;
        if let Some(path) = ini {
            let next = dir.join("next.ini");
            fs::copy(&path, &next).map_err(|_| IO)?;
            policy::rebase_ini(&next, &instance, &install.join("data"))?;
            replace(&next, &path)?;
        }
        self.event(id, "discovering", 0)?;
        let cache = self.root.join("catalogs").join(&op.transaction);
        let result = discovery::discover(&self.snapshot(), id, &cache).await?;
        if Tree::read(&old)? != expected {
            return Err("staged files changed");
        }
        self.event(id, "verifying", 0)?;
        let server = state.servers.get_mut(id).ok_or(MISSING)?;
        server.backup = Some(std::mem::replace(&mut server.installed, m));
        server.desired = Some(server.installed.clone());
        server.generation += 1;
        server.catalog = Some(
            json!({"transaction":op.transaction,"configuration":result,"backup_hash":server.fingerprint}),
        );
        server.fingerprint = expected.key();
        state.last_transaction = Some(op.transaction.clone());
        self.commit(state)?;
        Ok(json!({"revision":state.revision,"catalog":result}))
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
            if state.versions[&m.version].bundled.contains_key(name) {
                continue;
            }
            let asset = state
                .library
                .get(&format!("{name}@{}", pin.version))
                .ok_or(BAD)?;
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
fn replace(source: &Path, dest: &Path) -> Check<()> {
    let tmp = tempfile::NamedTempFile::new_in(dest.parent().ok_or(IO)?).map_err(|_| IO)?;
    fs::copy(source, tmp.path()).map_err(|_| IO)?;
    tmp.persist(dest).map_err(|_| IO)?;
    Ok(())
}
