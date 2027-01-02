use super::store::*;
use crate::inspect::{Check, files};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Cursor, Read},
    path::Path,
};

#[derive(Serialize, Deserialize)]
pub struct Catalog {
    // Each entry is the intersection of this planet's controls with
    // the installed prototypes. The boolean denotes richness support.
    planets: Table<Table<bool>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub planet: String,
    pub settings: Settings,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub(crate) seed: u32,
    width: u32,
    height: u32,
    starting_area: f64,
    peaceful_mode: bool,
    autoplace_controls: Table<Control>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    #[serde(skip_serializing_if = "Option::is_none")]
    frequency: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    richness: Option<f64>,
}

impl Draft {
    // --map-preview-planet has no equivalent on --create.
    pub(crate) fn creatable(&self) -> bool {
        self.planet == "nauvis"
    }
}

impl Catalog {
    pub(crate) fn read(dir: &Path) -> Check<Self> {
        Self::from_dump(&Self::dump(dir)?)
    }

    pub(crate) fn dump(dir: &Path) -> Check<Value> {
        let file = files::file(dir, "script-output/data-raw-dump.json", MISSING)?;
        if file.metadata().disk()?.len() > 256 * 1024 * 1024 {
            return Err("prototype dump too large");
        }
        serde_json::from_slice(&fs::read(file).disk()?).disk()
    }

    pub(crate) fn from_dump(raw: &Value) -> Check<Self> {
        let mut planets = Table::new();
        for (planet, definition) in raw["planet"]
            .as_object()
            .ok_or("planet catalog unavailable")?
        {
            let Some(controls) = definition["map_gen_settings"]["autoplace_controls"].as_object()
            else {
                continue;
            };
            let mut available = Table::new();
            for name in controls.keys() {
                let proto = &raw["autoplace-control"][name];
                if proto.is_object() && proto["hidden"] != true {
                    available.insert(name.clone(), proto["richness"] == true);
                }
            }
            planets.insert(planet.clone(), available);
        }
        if planets.is_empty() {
            return Err("no supported surfaces");
        }
        Ok(Self { planets })
    }

    pub(crate) fn validate(&self, draft: &Draft, overrides: Option<&Value>) -> Check<()> {
        let controls = self
            .planets
            .get(&draft.planet)
            .ok_or("unsupported planet")?;
        let m = &draft.settings;
        // With a preset, only explicit overrides originate from the operator.
        let edited = |k: &str| overrides.is_none_or(|v| v[k] == true);
        if [("width", m.width), ("height", m.height)]
            .into_iter()
            .any(|(key, n)| edited(key) && n != 0 && !(64..=2_000_000).contains(&n))
            || (edited("starting_area") && !(1.0 / 6.0..=6.0).contains(&m.starting_area))
        {
            return Err("invalid size or starting area");
        }
        for (name, c) in &m.autoplace_controls {
            let richness = controls.get(name).ok_or("unsupported planet control")?;
            let values = [c.frequency, c.size, c.richness];
            if (!richness && c.richness.is_some())
                || values.iter().all(Option::is_none)
                || values.iter().flatten().any(|n| !(0.0..=6.0).contains(n))
            {
                return Err("unsupported control value");
            }
        }
        Ok(())
    }
}

pub(crate) fn image(dir: &Path) -> Check<Vec<u8>> {
    preview_image(dir, "preview.png")
}

pub(crate) fn preview_image(dir: &Path, name: &str) -> Check<Vec<u8>> {
    let file = files::file(dir, name, MISSING)?;
    // A warm renderer may still be writing. Publish exactly the bytes
    // decoded here, never a second read of a changing path.
    let mut bytes = Vec::new();
    File::open(file)
        .disk()?
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .disk()?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("preview too large");
    }
    let mut png = png::Decoder::new(Cursor::new(&bytes)).read_info().disk()?;
    if png.info().size() != (512, 512) {
        return Err("unexpected preview dimensions");
    }
    png.next_frame(&mut vec![0; 512 * 512 * 8]).disk()?;
    png.finish().disk()?;
    Ok(bytes)
}

impl Lab {
    pub fn discover(&mut self, s: &str) -> Check<Value> {
        if !self.trust {
            return Err("game execution requires --trust-game");
        }
        let server = self.edit(s)?;
        server.catalog = None;
        server.preview = None;
        self.commit()?;
        let catalog = self.job(s, |instance, dir| {
            instance
                .dump_prototypes()
                .map_err(|_| "prototype discovery failed")?;
            Catalog::read(dir)
        })?;
        self.edit(s)?.catalog = Some(catalog);
        self.commit()?;
        Ok(json!(self.server(s)?.catalog))
    }

    pub fn map(
        &mut self,
        s: &str,
        name: &str,
        draft: Draft,
        confirmation: Option<String>,
    ) -> Check<Value> {
        self.available(s, name)?;
        let server = self.server(s)?;
        let catalog = server.catalog.as_ref().ok_or("discover controls first")?;
        catalog.validate(&draft, None)?;
        let token = digest(&(
            s,
            name,
            &draft,
            catalog,
            &server.config,
            server.cap_mib,
            &server.settings,
        ))?;
        let data = serde_json::to_vec(&draft.settings).disk()?;
        if let Some(receipt) = confirmation {
            if receipt != token || server.preview.as_ref() != Some(&token) {
                return Err("preview out of date");
            }
            // Factorio's --map-preview-planet has no matching --create flag.
            // A non-starting planet must never silently create the default map.
            if !draft.creatable() {
                return Err("this planet is preview only");
            }
            let vault = self.vault()?;
            let generated = self.job(s, |instance, _| {
                instance
                    .generate_map(Some(&data), None)
                    .map_err(|_| "world generation failed")?;
                stage(&instance.world(), &vault, None)
            })?;
            let path = generated.path(&vault)?;
            self.edit(s)?.preview = None;
            let result = self.insert(s, name, &path, Some(&generated.sha256));
            fs::remove_file(path).disk()?;
            result?;
            return Ok(json!({"created":name}));
        }
        self.edit(s)?.preview = None;
        self.commit()?;
        let bytes = self.job(s, |instance, dir| {
            instance
                .generate_map(Some(&data), Some(&draft.planet))
                .map_err(|_| "preview failed")?;
            image(dir)
        })?;
        let file = format!("{}.png", id()?);
        let dir = files::directory(&self.root, "exports")?;
        let temp = tempfile::NamedTempFile::new_in(&dir).disk()?;
        std::io::Write::write_all(&mut temp.as_file(), &bytes).disk()?;
        temp.as_file().sync_all().disk()?;
        temp.persist_noclobber(dir.join(&file)).disk()?;
        self.edit(s)?.preview = Some(token.clone());
        self.commit()?;
        Ok(json!({"preview":token,"image":file,"creation_supported":draft.creatable()}))
    }
}
