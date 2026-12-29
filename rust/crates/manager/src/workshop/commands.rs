use super::*;

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Request {
    action: String,
    server: String,
    revision: Option<u64>,
    name: String,
    version: String,
    channel: String,
    scope: String,
    value: Value,
    manifest: Option<Manifest>,
    page: u32,
}

impl Workshop {
    pub(super) fn summary(&self, state: &State, id: &str) -> Check<Value> {
        let s = state.server(id)?;
        let mods: Vec<_> = s
            .installed
            .mods
            .iter()
            .filter(|(_, p)| p.enabled)
            .map(|(name, pin)| json!({"name":name,"version":pin.version}))
            .collect();
        Ok(json!({"server":id,"version":s.installed.version,"mods":mods}))
    }
    pub(super) fn view(&self, state: &State, id: &str) -> Check<Value> {
        let instance = state.server(id)?;
        let dir = self.instance(id)?;
        let saves: Vec<_> = inventory::entries(&dir.join("saves"))?
            .into_iter()
            .filter(|(n, p)| p.is_file() && n.to_lowercase().ends_with(".zip"))
            .map(|(n, _)| n)
            .collect();
        let versions: Map<_> = state
            .versions
            .iter()
            .map(|(v, g)| (v.clone(), &g.bundled))
            .collect();
        let library: Map<_> = state
            .library
            .iter()
            .map(|(k, a)| (k.clone(), &a.info))
            .collect();
        let shares: Map<_> = state
            .shared_packs
            .iter()
            .map(|(name, share)| (name.clone(), &share.key))
            .collect();
        let mut preview = state.preview(id)?;
        let busy = files::resolve(&dir, ".runtime-owner")?.is_some();
        let can_rollback = !busy
            && instance.backup.as_ref().is_some_and(|m| {
                state.issues(m).is_empty() && self.backup_source(instance).is_ok()
            });
        if busy {
            preview["can_apply"] = json!(false);
            preview["issues"]
                .as_array_mut()
                .ok_or(BAD)?
                .push(json!(BUSY));
        }
        Ok(
            json!({"revision":state.revision,"servers":state.servers.keys().collect::<Vec<_>>(),
            "server":id,"installed":instance.installed,"desired":instance.desired,"generation":instance.generation,
            "can_rollback":can_rollback,"catalog":instance.catalog.as_ref().map(|c|&c["configuration"]),
            "saves":saves,"versions":versions,"downloads":state.downloads.keys().collect::<Vec<_>>(),
            "library":library,"packs":state.packs,"presets":state.presets,"shares":shares,
            "preview":preview,"logged_in":self.credentials.lock().map_err(|_|IO)?.is_some()}),
        )
    }
    pub(super) async fn command(&self, r: Request) -> Check<Value> {
        let mut state = self.read()?;
        let id = &r.server;
        let s = state.server(id)?;
        let name = &r.name;
        let v = &r.version;
        let action = r.action.as_str();
        let mut m = s.desired.clone().unwrap_or_else(|| s.installed.clone());
        match action {
            "viewer_token" => {
                let key = token()?;
                self.viewers
                    .lock()
                    .map_err(|_| IO)?
                    .insert(id.clone(), key.clone());
                return Ok(json!({"token":key}));
            }
            "revoke_viewer" => {
                self.viewers.lock().map_err(|_| IO)?.remove(id);
                return Ok(json!({"revoked":true}));
            }
            "settings" => return self.settings(s, &mut m, None),
            "save" => return Ok(json!(self.save_manifest(id, name)?)),
            "portal" => return portal::search(name, r.page).await,
            "channels" => return portal::channels().await,
            "login" | "password_login" => {
                let auth = portal::login(
                    name,
                    r.value.as_str().ok_or(BAD)?,
                    action == "password_login",
                )
                .await?;
                *self.credentials.lock().map_err(|_| IO)? = Some(auth);
                return Ok(json!({"logged_in":true}));
            }
            "logout" => {
                *self.credentials.lock().map_err(|_| IO)? = None;
                return Ok(json!({"logged_in":false}));
            }
            _ => {}
        }
        if r.revision != Some(state.revision) {
            return Err("stale revision — refresh before editing");
        }
        match action {
            "apply" | "rollback" => return self.apply(&mut state, id, action == "rollback").await,
            "download_game" => self.fetch_game(&mut state, v).await?,
            "install" => self.install(&mut state, v)?,
            "uninstall" => {
                self.uninstall(&mut state, v)?;
                return Ok(json!({"revision":state.revision}));
            }
            "clear_download" => {
                state.downloads.remove(v).ok_or(BAD)?;
            }
            "delete_asset" => {
                if state.references().any(|m| m.uses(name)) {
                    return Err("mod in use by a game, draft, backup or collection");
                }
                state.library.remove(name).ok_or(BAD)?;
            }
            "portal_import" => self.fetch_mod(&mut state, id, name, v).await?,
            "save_pack" | "save_preset" | "delete_pack" | "delete_preset" | "share" | "revoke" => {
                let manifest = r.manifest.unwrap_or(m);
                if let Some(key) = &manifest.settings {
                    self.blob(key)?;
                }
                state.collection(action, name, manifest)?;
            }
            _ => {
                let edited = self.edit(&mut state, &r, m).await?;
                state.servers.get_mut(id).ok_or(MISSING)?.desired = Some(edited);
            }
        }
        self.event(id, "committing", 0)?;
        self.commit(&mut state)?;
        Ok(json!({"revision":state.revision}))
    }
    async fn edit(&self, state: &mut State, r: &Request, mut m: Manifest) -> Check<Manifest> {
        let id = &r.server;
        let s = state.server(id)?;
        let name = &r.name;
        let v = &r.version;
        let action = r.action.as_str();
        match action {
            "reset" => m = s.installed.clone(),
            "manifest" => m = r.manifest.clone().ok_or(BAD)?,
            "select_version" => m.select(state, v, &r.channel)?,
            "toggle" => m.mods.get_mut(name).ok_or(BAD)?.enabled = r.value.as_bool().ok_or(BAD)?,
            "remove" => {
                m.mods.remove(name).ok_or(BAD)?;
            }
            "clear" => m.mods.retain(|n, _| n == "base"),
            "pin" | "portal_pin" => {
                if action == "portal_pin" {
                    self.fetch_mod(state, id, name, v).await?;
                }
                m.mods.insert(
                    name.clone(),
                    Pin {
                        version: v.clone(),
                        enabled: true,
                    },
                );
            }
            "portal_batch" => {
                let requests: Map<String> =
                    serde_json::from_value(r.value.clone()).map_err(|_| BAD)?;
                if requests.len() > 128 {
                    return Err(BAD);
                }
                for (name, v) in requests {
                    self.fetch_mod(state, id, &name, &v).await?;
                    m.mods.insert(
                        name,
                        Pin {
                            version: v,
                            enabled: true,
                        },
                    );
                }
            }
            "resolve" => {
                if !state.resolve(&mut m, &mut 2048, 0) {
                    return Err("no compatible local dependency set");
                }
            }
            "sync_dependencies" => self.fetch_missing(state, id, &mut m).await?,
            "sync_save" => {
                let mut save = self.save_manifest(id, name)?;
                save.settings = m.settings;
                m = save;
            }
            "load_pack" => m = state.packs.get(name).ok_or(BAD)?.clone(),
            "load_preset" => {
                let preset = state.presets.get(name).ok_or(BAD)?;
                if preset.version.is_empty() {
                    m.mods.extend(preset.mods.clone())
                } else {
                    m = preset.clone()
                }
            }
            "setting" => {
                self.settings(s, &mut m, Some((&r.scope, name, &r.value)))?;
            }
            _ => return Err("unknown command"),
        }
        m.validate()?;
        if let Some(key) = &m.settings {
            self.blob(key)?;
        }
        Ok(m)
    }
    pub(super) fn upload(&self, id: &str, rev: u64, kind: &str, file: &Path) -> Check<Value> {
        let mut state = self.read()?;
        let s = state.server(id)?;
        if rev != state.revision {
            return Err("stale upload");
        }
        let mut result = json!({});
        match kind {
            "mod" => {
                archive::inspect_zip(file, None)?;
                let (name, v) = self.add(&mut state, file)?;
                result = json!({"name":name,"version":v});
            }
            "settings" => {
                let mut m = s.desired.clone().unwrap_or_else(|| s.installed.clone());
                m.settings = Some(self.settings_blob(file)?);
                state.servers.get_mut(id).ok_or(MISSING)?.desired = Some(m);
            }
            v => {
                version(v)?;
                state.downloads.insert(v.into(), self.store(file)?);
            }
        }
        self.event(id, "committing", 0)?;
        self.commit(&mut state)?;
        result["revision"] = json!(state.revision);
        Ok(result)
    }
}
impl State {
    fn collection(&mut self, action: &str, name: &str, m: Manifest) -> Check<()> {
        component(name)?;
        if name.trim().is_empty() {
            return Err(BAD);
        }
        match action {
            "save_pack" | "save_preset" => {
                m.validate()?;
                if !self.issues(&m).is_empty() {
                    return Err("resolve conflicts before saving a collection");
                }
                if action == "save_pack" {
                    self.shared_packs.remove(name);
                    self.packs.insert(name.into(), m);
                } else {
                    self.presets.insert(name.into(), m);
                }
            }
            "delete_pack" => {
                self.packs.remove(name).ok_or(BAD)?;
                self.shared_packs.remove(name);
            }
            "delete_preset" => {
                self.presets.remove(name).ok_or(BAD)?;
            }
            "share" => {
                let pack = self.packs.get(name).ok_or(BAD)?;
                let files = self.export_files(pack)?;
                self.shared_packs.insert(
                    name.into(),
                    SharedPack {
                        key: token()?,
                        files,
                    },
                );
            }
            "revoke" => {
                self.shared_packs.remove(name).ok_or(BAD)?;
            }
            _ => return Err(BAD),
        }
        Ok(())
    }
}
