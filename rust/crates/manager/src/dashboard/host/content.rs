use super::*;
use crate::{dashboard::icons, workshop::installed::Installed};

pub(super) struct CatalogCache {
    external: bool,
    installed: Arc<Installed>,
}

impl Host {
    // One immutable catalog per hosted installation. Never cache a failed scan.
    fn inventory(&self) -> Result<Arc<Installed>> {
        let mut cache = self.content.lock().unwrap();
        // Recheck the external source even on a cache hit. A previous
        // expansion catalog must never be served as the primary catalog.
        let external = self.expansion.catalog();
        if let Some(cached) = cache.as_ref()
            && cached.external == external.is_some()
        {
            return Ok(cached.installed.clone());
        }
        let receipt: Value = files::json(&self.root, "host.json", INVALID)?;
        let mods = files::directory(&self.root, "game/mods")?;
        let version = receipt["version"].as_str().ok_or(Error::invalid(INVALID))?;
        let portal = self.cache()?;
        let scan = |install: &Path| {
            Installed::scan(
                install,
                &mods,
                version,
                portal.as_deref(),
                Some(icons::mod_thumbnail),
            )
        };
        let (external, installed) =
            if let Some(available) = external.and_then(|path| scan(path).ok()) {
                (true, available)
            } else {
                if external.is_some() {
                    self.expansion.disable();
                }
                (false, scan(&files::directory(&self.root, "install")?)?)
            };
        let installed = Arc::new(installed);
        *cache = Some(CatalogCache {
            external,
            installed: installed.clone(),
        });
        Ok(installed)
    }

    pub(super) fn cache(&self) -> Result<Option<PathBuf>> {
        if files::resolve(&self.root, "portal-cache")?.is_none() {
            return Ok(None);
        }
        Ok(Some(files::directory(&self.root, "portal-cache")?))
    }

    pub async fn portal(self: Arc<Self>, data: Value) -> Result<Value> {
        use crate::workshop::portal;
        let _permit = self
            .portal_gate
            .try_lock()
            .map_err(|_| Error(409, "Portal busy"))?;
        let name = data["name"].as_str().unwrap_or("").trim();
        let receipt: Value = files::json(&self.root, "host.json", INVALID)?;
        let series = receipt["version"]
            .as_str()
            .and_then(|v| v.rsplit_once('.'))
            .ok_or(Error::invalid(INVALID))?
            .0;
        let host = self.clone();
        let library = tokio::task::spawn_blocking(move || host.inventory())
            .await
            .map_err(|_| Error::INTERNAL)??;
        let current = library.community();
        match data["operation"].as_str() {
            Some("explore" | "updates") => {
                Ok(portal::catalog(name, series, &current, data["operation"] == "updates").await?)
            }
            Some("download") if data["trust"] == true && !name.is_empty() => {
                let version = data["version"].as_str().ok_or(Error::DENIED)?;
                let key = format!("{name}@{version}");
                if library.contains(name, version) {
                    return Err(Error(409, "Already installed"));
                }
                let path = self.root.join("portal-cache");
                if self.cache()?.is_none() {
                    fs::create_dir(&path)?
                }
                let dir = files::directory(&self.root, "portal-cache")?;
                portal::stage(&dir, name, version, series, &data).await?;
                *self.content.lock().unwrap() = None;
                Ok(json!({"downloaded":key}))
            }
            _ => Err(Error::DENIED),
        }
    }

    pub fn plan_content(&self, data: &Value) -> Result<Value> {
        let mut result = self.inventory()?.plan(data)?;
        result["expansion_unavailable"] = self.expansion.unavailable().into();
        Ok(result)
    }

    pub(super) fn job_mods(
        &self,
        data: &Value,
        install: &Path,
        tmp: &Path,
        receipt: &Value,
    ) -> Result<(PathBuf, String)> {
        let source = files::directory(&self.root, "game/mods")?;
        let expected = receipt["inputs"]["mods"]
            .as_str()
            .ok_or(Error::invalid(INVALID))?;
        let vanilla = data["vanilla"] == true;
        let custom = data.get("pack");
        if custom.is_none() && !vanilla {
            return Ok((source, expected.into()));
        }
        if !self.primary || data["new_server"] != true || (vanilla && custom.is_some()) {
            return Err(Error::DENIED);
        }
        let path = tmp.join("selected-mods");
        let version = receipt["version"].as_str().ok_or(Error::invalid(INVALID))?;
        let list = if let Some(pins) = custom {
            // Never rewrite the parent. Check the copied inputs before editing
            // only the list, including when the selection has no community mods.
            let (source_tree, key) = self.maps.verified(&source)?;
            if key != expected {
                return Err(worlds::MOD_CONFLICT);
            }
            source_tree.copy(&source, &path)?;
            let original = files::json(&path, "mod-list.json", INVALID)?;
            let installed =
                Installed::scan(install, &path, version, self.cache()?.as_deref(), None)?;
            let list = installed.list(pins, original)?;
            installed.copy_staged(pins, &path)?;
            list
        } else {
            // An omitted expansion can be enabled automatically by Factorio.
            fs::create_dir(&path)?;
            vanilla_list(install, &path)?
        };
        fs::write(path.join("mod-list.json"), serde_json::to_vec(&list)?)?;
        crate::mods::active(install, &path, version)?;
        let key = Tree::read(&path)?.key();
        Ok((path, key))
    }
}

fn vanilla_list(install: &Path, empty: &Path) -> Result<Value> {
    let mut mods = Vec::new();
    for package in crate::mods::packages(install, empty)? {
        let name = package.info.name;
        if name != "core" {
            mods.push(json!({"name":name,"enabled":name=="base"}));
        }
    }
    mods.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({"mods":mods}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_explicitly_disables_installed_expansions() {
        let install = tempfile::tempdir().unwrap();
        let empty = tempfile::tempdir().unwrap();
        for name in ["orbits", "base", "core"] {
            let dir = install.path().join("data").join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("info.json"), json!({"name":name}).to_string()).unwrap();
        }
        let list = vanilla_list(install.path(), empty.path()).unwrap();
        assert_eq!(
            list,
            json!({"mods":[
                {"name":"base","enabled":true}, {"name":"orbits","enabled":false}
            ]})
        );
    }
}
