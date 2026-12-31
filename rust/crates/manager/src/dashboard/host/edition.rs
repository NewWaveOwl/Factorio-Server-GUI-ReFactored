//! A second trusted installation is optional. Never mix its data with the
//! primary binary or change the installation of an existing instance.
use super::*;
use std::collections::BTreeSet;

pub(super) struct Expansion {
    pub root: PathBuf,
    binary: String,
    additional: BTreeSet<String>,
}

fn bundled(install: &Path, version: &str) -> Result<BTreeSet<String>> {
    let base: Value = files::json(install, "data/base/info.json", INVALID)?;
    if base["name"] != "base" || base["version"] != version {
        return Err(Error::invalid("Installation version mismatch"));
    }
    let mut names = BTreeSet::new();
    for package in crate::mods::bundled(install)? {
        if !names.insert(package.info.name) {
            return Err(Error::invalid(INVALID));
        }
    }
    Ok(names)
}

impl Expansion {
    pub fn open(state: &Path, path: &Path, receipt: &Value) -> Result<Self> {
        let root = tree::source(path)?;
        tree::outside(state, &root)?;
        tree::outside(&root, state)?;
        let version = receipt["version"].as_str().ok_or(Error::invalid(INVALID))?;
        let current = bundled(&files::directory(state, "install")?, version)?;
        let available = bundled(&root, version)?;
        if !available.is_superset(&current) || available == current {
            return Err(Error::invalid(
                "Expected a matching installation with additional DLC",
            ));
        }
        files::file(&root, "data/server-settings.example.json", INVALID)?;
        let exe = format!("bin/x64/factorio{}", std::env::consts::EXE_SUFFIX);
        let work = tempfile::tempdir_in(state)?;
        let binary = Tree::read(&files::directory(&root, "bin")?)?.key();
        crate::discovery::check_version(work.path(), &files::file(&root, &exe, INVALID)?, version)?;
        Ok(Self {
            root,
            binary,
            additional: available.difference(&current).cloned().collect(),
        })
    }
}

impl Host {
    // The catalog shows all available packages. Only a new server explicitly
    // requesting one of the additional packages uses the second installation.
    pub(super) fn content_install(&self, job: Option<&Value>) -> Result<PathBuf> {
        if let Some(expansion) = &self.expansion
            && job.is_none_or(|data| {
                data["new_server"] == true
                    && data["pack"]
                        .as_object()
                        .is_some_and(|pins| pins.keys().any(|id| expansion.additional.contains(id)))
            })
        {
            if Tree::read(&files::directory(&expansion.root, "bin")?)?.key() != expansion.binary {
                return Err(Error(
                    409,
                    "Expansion installation changed. Restart the manager.",
                ));
            }
            return Ok(expansion.root.clone());
        }
        Ok(files::directory(&self.root, "install")?)
    }
}
