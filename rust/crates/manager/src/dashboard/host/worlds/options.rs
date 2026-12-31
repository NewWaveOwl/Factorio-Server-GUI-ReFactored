//! The browser sends only overrides. Factorio requires a complete map-settings
//! document, including fields added or changed by the installed game and mods.
use super::*;

#[derive(Default)]
pub(super) struct Options {
    defaults: Value,
    presets: BTreeMap<String, Value>,
}

pub(super) struct Config<'a> {
    pub settings: Vec<u8>,
    pub preset: Option<&'a str>,
    pub rules: Option<Vec<u8>>,
}

// (group, field, minimum, maximum, display multiplier). Only expose fields
// supplied by this installation. Distances and cooldowns use integral units.
const FIELDS: &[(&str, &str, f64, f64, f64)] = &[
    ("enemy_expansion", "min_expansion_distance", 1., 30., 1.),
    ("enemy_expansion", "max_expansion_distance", 1., 30., 1.),
    (
        "enemy_expansion",
        "evolution_group_size_factor",
        0.,
        100.,
        1.,
    ),
    (
        "enemy_expansion",
        "min_expansion_cooldown",
        1.,
        180.,
        1. / 3600.,
    ),
    (
        "enemy_expansion",
        "max_expansion_cooldown",
        1.,
        180.,
        1. / 3600.,
    ),
    ("enemy_evolution", "time_factor", 0., 1000., 10000000.),
    ("enemy_evolution", "destroy_factor", 0., 1000., 100000.),
    ("enemy_evolution", "pollution_factor", 0., 1000., 10000000.),
    (
        "difficulty_settings",
        "technology_price_multiplier",
        1.,
        1000.,
        1.,
    ),
    ("pollution", "ageing", 0., 500., 100.),
    (
        "pollution",
        "enemy_attack_pollution_consumption_modifier",
        1.,
        500.,
        100.,
    ),
    ("pollution", "min_pollution_to_damage_trees", 0., 1000., 1.),
    ("pollution", "pollution_per_tree_damage", 0., 1000., 1.),
    ("pollution", "diffusion_ratio", 0., 25., 100.),
];

fn fields(settings: &Value) -> Value {
    let mut result = json!({});
    for &(group, key, min, max, scale) in FIELDS {
        if let Some(n) = settings[group][key].as_f64() {
            result[group][key] = json!({"value":n*scale,"min":min,"max":max,"scale":scale});
            if let Some(on) = settings[group]["enabled"].as_bool() {
                result[group]["enabled"] = on.into();
            }
        }
    }
    result
}

fn overlay(settings: &mut Value, patch: &Value) {
    for (group, changes) in patch.as_object().into_iter().flatten() {
        for (k, v) in changes.as_object().into_iter().flatten() {
            settings[group][k] = v.clone();
        }
    }
}

const BAD: Error = Error(400, "Invalid map preset or advanced settings");

// Resource colours can be keyed or positional, in unit or byte ranges.
fn color(value: &Value) -> Option<[u8; 3]> {
    let mut channels = [0.; 3];
    for (i, key) in ["r", "g", "b"].iter().enumerate() {
        channels[i] = value.get(i).or_else(|| value.get(*key))?.as_f64()?;
    }
    let scale = if channels.iter().all(|v| *v <= 1.) {
        255.
    } else {
        1.
    };
    Some(channels.map(|v| (v * scale).round() as u8))
}

impl Options {
    pub fn discover(raw: &Value, catalog: &mut Value) -> Self {
        let defaults = raw["map-settings"]["map-settings"].clone();
        catalog["rules"] = fields(&defaults);
        for (name, value) in raw["autoplace-control"].as_object().into_iter().flatten() {
            if let Some(category) = value["category"].as_str() {
                catalog["categories"][name] = category.into();
                catalog["order"][name] = value["order"].clone();
                if category == "resource"
                    && let Some(rgb) = color(&raw["resource"][name]["map_color"])
                {
                    catalog["colors"][name] = json!(rgb);
                }
            }
        }
        let mut presets = BTreeMap::new();
        for (name, preset) in raw["map-gen-presets"]["default"]
            .as_object()
            .into_iter()
            .flatten()
        {
            if !preset.is_object()
                || preset["default"] == true
                || preset["hidden"] == true
                || name.starts_with('-')
                || name.is_empty()
                || name.len() > 200
                || name.chars().any(char::is_control)
            {
                continue;
            }
            let mut settings = defaults.clone();
            overlay(&mut settings, &preset["advanced_settings"]);
            catalog["presets"][name] =
                json!({"rules":fields(&settings),"basic":preset["basic_settings"]});
            presets.insert(name.clone(), preset["advanced_settings"].clone());
        }
        Self { defaults, presets }
    }

