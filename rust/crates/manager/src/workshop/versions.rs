use super::*;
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
        let quarantine = self.root.join("transactions").join(token()?);
        fs::rename(&path, &quarantine).map_err(|_| IO)?;
        state.versions.remove(v);
        if let Err(err) = self.commit(state) {
            fs::rename(quarantine, path).map_err(|_| IO)?;
            return Err(err);
        }
        Ok(())
    }
}
