use super::{
    Error, Result,
    access::{Account, Profile, username},
    crypto,
};
use crate::{
    inspect::{Catalog, Config, files},
    migration, mods, tree,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Serialize, Deserialize)]
pub struct FileInfo {
    name: String,
    bytes: u64,
    modified: i64,
    // Preserve the seconds field and allow summaries from earlier previews.
    #[serde(default)]
    modified_subsec_nanos: u32,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Summary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) child_port: Option<u16>,
    pub name: String,
    version: String,
    selected: String,
    prototypes: Option<u64>,
    pub(super) mods: Option<BTreeMap<String, String>>,
    saves: Vec<FileInfo>,
    backups: Vec<FileInfo>,
}

pub struct Instance {
    pub summary: Summary,
    pub profile: Profile,
    pub icons: super::icons::Icons,
}
impl Summary {
    pub(super) fn child(
        name: String,
        version: String,
        port: u16,
        mods: BTreeMap<String, String>,
    ) -> Self {
        Self {
            name,
            version,
            child_port: Some(port),
            mods: Some(mods),
            ..Default::default()
        }
    }
    pub fn local() -> Self {
        Self {
            name: "Local preview".into(),
            ..Default::default()
        }
    }
}

pub(super) fn archives(directory: &Path) -> Result<Vec<FileInfo>> {
    let mut list = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if name.to_ascii_lowercase().ends_with(".zip") && entry.file_type()?.is_file() {
            let meta = entry.metadata()?;
            let nanos = tree::unix_nanos(meta.modified()?);
            list.push(FileInfo {
                name,
                bytes: meta.len(),
                modified: nanos.div_euclid(1_000_000_000) as i64,
                modified_subsec_nanos: nanos.rem_euclid(1_000_000_000) as u32,
            });
        }
    }
    list.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.modified_subsec_nanos.cmp(&a.modified_subsec_nanos))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(list)
}

// Only expose the count from a ready M1 index for this exact snapshot.
fn prototypes(
    cache: &Path,
    root: &Path,
    server: &crate::inspect::Server,
    mods: &BTreeMap<String, String>,
    icons: Option<&mut super::icons::Icons>,
) -> Result<u64> {
    let slot = crate::discovery::slot_id(root, &server.id);
    let index: serde_json::Value =
        files::json(cache, &format!("{slot}/current.json"), "No discovery index")?;
    let configuration = &index["configuration"];
    if index["state"] != "ready"
        || index["server_id"] != server.id
        || index["version"] != server.version
        || configuration["slot"] != slot
        || index["mods"] != serde_json::to_value(mods)?
    {
        return Err(Error::DENIED);
    }
    let game = files::directory(root, &server.paths["version_dir"])?;
    let binary = files::file(root, &server.paths["factorio_binary"], "Missing executable")?;
    let fingerprint = crate::discovery::fingerprint(
        &tree::Tree::read(&game)?,
        &tree::Tree::read(&files::directory(root, &server.paths["mods_dir"])?)?,
        &server.version,
        binary.strip_prefix(&game).map_err(|_| Error::DENIED)?,
    );
    if configuration["fingerprint"] != fingerprint {
        return Err(Error::DENIED);
    }
    let count = configuration["prototypes"].as_u64().ok_or(Error::DENIED)?;
    if let Some(icons) = icons
        && let Some(name) = index["directory"]
            .as_str()
            .filter(|s| s.starts_with("catalog-") && !s.contains('/'))
        && let Ok(dump) = files::file(
            cache,
            &format!("{slot}/{name}/data-raw-dump.json"),
            "missing",
        )
        && let Some(cache) = super::icons::build(
            &dump,
            &game,
            &files::directory(root, &server.paths["mods_dir"])?,
            mods,
        )
    {
        *icons = cache;
    }
    Ok(count)
}

pub async fn read(
    lab: &Path,
    state: &Path,
    cache: Option<&Path>,
    include_icons: bool,
) -> Result<Vec<Instance>> {
    let cache = cache.map(tree::source).transpose()?;
    let lab = tree::source(lab)?;
    tree::outside(&lab, state)?;
    let (root, mut db) = migration::dashboard_source(&lab).await?;
    let config: Config = files::json(&root, "conf.json", "invalid config")?;
    let path = format!("{}/servers.json", config.servers_root);
    let catalog: Catalog = files::json(&root, &path, "invalid catalog")?;
    let raw: serde_json::Value = files::json(&root, &path, "invalid catalog")?;
    let mut instances = Vec::new();
    for (index, server) in catalog.servers.unwrap_or_default().into_iter().enumerate() {
        let mut profile = Profile::default();
        let members:Vec<(String,String,String)>=sqlx::query_as(
            "SELECT username,password,proposed_role FROM users JOIN proposed_memberships ON user_id=users.id WHERE server_id=? AND deleted_at IS NULL")
            .bind(&server.id).fetch_all(&mut db).await?;
        for (name, encoded, role) in members {
            if !matches!(role.as_str(), "owner" | "admin" | "viewer") {
                return Err(Error::DENIED);
            }
            if profile
                .accounts
                .insert(
                    username(&name)?,
                    Account::new(&role, crypto::legacy(&encoded)?),
                )
                .is_some()
            {
                return Err(Error::invalid("Ambiguous account name"));
            }
        }
        let dir = |key: &str| -> Result<_> {
            let relative = server.paths.get(key).ok_or(Error::INTERNAL)?;
            Ok(files::directory(&root, relative)?)
        };
        let saves = archives(&dir("saves_dir")?)?;
        let fallback = format!("{}/backups/{}", config.fsm_data_dir, server.id);
        let relative = server
            .paths
            .get("backups_dir")
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(&fallback);
        let backups = files::resolve(&root, relative)?
            .map(|path| archives(&path))
            .transpose()?
            .unwrap_or_default();
        let active = mods::active(&dir("version_dir")?, &dir("mods_dir")?, &server.version).ok();
        let name = raw["servers"][index]["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| format!("Server {}", server.id));
        let mut icons = super::icons::Icons::default();
        instances.push(Instance {
            summary: Summary {
                child_port: None,
                name,
                prototypes: cache.as_deref().zip(active.as_ref()).and_then(|(c, m)| {
                    prototypes(c, &root, &server, m, include_icons.then_some(&mut icons)).ok()
                }),
                version: server.version,
                selected: server.last_save,
                mods: active,
                saves,
                backups,
            },
            profile,
            icons,
        });
    }
    if instances.is_empty() {
        return Err(Error::invalid("No imported servers"));
    }
    Ok(instances)
}
