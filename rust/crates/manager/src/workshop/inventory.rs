use super::*;
use sqlx::{ConnectOptions, sqlite::SqliteConnectOptions};

pub(super) fn entries(dir: &Path) -> Check<Vec<(String, PathBuf)>> {
    let mut items = Vec::new();
    for entry in fs::read_dir(dir).map_err(|_| IO)? {
        let name = entry
            .map_err(|_| IO)?
            .file_name()
            .into_string()
            .map_err(|_| BAD)?;
        component(&name)?;
        let path = files::resolve(dir, &name)?.ok_or(IO)?;
        items.push((name, path));
    }
    Ok(items)
}
impl Game {
    pub(super) fn inspect(root: &Path, directory: String, binary: String, v: &str) -> Check<Self> {
        version(v)?;
        let dir = files::directory(root, &directory)?;
        let exe = files::file(root, &binary, BAD)?;
        if exe != dir.join("bin/x64/factorio") && exe != dir.join("bin/x64/factorio.exe") {
            return Err(BAD);
        }
        let mut bundled = Map::new();
        for (_, path) in entries(&files::directory(&dir, "data")?)? {
            if path.is_dir() && files::resolve(&path, "info.json")?.is_some() {
                let info: Info = files::json(&path, "info.json", BAD)?;
                if info.name == "core" {
                    continue;
                }
                component(&info.name)?;
                version(&info.version)?;
                if bundled.insert(info.name.clone(), info).is_some() {
                    return Err(BAD);
                }
            }
        }
        if bundled.get("base").is_none_or(|m| m.version != v) {
            return Err("installation version mismatch");
        }
        Ok(Self {
            directory,
            binary,
            bundled,
            digest: Tree::read(&dir)?.key(),
        })
    }
}

impl Workshop {
    pub(super) fn add(&self, state: &mut State, path: &Path) -> Check<(String, String)> {
        let info = mods::info_zip(path)?;
        component(&info.name)?;
        version(&info.version)?;
        let key = format!("{}@{}", info.name, info.version);
        let id = (info.name.clone(), info.version.clone());
        let digest = self.store(path)?;
        if let Some(asset) = state.library.get(&key) {
            if asset.digest != digest {
                return Err("different bytes for an existing mod version");
            }
        } else {
            state.library.insert(key, Asset { digest, info });
        }
        Ok(id)
    }
    fn scan(&self, state: &mut State, path: &Path, v: &str) -> Check<Manifest> {
        let mut available = Map::<Vec<String>>::new();
        for (name, file) in entries(path)? {
            if name.to_ascii_lowercase().ends_with(".zip") {
                let (name, version) = self.add(state, &file)?;
                available.entry(name).or_default().push(version);
            } else if file.is_dir() && files::resolve(&file, "info.json")?.is_some() {
                return Err("package unpacked mods as ZIPs before staging");
            }
        }
        let mut result = Manifest {
            version: v.into(),
            channel: "pinned".into(),
            ..Default::default()
        };
        if let Some(file) = files::resolve(path, "mod-settings.dat")? {
            result.settings = Some(self.store(&file)?);
        }
        if files::resolve(path, "mod-list.json")?.is_some() {
            let list: Value = files::json(path, "mod-list.json", BAD)?;
            for row in list["mods"].as_array().ok_or(BAD)? {
                let name = row["name"].as_str().ok_or(BAD)?;
                let enabled = row["enabled"].as_bool().ok_or(BAD)?;
                let versions = available.remove(name).unwrap_or_default();
                let pin = row["version"]
                    .as_str()
                    .map(String::from)
                    .or_else(|| {
                        state.versions[v]
                            .bundled
                            .get(name)
                            .map(|i| i.version.clone())
                    })
                    .or_else(|| versions.into_iter().max_by_key(|v| mods::version(v).ok()));
                if !enabled && pin.is_none() {
                    continue;
                }
                if result
                    .mods
                    .insert(
                        name.into(),
                        Pin {
                            version: pin.ok_or(BAD)?,
                            enabled,
                        },
                    )
                    .is_some()
                {
                    return Err(BAD);
                }
            }
        }
        for (name, versions) in available {
            let version = versions
                .into_iter()
                .max_by_key(|v| mods::version(v).ok())
                .ok_or(BAD)?;
            result.mods.insert(
                name,
                Pin {
                    version,
                    enabled: false,
                },
            );
        }
        Ok(result)
    }
    pub(super) async fn inventory(&self, conf: &Config) -> Check<State> {
        let mut state = State::default();
        let root = self.snapshot();
        let catalog: inspect::Catalog = files::json(&self.servers(), "servers.json", BAD)?;
        let raw: Value = files::json(&self.servers(), "servers.json", BAD)?;
        for (index, server) in catalog.servers.ok_or(BAD)?.into_iter().enumerate() {
            let dir = self.instance(&server.id)?;
            let v = &server.version;
            if !state.versions.contains_key(v) {
                let game = Game::inspect(
                    &root,
                    server.paths["version_dir"].clone(),
                    server.paths["factorio_binary"].clone(),
                    v,
                )?;
                state.versions.insert(v.clone(), game);
            } else if state.versions[v].binary != server.paths["factorio_binary"] {
                return Err("ambiguous installation");
            }
            let mut installed = self.scan(&mut state, &dir.join("mods"), v)?;
            if let Some(channel) = raw["servers"][index]["version_channel"]
                .as_str()
                .filter(|c| matches!(*c, "stable" | "experimental"))
            {
                installed.channel = channel.into();
            }
            let fingerprint = Tree::read(&dir.join("mods"))?.key();
            if let Some(packs) = files::resolve(&dir, "mod_packs")? {
                for (name, path) in entries(&packs)? {
                    if path.is_dir() {
                        let pack = self.scan(&mut state, &path, v)?;
                        state.packs.insert(format!("{} - {name}", server.id), pack);
                    }
                }
            }
            state.servers.insert(
                server.id,
                Instance {
                    installed,
                    desired: None,
                    backup: None,
                    generation: 0,
                    fingerprint,
                    catalog: None,
                },
            );
        }
        if let Some(dir) = files::resolve(&self.servers(), "versions")? {
            for (v, path) in entries(&dir)? {
                if path.is_dir() && version(&v).is_ok() && !state.versions.contains_key(&v) {
                    let game = self.managed(&v)?;
                    state.versions.insert(v, game);
                }
            }
        }
        if let Some(dir) = files::resolve(&self.servers(), "downloads")? {
            for (file, path) in entries(&dir)? {
                let name = file
                    .strip_prefix("factorio_headless_x64_")
                    .or_else(|| file.strip_prefix("factorio_"))
                    .unwrap_or(&file);
                if let Some(v) = name
                    .strip_suffix(".tar.xz")
                    .or_else(|| name.strip_suffix(".zip"))
                    && version(v).is_ok()
                {
                    state.downloads.insert(v.into(), self.store(&path)?);
                }
            }
        }
        self.legacy(
            &mut state,
            &files::file(&root, &conf.sq_lite_database_file, BAD)?,
        )
        .await?;
        Ok(state)
    }