    pub fn resolve<'a>(&self, input: &'a Value, draft: &Draft) -> Result<Config<'a>> {
        let preset = match &input["preset"] {
            Value::Null => None,
            Value::String(s) if self.presets.contains_key(s) => Some(s.as_str()),
            _ => return Err(BAD),
        };
        let mut settings = serde_json::to_value(&draft.settings)?;
        // Preserve native preset defaults (including Factorio's symbolic sizes)
        // until the operator explicitly changes an individual setting.
        if preset.is_some() {
            for key in ["width", "height", "starting_area", "peaceful_mode"] {
                if input["custom"][key] != true {
                    settings.as_object_mut().unwrap().remove(key);
                }
            }
        }
        let rules = self.rules(&input["rules"], preset)?;
        Ok(Config {
            settings: serde_json::to_vec(&settings)?,
            preset,
            rules,
        })
    }

    fn rules(&self, edits: &Value, preset: Option<&str>) -> Result<Option<Vec<u8>>> {
        if edits.is_null() || edits.as_object().is_some_and(|o| o.is_empty()) {
            return Ok(None);
        }
        let mut settings = self.defaults.clone();
        if let Some(p) = preset {
            overlay(&mut settings, &self.presets[p]);
        }
        let spec = fields(&settings);
        for (group, patch) in edits.as_object().ok_or(BAD)? {
            for (key, value) in patch.as_object().ok_or(BAD)? {
                let field = &spec[group][key];
                settings[group][key] = if field.is_boolean() {
                    value.as_bool().ok_or(BAD)?.into()
                } else {
                    let n = value.as_f64().ok_or(BAD)?;
                    if !(field["min"].as_f64().ok_or(BAD)?..=field["max"].as_f64().ok_or(BAD)?)
                        .contains(&n)
                        || n.fract() != 0.
                    {
                        return Err(BAD);
                    }
                    let scale = field["scale"].as_f64().ok_or(BAD)?;
                    if scale <= 1. {
                        json!((n / scale).round() as u64)
                    } else {
                        json!(n / scale)
                    }
                };
            }
        }
        let expansion = &settings["enemy_expansion"];
        for (lo, hi) in [
            ("min_expansion_distance", "max_expansion_distance"),
            ("min_expansion_cooldown", "max_expansion_cooldown"),
        ] {
            if let (Some(min), Some(max)) = (expansion[lo].as_f64(), expansion[hi].as_f64())
                && min > max
            {
                return Err(BAD);
            }
        }
        Ok(Some(serde_json::to_vec(&settings)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_preserve_mod_defaults_and_reject_unknown_edits() {
        let raw = json!({
            "map-settings":{"map-settings":{
                "enemy_expansion":{"enabled":true,"min_expansion_cooldown":36000,"max_expansion_cooldown":216000},
                "pollution":{"enabled":true,"diffusion_ratio":0.02,"other":17}
            }},
            "map-gen-presets":{"default":{"other-world":{"advanced_settings":{"pollution":{"enabled":false}}}}}
        });
        let options = Options::discover(&raw, &mut json!({}));
        let changes = json!({"enemy_expansion":{"min_expansion_cooldown":15},"pollution":{"diffusion_ratio":5}});
        let resolved = options
            .rules(&changes, Some("other-world"))
            .unwrap()
            .unwrap();
        let result: Value = serde_json::from_slice(&resolved).unwrap();
        assert_eq!(result["enemy_expansion"]["min_expansion_cooldown"], 54000);
        assert_eq!(
            result["pollution"],
            json!({"enabled":false,"diffusion_ratio":0.05,"other":17})
        );
        for invalid in [
            json!({"pollution":{"other":1}}),
            json!({"pollution":{"enabled":2}}),
            json!({"pollution":{"diffusion_ratio":100}}),
            json!({"enemy_expansion":{"min_expansion_cooldown":61}}),
            json!({"unknown":{"enabled":true}}),
        ] {
            assert!(options.rules(&invalid, None).is_err());
        }
    }
}
