//! Stopped hosts only. Prove that the selected save loads using a private
//! copy before replacing the list. Keep ZIPs, inactive records and settings.
use super::*;
use crate::mods;
use std::io::Write;

const LIST: &str = "game/mods/mod-list.json";
const CHANGED: Error = Error(409, "Refresh the current world and mods first");

fn replace(root: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|_| Error::INTERNAL)?;
    Ok(())
}

fn receipt(root: &Path, value: &Value) -> Result<()> {
    replace(root, &root.join("host.json"), &serde_json::to_vec(value)?)
}

// The mod list rename is the commit point. An interruption on either side
// can leave a prepared receipt. Accept only the two exact verified trees.
pub(super) fn open(root: &Path) -> Result<Value> {
    let mut value: Value = files::json(root, "host.json", INVALID)?;
    if let Some(next) = value.as_object_mut().and_then(|m| m.remove("pending_mods")) {
        let current = inputs(root)?;
        if current["mods"] == next["hash"] {
            value["inputs"]["mods"] = next["hash"].clone();
            value["mod_change"] = next;
        }
        if current != value["inputs"] {
            return Err(Error::invalid(INVALID));
        }
        receipt(root, &value)?;
    }
    Ok(value)
}

fn restored(root: &Path, receipt: &Value) -> Result<Vec<u8>> {
    let key = receipt["mod_change"]["restore"]
        .as_str()
        .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(Error(409, "No previous mod list available"))?;
    let name = format!("backups/mods-{key}.json");
    let bytes = files::json_bytes(root, &name, INVALID)?;
    if format!("{:x}", Sha256::digest(&bytes)) != key {
        return Err(Error(409, "Previous mod list changed"));
    }
    Ok(bytes)
}

fn disable(list: &mut Value, current: &Value, pack: &Value) -> Result<Vec<String>> {
    let before = current.as_object().ok_or(CHANGED)?;
    let after = pack
        .as_object()
        .ok_or(Error::invalid("Choose mods to disable"))?;
    if !after.contains_key("base")
        || after.len() >= before.len()
        || after
            .iter()
            .any(|(name, version)| before.get(name) != Some(version))
    {
        return Err(Error::invalid(
            "Only disabling currently enabled mods is allowed",
        ));
    }
    let mut disabled = Vec::new();
    for row in list["mods"].as_array_mut().ok_or(CHANGED)? {
        let name = row["name"].as_str().ok_or(CHANGED)?;
        if row["enabled"] == true && !after.contains_key(name) {
            disabled.push(name.to_owned());
            row["enabled"] = false.into();
        }
    }
    Ok(disabled)
}

// The activity revision refreshes independently of the draft. Bind review to
// the installed tree, resolved version pins and exact rollback target instead.
pub(super) fn fingerprint(receipt: &Value, pins: &Value) -> String {
    crypto::digest(
        &json!([
            receipt["inputs"]["mods"],
            pins,
            receipt["mod_change"]["restore"]
        ])
        .to_string(),
    )
}

impl Host {
    pub(super) fn project_mods(&self, server: &mut Value) {
        let change = self.mod_change.lock().unwrap();
        if let Some(pack) = change["pack"].as_object() {
            server["mods"] = Value::Object(pack.clone());
            server["can_restore"] = (!change["restore"].is_null()).into();
            server["prototypes"] = Value::Null;
        }
    }

    pub fn disable_mods(&self, data: &Value) -> Result<Value> {
        self.change_mods(data, false)
    }

    pub fn restore_mods(&self, data: &Value) -> Result<Value> {
        self.change_mods(data, true)
    }

    fn confirmed_world(&self, data: &Value, op: &str) -> Result<String> {
        let selected = worlds::selection(&self.root)?;
        let activity = self.activity.lock().unwrap();
        if activity.pending.as_deref() != Some(op)
            || activity.selected != selected
            || data["previous"] != selected
            || data["confirm"] != true
            || (op == "restore-mods" && data.get("pack").is_some())
        {
            return Err(CHANGED);
        }
        Ok(selected)
    }

