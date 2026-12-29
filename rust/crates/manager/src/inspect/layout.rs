use super::{Check, Config, Server, files, saves};
use same_file::Handle;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

const MISMATCH: &str = "inconsistent instance or version reference";

pub(super) struct Layout<'a> {
    root: &'a Path,
    servers: &'a Path,
    backups: PathBuf,
    manual: Option<PathBuf>,
    // Keep handles open for the scan so file identities remain stable on Windows.
    instances: HashSet<Handle>,
}

impl<'a> Layout<'a> {
    pub(super) fn new(root: &'a Path, servers: &'a Path, config: &Config) -> Check<Self> {
        let data = files::directory(root, &config.fsm_data_dir)?;
        let instances = files::resolve(servers, "instances")?;
        if within(root, &data, instances.as_deref())? {
            return Err("manager data inside instance tree");
        }
        let backups = files::resolve(&data, "backups")?;
        let manual = config
            .factorio_dir
            .as_deref()
            .filter(|path| !path.is_empty())
            .map(|path| files::resolve(root, path))
            .transpose()?
            .flatten();
        if let Some(directory) = &manual
            && (within(root, directory, instances.as_deref())?
                || within(root, directory, backups.as_deref())?)
        {
            return Err("manual installation inside instance or backup tree");
        }
        Ok(Self {
            root,
            servers,
            backups: data.join("backups"),
            manual,
            instances: HashSet::new(),
        })
    }

    pub(super) fn instance(&mut self, server: &Server) -> Check<usize> {
        let field = |key: &str| server.paths.get(key).ok_or("missing catalog path");
        let instance = files::directory(self.root, field("root")?)?;
        for part in [&server.id, &server.version] {
            if !files::portable(part) || part.contains('/') {
                return Err(MISMATCH);
            }
        }
        if instance != self.servers.join("instances").join(&server.id) {
            return Err(MISMATCH);
        }
        let handle =
            Handle::from_path(&instance).map_err(|_| "cannot identify instance directory")?;
        if !self.instances.insert(handle) {
            return Err("duplicate physical instance directory");
        }

        let version = files::directory(self.root, field("version_dir")?)?;
        let binary = files::file(
            self.root,
            field("factorio_binary")?,
            "missing pinned game binary",
        )?;
        self.installation(&server.version, &version, &binary)?;

        let saves = files::directory(self.root, field("saves_dir")?)?;
        let mods = files::directory(self.root, field("mods_dir")?)?;
        let settings = files::file(self.root, field("settings_file")?, "missing settings")?;
        if saves != instance.join("saves")
            || mods != instance.join("mods")
            || settings != instance.join("config/server-settings.json")
        {
            return Err(MISMATCH);
        }
        let backups = self.backups.join(&server.id);
        self.optional_paths(server, &instance, &version, &backups)?;
        saves::check(&saves, &server.last_save)
    }

    fn installation(&self, label: &str, version: &Path, binary: &Path) -> Check<()> {
        let managed = version == self.servers.join("versions").join(label);
        let windows = binary == version.join("bin/x64/factorio.exe");
        if managed && (windows || binary == version.join("bin/x64/factorio")) {
            return Ok(());
        }
        // Go's Windows --dir override uses the configured root, never an
        // arbitrary catalog-supplied path to an executable.
        if windows && self.manual.as_deref() == Some(version) {
            return Ok(());
        }
        Err(MISMATCH)
    }

    fn optional_paths(
        &self,
        server: &Server,
        instance: &Path,
        version: &Path,
        backups: &Path,
    ) -> Check<()> {
        // Mirror Go's buildInstancePaths. Require ownership even for a missing
        // leaf, e.g. a log or a schedule the game has not created yet.
        for (key, value) in &server.paths {
            let (expected, directory) = match key.as_str() {
                "root" | "version_dir" | "factorio_binary" | "saves_dir" | "mods_dir"
                | "settings_file" => continue,
                "base_mod_dir" => (version.join("data/base"), true),
                "mod_pack_dir" => (instance.join("mod_packs"), true),
                "config_dir" => (instance.join("config"), true),
                "config_file" => (instance.join("config/config.ini"), false),
                "admin_file" => (instance.join("config/server-adminlist.json"), false),
                "logs_dir" => (instance.join("logs"), true),
                "console_log_file" => (instance.join("logs/factorio-server-console.log"), false),
                "factorio_log" => (instance.join("logs/factorio-current.log"), false),
                "mod_settings_dat" => (instance.join("mods/mod-settings.dat"), false),
                "backups_dir" => (backups.to_owned(), true),
                "backup_schedule_file" => (backups.join("backup-schedule.json"), false),
                _ => return Err("unsupported catalog path field"),
            };
            if value.is_empty() {
                continue;
            }
            if !files::portable(value) || self.root.join(value) != expected {
                return Err("catalog path outside expected location");
            }
            if let Some(path) = files::resolve(self.root, value)? {
                let valid = if directory {
                    path.is_dir()
                } else {
                    path.is_file()
                };
                if !valid {
                    return Err("wrong catalog path type");
                }
            }
        }
        Ok(())
    }
}

// Check physical ancestors as well as spelling, including case and short-name
// aliases on Windows. Do not inspect parents outside the snapshot.
fn within(root: &Path, path: &Path, tree: Option<&Path>) -> Check<bool> {
    const ERROR: &str = "cannot identify catalog directory";
    let Some(tree) = tree else {
        return Ok(false);
    };
    let tree = Handle::from_path(tree).map_err(|_| ERROR)?;
    for parent in path.ancestors().take_while(|p| *p != root) {
        if Handle::from_path(parent).map_err(|_| ERROR)? == tree {
            return Ok(true);
        }
    }
    Ok(false)
}
