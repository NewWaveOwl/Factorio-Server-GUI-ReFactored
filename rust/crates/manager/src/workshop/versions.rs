use super::*;
// A removal and an Apply share the writer gate and the same commit point.
// The path is derived from the version, never taken from the journal.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Removal {
    remove_version: String,
    transaction: String,
    revision: u64,
    digest: String,
}

impl Workshop {
    pub(super) fn managed(&self, v: &str) -> Check<Game> {
        version(v)?;
        let directory = format!("{}/versions/{v}", self.servers);
        let mut binary = format!("{directory}/bin/x64/factorio");
        if files::resolve(&self.snapshot(), &binary)?.is_none() {
            binary.push_str(".exe")
        }
        Game::inspect(&self.snapshot(), directory, binary, v)
    }
    pub(super) fn install(&self, state: &mut State, v: &str) -> Check<()> {
        version(v)?;
        if state.versions.contains_key(v) {
            return Err("version already installed");
        }
        let archive = self.blob(
            state
                .downloads
                .get(v)
                .ok_or("cache the distribution first")?,
        )?;
        let root = self.servers().join("versions");
        if files::resolve(&self.servers(), "versions")?.is_none() {
            fs::create_dir(&root).map_err(|_| IO)?;
        }
        let stage = tempfile::tempdir_in(&root).map_err(|_| IO)?;
        self.event("", "extracting", 0)?;
        archive::extract(&archive, stage.path())?;
        let binary = if stage.path().join("bin/x64/factorio").is_file() {
            "bin/x64/factorio"
        } else {
            "bin/x64/factorio.exe"
        };
        files::file(stage.path(), binary, "missing game executable")?;
        if stage.path().join("bin/x64/factorio.exe").exists()
            && stage.path().join("bin/x64/factorio").exists()
        {
            return Err("ambiguous game executable");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(stage.path().join(binary), fs::Permissions::from_mode(0o755))
                .map_err(|_| IO)?;
        }
        let info: Info = files::json(stage.path(), "data/base/info.json", BAD)?;
        if info.name != "base" || info.version != v {
            return Err("package does not match requested version");
        }
        self.event("", "installing", 0)?;
        let target = root.join(v);
        if target.exists() {
            if Tree::read(&target)? != Tree::read(stage.path())? {
                return Err("different installation at target");
            }
        } else {
            fs::rename(stage.path(), &target).map_err(|_| IO)?;
        }
        let game = match self.managed(v) {
            Ok(game) => game,
            Err(e) => {
                fs::rename(target, self.root.join("transactions").join(token()?))
                    .map_err(|_| IO)?;
                return Err(e);
            }
        };
        if !game.binary.ends_with(binary) {
            return Err(BAD);
        }
        state.versions.insert(v.into(), game);
        Ok(())
    }
    pub(super) fn uninstall(&self, state: &mut State, v: &str) -> Check<()> {
        version(v)?;
        if state.references().any(|m| m.version == v) {
            return Err("version in use by a game, draft, backup or collection");
        }
        let game = state.versions.get(v).ok_or(BAD)?;
        if game.directory != format!("{}/versions/{v}", self.servers) {
            return Err("manual install is read-only");
        }
        let path = files::directory(&self.snapshot(), &game.directory)?;
        if Tree::read(&path)?.key() != game.digest {
            return Err("installation changed");
        }
        let op = Removal {
            remove_version: v.into(),
            transaction: token()?,
            revision: state.revision,
            digest: game.digest.clone(),
        };
        let quarantine = self.root.join("transactions").join(&op.transaction);
        atomic(&self.root.join("pending.json"), &op)?;
        let result = fs::rename(path, quarantine).map_err(|_| IO).and_then(|()| {
            state.versions.remove(v);
            state.last_transaction = Some(op.transaction);
            self.commit(state)
        });
        self.recover()?;
        result
    }

    pub(super) fn reconcile_removal(&self, state: &State, op: Removal) -> Check<()> {
        const CONFLICT: &str = "version removal conflicts with stored installation";
        let v = &op.remove_version;
        version(v)?;
        if op.transaction.len() != 64
            || !op.transaction.bytes().all(|b| b.is_ascii_hexdigit())
            || state.references().any(|m| m.version == *v)
        {
            return Err(CONFLICT);
        }
        let committed = state.last_transaction.as_ref() == Some(&op.transaction);
        if op.revision.checked_add(u64::from(committed)) != Some(state.revision) {
            return Err(CONFLICT);
        }
        let relative = format!("{}/versions/{v}", self.servers);
        let installed = files::resolve(&self.snapshot(), &relative)?;
        let retired = files::resolve(&self.root, &format!("transactions/{}", op.transaction))?;
        let path = match (&installed, &retired) {
            (Some(path), None) if !committed => path,
            (None, Some(path)) => path,
            _ => return Err(CONFLICT),
        };
        if Tree::read(path)?.key() != op.digest {
            return Err(CONFLICT);
        }
        if committed {
            if state.versions.contains_key(v) {
                return Err(CONFLICT);
            }
        } else {
            let game = state.versions.get(v).ok_or(CONFLICT)?;
            if game.directory != relative || game.digest != op.digest {
                return Err(CONFLICT);
            }
            if installed.is_none() {
                fs::rename(path, self.snapshot().join(relative)).map_err(|_| IO)?;
            }
        }
        Ok(())
    }

    // Older labs can have a stale record from a pre-journal uninstall.
    // Never guess which anonymous quarantine belongs to it. Keep the cache
    // available to reinstall and leave any draft blocked on the missing pin.
    pub(super) fn reconcile_inventory(&self) -> Check<()> {
        let mut state = self.read()?;
        let mut missing = Vec::new();
        for (v, game) in &state.versions {
            if game.directory == format!("{}/versions/{v}", self.servers)
                && files::resolve(&self.snapshot(), &game.directory)?.is_none()
            {
                if state.servers.values().any(|s| {
                    s.installed.version == *v || s.backup.as_ref().is_some_and(|m| m.version == *v)
                }) {
                    return Err("missing installation for an active game or backup");
                }
                missing.push(v.clone());
            }
        }
        if !missing.is_empty() {
            for v in missing {
                state.versions.remove(&v);
            }
            self.commit(&mut state)?;
        }
        Ok(())
    }
}
