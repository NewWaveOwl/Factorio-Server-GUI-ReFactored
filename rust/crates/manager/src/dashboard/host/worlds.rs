//! Administrator jobs accept names and settings only. All paths are resolved here.
use super::*;
use crate::{
    dashboard::catalog,
    worlds::map::{self, Catalog, Draft},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::time::Instant;

mod options;
mod regenerate;

fn declarations(run: &Path) -> Result<Value> {
    let file = "script-output/mod-settings-dump.json";
    if files::resolve(run, file)?.is_none() {
        return Ok(json!({}));
    }
    Ok(files::json(run, file, INVALID)?)
}

struct Preview {
    token: String,
    binding: Value,
    name: Option<String>,
    issued: Instant,
    converted: Option<(tempfile::NamedTempFile, String)>,
}

#[derive(Default)]
pub(super) struct Generator {
    scenarios: Vec<Value>,
    declarations: Value,
    catalog: Option<(Catalog, bool, Value)>,
    options: options::Options,
    preview: Option<Preview>,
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

pub(super) fn game_data(install: &Path) -> Result<String> {
    let bin = Tree::read(&files::directory(install, "bin")?)?.key();
    let data = Tree::read(&files::directory(install, "data")?)?.key();
    Ok(format!("{bin}:{data}"))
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
        self.project_mods(server);
        if let Some(name) = &self.game_name {
            server["name"] = json!(name);
        }
        server["import_selection"] = server["selected"].take();
        server["selected"] = selected.into();
        // The rehearsal bind and HTTP listener are never game destinations.
        if self.activated {
            server["join_address"] = self.address.clone().into();
        }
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
            snapshot["worlds"] = json!({"choices":names,"primary":self.primary,"expansion_unavailable":self.expansion.unavailable(),"address":self.address,"next_port":self.next_port()});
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
            if data.get("pack").is_some() || data["vanilla"] == true || data["new_server"] == true {
                return Err(Error::DENIED);
            }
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
        let version = receipt["version"].as_str().ok_or(Error::invalid(INVALID))?;
        let install = self.job_install(data)?;
        let (mods, mut key) = self.job_mods(data, &install, tmp.path(), &receipt)?;
        let mut generator = self.generator.lock().unwrap();
        let memory = receipt["memory"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Error::invalid(INVALID))?;
        if !data["startup"].is_null() {
            if !server || !data["pack"].is_object() || vanilla {
                return Err(Error::DENIED);
            }
            let declared = if op == "discover" {
                let check = tmp.path().join("check");
                Instance::create(&install, &mods, &check, memory)?.dump_prototypes()?;
                declarations(&check)?
            } else {
                generator.declarations.clone()
            };
            if op == "discover" && data["review_startup"] == true {
                let rejected =
                    crate::workshop::settings::incompatible_startup(&declared, &data["startup"])?;
                if !rejected.is_empty() {
                    *generator = Generator::default();
                    return Ok(Job::Done(json!({"incompatible_startup":rejected})));
                }
            }
            crate::workshop::settings::startup(&mods, version, &declared, &data["startup"])?;
            key = Tree::read(&mods)?.key();
        }
        let fingerprint = Fingerprint {
            data: game_data(&install)?,
            mods: key,
        };
        let generation = json!([
            receipt["inputs"],
            fingerprint,
            data["pack"],
            data["startup"]
        ]);
        let run = tmp.path().join("run");
        let engine = fingerprint.instance(&install, &mods, &run, memory)?;
        if Tree::read(&files::directory(&run, "mods")?)?.key() != fingerprint.mods {
            return Err(MOD_CONFLICT);
        }
        if op == "regenerate" {
            if server {
                return Err(Error::DENIED);
            }
            let reader_dir = tmp.path().join("reader");
            let reader = fingerprint.instance(&install, &mods, &reader_dir, memory)?;
            let (file, seed) =
                regenerate::create(self, data, version, &reader, &reader_dir, &engine)?;
            if inputs(&self.root)? != receipt["inputs"] || game_data(&install)? != fingerprint.data
            {
                return Err(Error(409, "Game inputs changed during generation"));
            }
            self.publish_world(&engine, &file)?;
            return Ok(Job::Done(json!({"created":file,"seed":seed})));
        }
        if op == "discover" {
            *generator = Generator::default();
            engine
                .dump_prototypes()
                .map_err(|_| Error::invalid("Discovery failed"))?;
            let raw = Catalog::dump(&run)?;
            let catalog = Catalog::from_dump(&raw)?;
            let mut result = json!({"catalog":catalog});
            if server {
                generator.describe(&install, &mods, version, &run, &mut result)?;
            }
            generator.options = options::Options::discover(&raw, &mut result["catalog"]);
            generator.catalog = Some((catalog, vanilla, generation));
            return Ok(Job::Done(result));
        }
        let draft: Draft = serde_json::from_value(data["draft"].clone())?;
        // Terrain can be preloaded before the operator names the world.
        // Named previews keep their original, stricter confirmation contract.
        let name = match data.get("name") {
            None if matches!(op, "preview" | "export") => None,
            Some(Value::String(s)) if valid_name(s) => Some(s.as_str()),
            _ => return Err(Error::invalid("Invalid name")),
        };
        let (catalog, base, identity) = generator
            .catalog
            .as_ref()
            .ok_or(Error(409, "Discover settings first"))?;
        if *base != vanilla || *identity != generation {
            *generator = Generator::default();
            return Err(Error(409, "Game inputs changed. Discover settings again"));
        }
        catalog.validate(&draft, data["preset"].as_str().map(|_| &data["custom"]))?;
        let file = format!("Map-{}.zip", name.unwrap_or_default());
        if name.is_some()
            && !server
            && files::resolve(&self.root, &format!("game/saves/{file}"))?.is_some()
        {
            return Err(Error(409, "World already exists"));
        }
        let config = generator.options.resolve(data, &draft)?;
        let scenario = data["scenario"].as_str().filter(|s| !s.is_empty());
        let code = data["exchange"].as_str().filter(|s| !s.is_empty());
        if let Some(id) = scenario
            && (!server
                || code.is_some()
                || !generator
                    .scenarios
                    .iter()
                    .any(|item| item["id"] == id && item["multiplayer"] == true))
        {
            return Err(Error::invalid("Unavailable multiplayer scenario"));
        }
        if let Some(code) = code {
            exchange::validate(code)?
        }
        let binding = json!([
            data["session_id"],
            server,
            vanilla,
            draft,
            generation,
            data["preset"],
            data["rules"],
            data["custom"],
            scenario,
            code
        ]);
        if op == "preview" {
            generator.preview = None;
            let image = render(&engine, &run, scenario, code, &draft, &config)?;
            if game_data(&install)? != fingerprint.data {
                *generator = Generator::default();
                return Err(Error(409, "Game data changed during preview"));
            }
            let token = crypto::token();
            let converted = scenario
                .map(|_| retain_scenario(&engine, &self.root))
                .transpose()?;
            generator.preview = Some(Preview {
                token: token.clone(),
                binding,
                name: name.map(str::to_owned),
                issued: Instant::now(),
                converted,
            });
            return Ok(Job::Done(
                json!({"preview":token,"image":image,"scenario":scenario,"creatable":draft.creatable()}),
            ));
        }
        if !matches!(op, "create" | "export") || !draft.creatable() {
            return Err(Error::invalid("Planet is preview only"));
        }
        if !generator.preview.as_ref().is_some_and(|p| {
            data["preview"] == p.token
                && p.binding == binding
                && p.name.as_deref().is_none_or(|n| Some(n) == name)
                && p.issued.elapsed() < Duration::from_secs(900)
        }) {
            return Err(Error(409, "Preview is stale"));
        }
        if op == "export" {
            if scenario.is_some() || code.is_some() {
                return Err(Error::invalid(INVALID));
            }
            engine.generate_configured(Some(&config.settings), None, config.rules.as_deref())?;
            return exchange::export(&engine, &run, version).map(Job::Done);
        }
        let provision = server.then(|| self.provision(data)).transpose()?;
        let converted = generator.preview.take().and_then(|p| p.converted);
        drop(generator);
        if let Some((file, hash)) = converted {
            fs::copy(file.path(), engine.world())?;
            if digest(&engine.world())? != hash {
                return Err(Error(409, "Scenario changed since preview"));
            }
            save_archive::validate_publication(&engine.world())
                .map_err(|_| Error::invalid(INVALID))?;
        } else if let Some(code) = code {
            engine.generate_exchange(code, None)?
        } else {
            engine
                .generate_configured(Some(&config.settings), None, config.rules.as_deref())
                .map_err(|_| Error::invalid("World creation failed"))?;
        }
        if inputs(&self.root)? != receipt["inputs"] {
            return Err(Error(409, "Game inputs changed during generation"));
        }
        if game_data(&install)? != fingerprint.data {
            return Err(Error(409, "Game data changed during generation"));
        }
        if let Some(settings) = provision {
            return self.create_child(
                settings,
                &receipt,
                &install,
                &mods,
                &engine.world(),
                &fingerprint,
            );
        }
        self.publish_world(&engine, &file)?;
        Ok(Job::Done(json!({"created":file})))
    }

    fn publish_world(&self, engine: &Instance, file: &str) -> Result<()> {
        let dir = files::directory(&self.root, "game/saves")?;
        let mut stage = tempfile::NamedTempFile::new_in(&dir)?;
        std::io::copy(&mut fs::File::open(engine.world())?, stage.as_file_mut())?;
        stage.as_file().sync_all()?;
        if digest(stage.path())? != digest(&engine.world())? {
            return Err(Error::invalid(INVALID));
        }
        stage
            .persist_noclobber(dir.join(file))
            .map_err(|_| Error(409, "World already exists"))?;
        Ok(())
    }
}

impl Generator {
    fn describe(
        &mut self,
        install: &Path,
        mods: &Path,
        version: &str,
        run: &Path,
        result: &mut Value,
    ) -> Result<()> {
        self.scenarios = scenarios::discover(install, mods, version)?;
        result["catalog"]["scenarios"] = json!(self.scenarios);
        self.declarations = declarations(run)?;
        if self.declarations.as_object().is_some_and(|m| !m.is_empty()) {
            result["catalog"]["startup"] = crate::workshop::settings::startup(
                mods,
                version,
                &self.declarations,
                &Value::Null,
            )?;
        }

        Ok(())
    }
}

fn render(
    engine: &Instance,
    run: &Path,
    scenario: Option<&str>,
    code: Option<&str>,
    draft: &Draft,
    config: &options::Config,
) -> Result<Value> {
    Ok(if let Some(id) = scenario {
        engine
            .convert_scenario(id)
            .map_err(|_| Error::invalid("Scenario conversion failed"))?;
        Value::Null
    } else {
        if let Some(code) = code {
            engine
                .generate_exchange(code, Some(&draft.planet))
                .map_err(|_| Error::invalid("Invalid exchange string"))?;
        } else {
            engine
                .generate_configured(
                    Some(&config.settings),
                    Some(&draft.planet),
                    config.rules.as_deref(),
                )
                .map_err(|_| Error::invalid("Preview failed"))?;
        }
        let png = map::image(run)?;
        json!(format!("data:image/png;base64,{}", STANDARD.encode(png)))
    })
}

fn retain_scenario(engine: &Instance, root: &Path) -> Result<(tempfile::NamedTempFile, String)> {
    // Retain only the exact verified scenario save, never its temporary installation or mods.

    let mut file = tempfile::NamedTempFile::new_in(root)?;
    std::io::copy(&mut fs::File::open(engine.world())?, file.as_file_mut())?;
    let hash = digest(&engine.world())?;
    if digest(file.path())? != hash {
        return Err(Error::invalid(INVALID));
    }
    Ok((file, hash))
}
