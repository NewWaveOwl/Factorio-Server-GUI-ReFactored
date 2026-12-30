//! Administrator jobs accept names and settings only. All paths are resolved here.
use super::*;
use crate::{
    dashboard::catalog,
    worlds::map::{self, Catalog, Draft},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Generator {
    catalog: Option<(Catalog, bool, Value)>,
    preview: Option<(String, Value, Instant)>,
}

// The vanilla job uses its own base-only directory, not the primary mod pack.
#[derive(serde::Serialize)]
pub(super) struct Fingerprint {
    pub data: String,
    pub mods: String,
}

pub(super) const MOD_CONFLICT: Error = Error(409, "Mods changed since preview");

impl Fingerprint {
    pub(super) fn instance(
        &self,
        install: &Path,
        mods: &Path,
        game: &Path,
        cap: u32,
    ) -> Result<Instance> {
        Instance::create(install, mods, game, cap).map_err(|error| {
            // Removal of a mod or the list itself can interrupt the copy.
            if Tree::read(mods).is_ok_and(|tree| tree.key() == self.mods) {
                error.into()
            } else {
                MOD_CONFLICT
            }
        })
    }
}

pub(super) fn game_data(root: &Path) -> Result<String> {
    Ok(Tree::read(&files::directory(root, "install/data")?)?.key())
}

fn managed(name: &str) -> bool {
    name == "World.zip"
        || name
            .strip_prefix("Map-")
            .and_then(|n| n.strip_suffix(".zip"))
            .is_some_and(valid_name)
}

fn valid_name(name: &str) -> bool {
    (1..=60).contains(&name.len())
        && name == name.trim()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
}

pub(super) fn selection(root: &Path) -> Result<String> {
    let name = if files::resolve(root, "active-world.json")?.is_some() {
        files::json(root, "active-world.json", INVALID)?
    } else {
        String::from("World.zip")
    };
    if !managed(&name) {
        return Err(Error::invalid(INVALID));
    }
    files::file(root, &format!("game/saves/{name}"), INVALID)?;
    Ok(name)
}

impl Host {
    pub fn project(&self, snapshot: &mut Value, admin: bool) {
        let selected = self.activity.lock().unwrap().selected.clone();
        let server = &mut snapshot["server"];
        server["import_selection"] = server["selected"].take();
        server["selected"] = selected.into();
        let mut errors = Vec::new();
        for (key, path) in [("saves", "game/saves"), ("backups", "backups")] {
            let listing = files::directory(&self.root, path)
                .ok()
                .and_then(|dir| catalog::archives(&dir).ok());
            server[key] = match listing {
                Some(entries) => json!(entries),
                None => {
                    errors.push(key);
                    json!([])
                }
            };
        }
        if admin {
            let names: Vec<_> = server["saves"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|f| f["name"].as_str().filter(|s| managed(s)))
                .collect();
            snapshot["worlds"] = json!({"choices":names,"primary":self.primary,"address":self.address,"next_port":self.next_port()});
        }
        snapshot["storage_errors"] = json!(errors);
    }

    fn switch_world(&self, name: &str) -> Result<Value> {
        if !managed(name) || files::resolve(&self.root, "game/.runtime-owner")?.is_some() {
            return Err(Error(409, "Unknown world or unresolved process ownership"));
        }
        let old = selection(&self.root)?;
        if old == name || self.activity.lock().unwrap().selected != old {
            return Err(Error(409, "Selection changed"));
        }
        // Compare exact directory entries even on case-insensitive volumes.
        let dir = files::directory(&self.root, "game/saves")?;
        if !fs::read_dir(dir)?.flatten().any(|e| e.file_name() == name) {
            return Err(Error::invalid("Unknown world"));
        }
        let target = files::file(&self.root, &format!("game/saves/{name}"), INVALID)?;
        save_archive::validate_publication(&target).map_err(|_| Error::invalid("Invalid world"))?;
        ticket::backup(&self.root, &old)?;
        let next = tempfile::NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(next.as_file(), name)?;
        next.as_file().sync_all()?;
        self.fleet.select(&self.id, Selection::Named(name.into()))?;
        if next.persist(self.root.join("active-world.json")).is_err() {
            self.fleet.select(&self.id, Selection::Named(old))?;
            return Err(Error::INTERNAL);
        }
        let mut activity = self.activity.lock().unwrap();
        activity.selected = name.into();
        activity.backup = Some(crate::dashboard::now());
        activity.last = format!("Selected · {name}");
        Ok(json!({"selected":name}))
    }

    pub fn world_job(&self, data: &Value) -> Result<Job> {
        let op = data["operation"].as_str().ok_or(Error::DENIED)?;
        let receipt: Value = files::json(&self.root, "host.json", INVALID)?;
        let current = inputs(&self.root)?;
        if op == "create" && current["mods"] != receipt["inputs"]["mods"] {
            return Err(MOD_CONFLICT);
        }
        if current != receipt["inputs"] {
            return Err(Error::invalid(INVALID));
        }
        if op == "switch" {
            if data["previous"] != self.activity.lock().unwrap().selected {
                return Err(Error(409, "Selection changed"));
            }
            return self
                .switch_world(data["name"].as_str().unwrap_or_default())
                .map(Job::Done);
        }
        let vanilla = data["vanilla"] == true;
        let server = data["new_server"] == true;
        if (server && !self.primary) || (vanilla && !server) {
            return Err(Error::DENIED);
        }
        let tmp = tempfile::Builder::new()
            .prefix(".map-job-")
            .tempdir_in(&self.root)?;
        let mods = if vanilla {
            let path = tmp.path().join("base-pack");
            fs::create_dir(&path)?;
            fs::write(
                path.join("mod-list.json"),
                br#"{"mods":[{"name":"base","enabled":true}]}"#,
            )?;
            path
        } else {
            files::directory(&self.root, "game/mods")?
        };
        let fingerprint = Fingerprint {
            data: game_data(&self.root)?,
            mods: if vanilla {
                Tree::read(&mods)?.key()
            } else {
                receipt["inputs"]["mods"]
                    .as_str()
                    .ok_or(Error::invalid(INVALID))?
                    .to_owned()
            },
        };
        let generation = json!([receipt["inputs"], fingerprint]);
        let install = files::directory(&self.root, "install")?;
        let run = tmp.path().join("run");
        let memory = receipt["memory"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Error::invalid(INVALID))?;
        let engine = fingerprint.instance(&install, &mods, &run, memory)?;
        if Tree::read(&files::directory(&run, "mods")?)?.key() != fingerprint.mods {
            return Err(MOD_CONFLICT);
        }
        let mut generator = self.generator.lock().unwrap();
        if op == "discover" {
            *generator = Generator::default();
            engine
                .dump_prototypes()
                .map_err(|_| Error::invalid("Discovery failed"))?;
            let catalog = Catalog::read(&run)?;
            let result = json!({"catalog":catalog});
            generator.catalog = Some((catalog, vanilla, generation));
            return Ok(Job::Done(result));
        }
        let draft: Draft = serde_json::from_value(data["draft"].clone())?;
        let name = data["name"]
            .as_str()
            .filter(|s| valid_name(s))
            .ok_or(Error::invalid("Invalid name"))?;
        let (catalog, base, identity) = generator
            .catalog
            .as_ref()
            .ok_or(Error(409, "Discover settings first"))?;
        if *base != vanilla || *identity != generation {
            *generator = Generator::default();
            return Err(Error(409, "Game inputs changed. Discover settings again"));
        }
        catalog.validate(&draft)?;
        let file = format!("Map-{name}.zip");
        if !server && files::resolve(&self.root, &format!("game/saves/{file}"))?.is_some() {
            return Err(Error(409, "World already exists"));
        }
        let binding = json!([data["session_id"], name, server, vanilla, draft, generation]);
        let settings = serde_json::to_vec(&draft.settings)?;
        if op == "preview" {
            generator.preview = None;
            engine
                .generate_map(Some(&settings), Some(&draft.planet))
                .map_err(|_| Error::invalid("Preview failed"))?;
            let png = map::image(&run)?;
            if game_data(&self.root)? != fingerprint.data {
                *generator = Generator::default();
                return Err(Error(409, "Game data changed during preview"));
            }
            let token = crypto::token();
            generator.preview = Some((token.clone(), binding, Instant::now()));
            return Ok(Job::Done(
                json!({"preview":token,"image":format!("data:image/png;base64,{}",STANDARD.encode(png)),"creatable":draft.creatable()}),
            ));
        }
        if op != "create" || !draft.creatable() {
            return Err(Error::invalid("Planet is preview only"));
        }
        if !generator.preview.as_ref().is_some_and(|(key, b, at)| {
            data["preview"] == *key && b == &binding && at.elapsed() < Duration::from_secs(900)
        }) {
            return Err(Error(409, "Preview is stale"));
        }
        let provision = server.then(|| self.provision(data)).transpose()?;
        generator.preview = None;
        drop(generator);
        engine
            .generate_map(Some(&settings), None)
            .map_err(|_| Error::invalid("World creation failed"))?;
        if inputs(&self.root)? != receipt["inputs"] {
            return Err(Error(409, "Game inputs changed during generation"));
        }
        if game_data(&self.root)? != fingerprint.data {
            return Err(Error(409, "Game data changed during generation"));
        }
        if let Some(settings) = provision {
            return self.create_child(settings, &receipt, &mods, &engine.world(), &fingerprint);
        }
        let dir = files::directory(&self.root, "game/saves")?;
        let mut stage = tempfile::NamedTempFile::new_in(&dir)?;
        std::io::copy(&mut fs::File::open(engine.world())?, stage.as_file_mut())?;
        stage.as_file().sync_all()?;
        if digest(stage.path())? != digest(&engine.world())? {
            return Err(Error::invalid(INVALID));
        }
        stage
            .persist_noclobber(dir.join(&file))
            .map_err(|_| Error(409, "World already exists"))?;
        Ok(Job::Done(json!({"created":file})))
    }
}
