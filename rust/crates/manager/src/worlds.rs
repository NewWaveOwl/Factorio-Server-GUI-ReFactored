//! Offline, single-operator M4 lab. Only the explicit engine jobs run the game.
mod action;
mod backup;
mod jobs;
pub(crate) mod map;
mod store;
use crate::{
    inspect::{Check, files},
    tree::{self, Tree},
};
pub use backup::watch;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
use store::*;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Init,
    Add {
        install: PathBuf,
        mods: PathBuf,
        version: String,
        #[serde(default)]
        cap_mib: u32,
    },
    List,
    Status {
        server: String,
    },
    Settings {
        server: String,
        patch: Value,
    },
    Select {
        server: String,
        name: String,
    },
    Upload {
        server: String,
        name: String,
        file: PathBuf,
    },
    Download {
        server: String,
        name: String,
    },
    Backup {
        server: String,
        name: String,
    },
    Backups {
        server: Option<String>,
    },
    Export {
        source: String,
        backup: String,
    },
    Metadata {
        source: String,
        backup: String,
        label: Option<String>,
        pinned: Option<bool>,
    },
    Schedule {
        server: String,
        interval_seconds: u64,
        keep: usize,
    },
    Tick {
        server: String,
    },
    Rehearse {
        source: String,
        backup: String,
        destination: String,
    },
    Plan {
        action: action::Action,
    },
    Apply {
        action: action::Action,
        confirmation: String,
    },
    Discover {
        server: String,
    },
    Preview {
        server: String,
        name: String,
        draft: map::Draft,
    },
    Create {
        server: String,
        name: String,
        draft: map::Draft,
        preview: String,
    },
}

pub fn run(path: &Path, trust: bool) -> Check<Value> {
    let mut input = Vec::new();
    io::stdin().take(65537).read_to_end(&mut input).disk()?;
    if input.len() > 65536 {
        return Err("world request too large");
    }
    let request: Request = serde_json::from_slice(&input).map_err(|_| "invalid world request")?;
    let mut lab = Lab::open(path, matches!(request, Request::Init), trust)?;
    use Request::*;
    match request {
        Init => {
            lab.commit()?;
            Ok(json!({"lab":lab.index.lab}))
        }
        Add {
            install,
            mods,
            version,
            cap_mib,
        } => lab.add(&install, &mods, version, cap_mib),
        List => Ok(json!({"servers":lab.index.servers.keys().collect::<Vec<_>>()})),
        Status { server } => lab.status(&server),
        Settings { server, patch } => lab.settings(&server, patch),
        Select { server, name } => {
            lab.stopped(&server)?;
            lab.save(&server, &name)?.1.verify(&lab.dir(&server)?)?;
            lab.edit(&server)?.selected = (name != "Load Latest").then_some(name);
            lab.commit()?;
            lab.status(&server)
        }
        Upload { server, name, file } => {
            if !fs::symlink_metadata(&file).disk()?.is_file() {
                return Err("expected a regular ZIP file");
            }
            let path = file.canonicalize().disk()?;
            tree::outside(&lab.root, &path)?;
            if path.components().any(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with(".fsm-save-")
            }) {
                return Err("unpublished recovery stage");
            }
            Ok(json!(lab.insert(&server, &name, &path, None)?))
        }
        Download { server, name } => lab.export(lab.save(&server, &name)?.1, &lab.dir(&server)?),
        Backup { server, name } => lab.capture(&server, &name, false),
        Backups { server } => {
            let found: Table<_> = lab
                .index
                .backups
                .iter()
                .filter(|(_, b)| server.as_ref().is_none_or(|s| *s == b.source))
                .map(|(id, b)| (id.clone(), b))
                .collect();
            Ok(json!({"backups":found}))
        }
        Export { source, backup } => {
            lab.export(&lab.backup(&source, &backup)?.archive, &lab.vault()?)
        }
        Metadata {
            source,
            backup,
            label,
            pinned,
        } => lab.metadata(&source, &backup, label, pinned),
        Schedule {
            server,
            interval_seconds,
            keep,
        } => lab.schedule(&server, interval_seconds, keep),
        Tick { server } => lab.tick(&server),
        Rehearse {
            source,
            backup,
            destination,
        } => lab.rehearse(&source, &backup, &destination),
        Plan { action } => lab.action(action, None),
        Apply {
            action,
            confirmation,
        } => lab.action(action, Some(confirmation)),
        Discover { server } => lab.discover(&server),
        Preview {
            server,
            name,
            draft,
        } => lab.map(&server, &name, draft, None),
        Create {
            server,
            name,
            draft,
            preview,
        } => lab.map(&server, &name, draft, Some(preview)),
    }
}

impl Lab {
    fn add(&mut self, install: &Path, mods: &Path, version: String, cap_mib: u32) -> Check<Value> {
        server_runtime::process::check_cap(cap_mib).map_err(|_| "unsupported memory cap")?;
        let install = tree::source(install)?;
        let pack = tree::source(mods)?;
        tree::outside(&install, &self.root)?;
        tree::outside(&pack, &self.root)?;
        tree::outside(&self.root, &install)?;
        tree::outside(&self.root, &pack)?;
        files::file(
            &install,
            &format!("bin/x64/factorio{}", std::env::consts::EXE_SUFFIX),
            MISSING,
        )?;
        let s = id()?;
        let dir = files::directory(&self.root, "instances")?.join(&s);
        fs::create_dir(&dir).disk()?;
        Tree::read(&pack)?.copy(&pack, &dir.join("mods"))?;
        let config = self.configuration(&s, &install, &version)?;
        self.index.servers.insert(
            s.clone(),
            Server {
                install,
                config,
                cap_mib,
                saves: Table::new(),
                selected: None,
                schedule: None,
                settings: json!({}),
                catalog: None,
                preview: None,
            },
        );
        self.commit()?;
        Ok(json!({"server":s}))
    }

    fn status(&self, s: &str) -> Check<Value> {
        let v = self.server(s)?;
        Ok(
            json!({"server":s,"saves":v.saves,"selected":v.selected.as_deref().unwrap_or("Load Latest"),
            "schedule":v.schedule,"configuration":v.config,"cap_mib":v.cap_mib,
            "settings":v.settings,"catalog":v.catalog,"preview":v.preview}),
        )
    }

    fn settings(&mut self, s: &str, patch: Value) -> Check<Value> {
        self.stopped(s)?;
        let v = self.edit(s)?;
        for (field, value) in patch.as_object().ok_or("invalid settings patch")? {
            let valid = match field.as_str() {
                "name" | "description" => value.as_str().is_some_and(|s| {
                    s.len() <= 256
                        && !s.chars().any(char::is_control)
                        && (field != "name" || !s.trim().is_empty())
                }),
                "max_players" => value.as_u64().is_some_and(|n| n <= 65535),
                "auto_pause" => value.is_boolean(),
                _ => false,
            };
            if !valid {
                return Err("unsupported setting or value");
            }
            v.settings[field] = value.clone();
        }
        v.preview = None;
        self.commit()?;
        self.status(s)
    }

    fn export(&self, b: &Blob, dir: &Path) -> Check<Value> {
        let out = files::directory(&self.root, "exports")?;
        let copy = stage(&b.path(dir)?, &out, Some(&b.sha256))?;
        Ok(json!({"file":format!("{}.zip",copy.key),"sha256":copy.sha256}))
    }
}