    fn change_mods(&self, data: &Value, restore: bool) -> Result<Value> {
        let op = if restore {
            "restore-mods"
        } else {
            "disable-mods"
        };
        let selected = self.confirmed_world(data, op)?;
        let root = &self.root;
        let original = open(root)?;
        if original["inputs"] != inputs(root)?
            || files::resolve(root, "game/.runtime-owner")?.is_some()
        {
            return Err(CHANGED);
        }
        let install = files::directory(root, "install")?;
        let version = original["version"].as_str().ok_or(CHANGED)?;
        let cap = serde_json::from_value(original["memory"].clone())?;
        let (_job, work) = worlds::reserve_job(self)?;
        let run = work.join("run");
        let test = Instance::create(&install, &files::directory(root, "game/mods")?, &run, cap)?;
        let dir = files::directory(&run, "mods")?;
        if Tree::read(&dir)?.key() != original["inputs"]["mods"] {
            return Err(CHANGED);
        }
        let old = files::json_bytes(&dir, "mod-list.json", INVALID)?;
        let current = serde_json::to_value(mods::active(&install, &dir, version)?)?;
        if data["mod_fingerprint"] != fingerprint(&original, &current) {
            return Err(CHANGED);
        }
        let (bytes, disabled) = if restore {
            (restored(root, &original)?, vec![])
        } else {
            let mut list = serde_json::from_slice(&old)?;
            let removed = disable(&mut list, &current, &data["pack"])?;
            (serde_json::to_vec(&list)?, removed)
        };
        fs::write(dir.join("mod-list.json"), &bytes)?;
        let pack = serde_json::to_value(mods::active(&install, &dir, version)?)?;
        if !restore && pack != data["pack"] {
            return Err(CHANGED);
        }
        let hash = Tree::read(&dir)?.key();
        preflight(root, &selected, test)?;
        if worlds::selection(root)? != selected
            || files::resolve(root, "game/.runtime-owner")?.is_some()
            || inputs(root)? != original["inputs"]
            || files::json::<Value>(root, "host.json", INVALID)? != original
        {
            return Err(CHANGED);
        }
        ticket::backup(root, &selected)?;
        let previous = format!("{:x}", Sha256::digest(&old));
        let folder = files::directory(root, "backups")?;
        let backup = folder.join(format!("mods-{previous}.json"));
        replace(&folder, &backup, &old)?;
        let next = json!({"hash": hash, "pack": pack, "restore": (!restore).then_some(previous)});
        publish(root, original, &next, &bytes)?;
        *self.mod_change.lock().unwrap() = next;
        *self.content.lock().unwrap() = None;
        *self.generator.lock().unwrap() = Default::default();
        let mut activity = self.activity.lock().unwrap();
        activity.backup = Some(crate::dashboard::now());
        activity.last = format!("Completed · {op}");
        Ok(json!({"pack":pack,"disabled":disabled,"selected":selected,"restored":restore}))
    }
}

fn preflight(root: &Path, selected: &str, test: Instance) -> Result<()> {
    let source = files::file(root, &format!("game/saves/{selected}"), INVALID)?;
    fs::copy(&source, test.world())?;
    let world = digest(&test.world())?;
    test.sample_save()
        .map_err(|_| Error::invalid("Factorio could not load a copy with these mods"))?;
    if digest(&source)? != world {
        return Err(CHANGED);
    }
    Ok(())
}

fn publish(root: &Path, mut old: Value, next: &Value, bytes: &[u8]) -> Result<()> {
    let target = files::file(root, LIST, INVALID)?;
    old["pending_mods"] = next.clone();
    receipt(root, &old)?;
    replace(root, &target, bytes)?;
    old.as_object_mut().unwrap().remove("pending_mods");
    old["inputs"]["mods"] = next["hash"].clone();
    old["mod_change"] = next.clone();
    receipt(root, &old)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disable_only_changes_enabled_flags() {
        let current = json!({"base":"2.1.28","moon":"3.1.1"});
        let original = json!({"custom":7, "mods":[
            {"name":"base","enabled":true},
            {"name":"moon","enabled":true,"version":"3.1.1","custom":23},
            {"name":"old","enabled":false,"title":"preserved"}
        ]});
        for invalid in [
            current.clone(),
            json!({}),
            json!({"base":"2.1.27"}),
            json!({"base":"2.1.28","extra":"2.0.0"}),
        ] {
            assert!(disable(&mut original.clone(), &current, &invalid).is_err());
        }
        let mut actual = original.clone();
        assert_eq!(
            disable(&mut actual, &current, &json!({"base":"2.1.28"})).unwrap(),
            ["moon"]
        );
        let mut expected = original;
        expected["mods"][1]["enabled"] = false.into();
        assert_eq!(actual, expected);
    }

    #[test]
    fn interrupted_change_recovers_only_old_or_preflighted_tree() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for path in ["game/mods", "install/bin/x64"] {
            fs::create_dir_all(root.join(path)).unwrap();
        }
        for path in ["game/config.ini", "game/server-settings.json", LIST] {
            fs::write(root.join(path), b"old").unwrap();
        }
        fs::write(
            root.join(format!(
                "install/bin/x64/factorio{}",
                std::env::consts::EXE_SUFFIX
            )),
            b"engine",
        )
        .unwrap();
        let old = json!({"inputs":inputs(root).unwrap()});
        fs::write(root.join(LIST), b"new").unwrap();
        let new = inputs(root).unwrap();
        let staged = json!({"inputs":old["inputs"],"pending_mods":{"hash":new["mods"]}});
        receipt(root, &staged).unwrap();
        fs::write(root.join(LIST), b"unexpected").unwrap();
        assert!(open(root).is_err());
        fs::write(root.join(LIST), b"old").unwrap();
        assert_eq!(open(root).unwrap(), old);
        receipt(root, &staged).unwrap();
        fs::write(root.join(LIST), b"new").unwrap();
        assert_eq!(open(root).unwrap()["inputs"], new);
        assert_eq!(open(root).unwrap()["mod_change"], staged["pending_mods"]);
    }
}
