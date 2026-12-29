//! The private lab operator owns both endpoints. No remote callers are admitted.
use super::store::*;
use crate::inspect::Check;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Restore {
        source: String,
        backup: String,
        destination: String,
        name: String,
    },
    DeleteBackup {
        source: String,
        backup: String,
    },
    DeleteSave {
        server: String,
        name: String,
    },
    Wipe {
        server: String,
    },
    DeleteInstance {
        server: String,
    },
}

impl Lab {
    fn recovery(&self, s: &str, name: &str, save: &Blob) -> Check<String> {
        let vault = self.vault()?;
        let config = &self.server(s)?.config;
        for (id, b) in &self.index.backups {
            if b.source == s
                && b.world == name
                && b.config == *config
                && b.archive.sha256 == save.sha256
                && b.proven()?
                && self.independent_copy(b, &vault).is_ok()
            {
                return Ok(id.clone());
            }
        }
        Err("a verified and rehearsed backup of each current save is required")
    }

    fn removal(&self, s: &str, only: Option<&str>) -> Check<(Value, Vec<PathBuf>)> {
        let server = self.checked(s)?;
        let mut scope = Table::new();
        let mut paths = Vec::new();
        for (name, save) in &server.saves {
            if only.is_some_and(|n| n != name) {
                continue;
            }
            let recovery = self.recovery(s, name, save)?;
            let path = save.verify(&self.dir(s)?)?;
            paths.push(path);
            scope.insert(
                name.clone(),
                json!({"sha256":save.sha256,"recovery":recovery}),
            );
        }
        if scope.is_empty() {
            return Err("no saves with verified recovery points");
        }
        Ok((json!(scope), paths))
    }

    fn scope(&self, action: &Action) -> Check<(Value, Vec<PathBuf>)> {
        match action {
            Action::Restore {
                source,
                backup,
                destination,
                name,
            } => {
                let b = self.backup(source, backup)?;
                let target = self.checked(destination)?;
                if target.config != b.config {
                    return Err("incompatible game or mods");
                }
                self.available(destination, name)?;
                b.archive.verify(&self.vault()?)?;
                Ok((json!({"world":b.world,"sha256":b.archive.sha256}), vec![]))
            }
            Action::DeleteBackup { source, backup } => {
                let b = self.backup(source, backup)?;
                if b.pinned {
                    return Err("backup is pinned");
                }
                let vault = self.vault()?;
                let path = b.archive.verify(&vault)?;
                for (id, other) in &self.index.backups {
                    if id != backup
                        && b.matches(other)
                        && other.proven()?
                        && other.archive.key != b.archive.key
                        && let Ok(remaining) = self.independent_copy(other, &vault)
                        && !same_file::is_same_file(&path, remaining).disk()?
                    {
                        return Ok((
                            json!({"world":b.world,"sha256":b.archive.sha256,"remaining":id}),
                            vec![path],
                        ));
                    }
                }
                Err("cannot remove the last rehearsed recovery point")
            }
            Action::DeleteSave { server, name } => self.removal(server, Some(name)),
            Action::Wipe { server } | Action::DeleteInstance { server } => {
                self.removal(server, None)
            }
        }
    }

    pub fn action(&mut self, action: Action, confirmation: Option<String>) -> Check<Value> {
        let (scope, remove) = self.scope(&action)?;
        let token = digest(&(&self.index, &action, &scope))?;
        let Some(confirm) = confirmation else {
            return Ok(json!({"action":action,"scope":scope,"confirmation":token}));
        };
        if confirm != token {
            return Err("scope changed, review again");
        }
        match action {
            Action::Restore {
                source,
                backup,
                destination,
                name,
            } => {
                let archive = self.backup(&source, &backup)?.archive.clone();
                self.insert(
                    &destination,
                    &name,
                    &archive.path(&self.vault()?)?,
                    Some(&archive.sha256),
                )?;
                return Ok(json!({"restored":name,"destination":destination}));
            }
            Action::DeleteBackup { backup, .. } => {
                self.index.backups.remove(&backup);
            }
            Action::DeleteSave { server, name } => {
                let target = self.edit(&server)?;
                target.saves.remove(&name);
                if target.selected.as_ref() == Some(&name) {
                    target.selected = None;
                }
            }
            Action::Wipe { server } => {
                let target = self.edit(&server)?;
                target.saves.clear();
                target.selected = None;
                target.schedule = None;
                target.preview = None;
            }
            Action::DeleteInstance { server } => {
                // Retire the identity and its schedule. Never recursively delete
                // unrecognized files, user mods or the shared installation.
                self.index.servers.remove(&server);
            }
        }
        self.commit()?;
        for path in remove {
            fs::remove_file(path).map_err(|_| "committed, orphan archive needs cleanup")?;
        }
        Ok(json!({"applied":true}))
    }
}
