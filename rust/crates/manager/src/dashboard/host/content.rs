use super::*;
use crate::{dashboard::icons, workshop::installed::Installed};

impl Host {
    // One immutable catalog per hosted installation. Never cache a failed scan.
    fn inventory(&self) -> Result<Arc<Installed>> {
        let mut cache = self.content.lock().unwrap();
        if let Some(installed) = cache.as_ref() {
            return Ok(installed.clone());
        }
        let receipt: Value = files::json(&self.root, "host.json", INVALID)?;
        let installed = Arc::new(Installed::scan(
            &files::directory(&self.root, "install")?,
            &files::directory(&self.root, "game/mods")?,
            receipt["version"].as_str().ok_or(Error::invalid(INVALID))?,
            Some(icons::mod_thumbnail),
        )?);
        *cache = Some(installed.clone());
        Ok(installed)
    }

    pub fn plan_content(&self, data: &Value) -> Result<Value> {
        Ok(self.inventory()?.plan(data)?)
    }

    pub(super) fn job_mods(
        &self,
        data: &Value,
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
        let install = files::directory(&self.root, "install")?;
        let version = receipt["version"].as_str().ok_or(Error::invalid(INVALID))?;
        let list = if let Some(pins) = custom {
            // Never rewrite the parent. Check the copied inputs before editing
            // only the list, including when the selection has no community mods.
            let source_tree = Tree::read(&source)?;
            if source_tree.key() != expected {
                return Err(worlds::MOD_CONFLICT);
            }
            source_tree.copy(&source, &path)?;
            let original = files::json(&path, "mod-list.json", INVALID)?;
            Installed::scan(&install, &path, version, None)?.list(pins, original)?
        } else {
            // An omitted expansion can be enabled automatically by Factorio.
            fs::create_dir(&path)?;
            vanilla_list(&install, &path)?
        };
        fs::write(path.join("mod-list.json"), serde_json::to_vec(&list)?)?;
        crate::mods::active(&install, &path, version)?;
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
