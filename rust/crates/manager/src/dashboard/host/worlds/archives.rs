//! Only resolve identifiers from the current host's own ZIP listing. Never
//! construct a deletion path from a client-supplied filename or row index.
use super::*;
use identity::identity;
use std::collections::BTreeSet;

const CHANGED: Error = Error(409, "Archive selection changed");
const INVALID_BATCH: Error = Error(400, "Confirm a valid archive selection");

impl Host {
    fn archive_id(&self, dir: &Path, kind: &str, name: &str) -> Option<String> {
        if name.contains(['/', '\\']) || !name.to_ascii_lowercase().ends_with(".zip") {
            return None;
        }
        let path = files::file(dir, name, INVALID).ok()?;
        let meta = fs::symlink_metadata(&path).ok()?;
        let stamp = tree::unix_nanos(meta.modified().ok()?);
        let id = identity(&path)?;
        let binding = serde_json::to_string(&(&self.id, kind, name, id, stamp, meta.len())).ok()?;
        Some(crypto::digest(&binding))
    }

    pub(super) fn archive_listing(
        &self,
        dir: &Path,
        kind: &str,
        admin: bool,
        selected: &Value,
    ) -> Result<Value> {
        let mut entries = json!(catalog::archives(dir)?);
        if admin {
            for entry in entries.as_array_mut().unwrap() {
                if kind == "saves" && entry["name"] == *selected {
                    continue;
                }
                if let Some(id) = entry["name"]
                    .as_str()
                    .and_then(|name| self.archive_id(dir, kind, name))
                {
                    entry["delete_id"] = id.into();
                }
            }
        }
        Ok(entries)
    }

    pub fn delete_archives(&self, kind: &str, data: &Value) -> Result<Value> {
        // The body limit is 8 KiB, including session and revision.
        let ids = data["ids"]
            .as_array()
            .filter(|ids| (1..=150).contains(&ids.len()))
            .ok_or(INVALID_BATCH)?;
        let mut wanted: BTreeSet<_> = ids.iter().filter_map(Value::as_str).collect();
        if data["confirmed"] != true || wanted.len() != ids.len() {
            return Err(INVALID_BATCH);
        }
        let folder = match kind {
            "saves" if files::resolve(&self.root, "game/.runtime-owner")?.is_none() => "game/saves",
            "backups" => "backups",
            _ => return Err(CHANGED),
        };
        let selected = selection(&self.root)?;
        if self.activity.lock().unwrap().selected != selected {
            return Err(CHANGED);
        }
        let active = files::file(&self.root, &format!("game/saves/{selected}"), INVALID)?;
        let dir = files::directory(&self.root, folder)?;
        let entries = self.archive_listing(&dir, kind, true, &json!(selected))?;
        let mut targets = Vec::new();
        for entry in entries.as_array().unwrap() {
            let Some(id) = entry["delete_id"].as_str() else {
                continue;
            };
            if wanted.remove(id) {
                let name = entry["name"].as_str().ok_or(CHANGED)?;
                let path = files::file(&dir, name, INVALID)?;
                if same_file::is_same_file(&active, &path)?
                    || path.metadata()?.permissions().readonly()
                {
                    return Err(CHANGED);
                }
                targets.push((name, id));
            }
        }
        // Reject stale or mixed batches before unlinking anything. The host
        // ticket excludes world switches, new backups and concurrent deletes.
        if !wanted.is_empty() {
            return Err(CHANGED);
        }
        let mut deleted = 0;
        for (name, id) in targets {
            if files::directory(&self.root, folder).ok().as_ref() != Some(&dir)
                || self.archive_id(&dir, kind, name).as_deref() != Some(id)
                || fs::remove_file(dir.join(name)).is_err()
            {
                break;
            }
            deleted += 1;
        }
        if deleted == 0 {
            return Err(CHANGED);
        }
        Ok(json!({"deleted":deleted, "requested":ids.len()}))
    }
}