    async fn legacy(&self, state: &mut State, path: &Path) -> Check<()> {
        const DB: &str = "invalid legacy mod library";
        let mut db = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .immutable(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .map_err(|_| DB)?;
        let assets: Vec<(i64, String, String, String)> = sqlx::query_as(
            "SELECT id,name,version,artifact_path FROM mod_assets WHERE deleted_at IS NULL",
        )
        .fetch_all(&mut db)
        .await
        .map_err(|_| DB)?;
        let mut ids = BTreeMap::new();
        for (id, name, v, artifact) in assets {
            if !artifact.is_empty()
                && self.add(state, &files::file(&self.snapshot(), &artifact, DB)?)?
                    != (name.clone(), v.clone())
            {
                return Err(DB);
            }
            ids.insert(id, (name, v));
        }
        type LegacyManifest = (String, i64, Option<Vec<u8>>, Option<String>);
        let rows:Vec<LegacyManifest> = sqlx::query_as(
          "SELECT server_id,id,settings_data,settings_source FROM server_mod_manifests WHERE deleted_at IS NULL")
           .fetch_all(&mut db).await.map_err(|_|DB)?;
        for (server, id, settings, mode) in rows {
            let instance = state.servers.get_mut(&server).ok_or(DB)?;
            let mut desired = instance.installed.clone();
            desired
                .mods
                .retain(|name, _| state.versions[&desired.version].bundled.contains_key(name));
            if mode.as_deref() == Some("replace") {
                let tmp = tempfile::NamedTempFile::new_in(&self.root).map_err(|_| IO)?;
                fs::write(tmp.path(), settings.ok_or(DB)?).map_err(|_| IO)?;
                desired.settings = Some(self.store(tmp.path())?);
            }
            let rows:Vec<(i64,bool,bool)>=sqlx::query_as("SELECT mod_asset_id, enabled, COALESCE(to_delete,0) FROM server_mod_manifest_items WHERE deleted_at IS NULL AND server_mod_manifest_id=?")
            .bind(id).fetch_all(&mut db).await.map_err(|_|DB)?;
            for (asset, enabled, delete) in rows {
                let (name, version) = ids.get(&asset).ok_or(DB)?.clone();
                if delete {
                    desired.mods.remove(&name);
                } else {
                    desired.mods.insert(name, Pin { enabled, version });
                }
            }
            if instance.desired.replace(desired).is_some() {
                return Err(DB);
            }
        }
        let presets: Vec<(i64, String)> =
            sqlx::query_as("SELECT id,name FROM mod_presets WHERE deleted_at IS NULL")
                .fetch_all(&mut db)
                .await
                .map_err(|_| DB)?;
        for (id, name) in presets {
            let mut manifest = Manifest::default();
            let items:Vec<(i64,bool)>=sqlx::query_as("SELECT mod_asset_id,enabled FROM mod_preset_items WHERE deleted_at IS NULL AND mod_preset_id=?")
                .bind(id).fetch_all(&mut db).await.map_err(|_|DB)?;
            for (asset, enabled) in items {
                let (name, version) = ids.get(&asset).ok_or(DB)?.clone();
                manifest.mods.insert(name, Pin { version, enabled });
            }
            state.presets.insert(name, manifest);
        }
        Ok(())
    }
}
