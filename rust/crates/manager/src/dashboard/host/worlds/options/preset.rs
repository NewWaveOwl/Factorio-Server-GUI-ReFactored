use super::*;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Preset {
    pub basic: Value,
    pub advanced: Value,
}

// Factorio MapGenSize aliases in the raw prototype dump. Leave numeric
// values untouched, including fractional sizes supplied by mods.
fn normalize(value: &mut Value) {
    use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};
    let Some(alias) = value.as_str() else { return };
    *value = match alias {
        "none" => 0.,
        "very-low" | "very-small" | "very-poor" => 0.5,
        "low" | "small" | "poor" => FRAC_1_SQRT_2,
        "normal" | "medium" | "regular" => 1.,
        "high" | "big" | "good" => SQRT_2,
        "very-high" | "very-big" | "very-good" => 2.,
        _ => return,
    }
    .into();
}

impl Preset {
    pub fn read(raw: &Value) -> Self {
        let mut basic = raw["basic_settings"].clone();
        if let Some(area) = basic.get_mut("starting_area") {
            normalize(area);
        }
        if let Some(controls) = basic
            .get_mut("autoplace_controls")
            .and_then(Value::as_object_mut)
        {
            for row in controls.values_mut() {
                for key in ["frequency", "size", "richness"] {
                    if let Some(value) = row.get_mut(key) {
                        normalize(value);
                    }
                }
            }
        }
        Self {
            basic,
            advanced: raw["advanced_settings"].clone(),
        }
    }

    // Factorio 2.1 applies --preset after the settings files, overwriting
    // explicit edits. Resolve the files once for both preview and creation.
    pub fn apply(&self, edits: &Value, custom: &Value) -> Result<Value> {
        let mut settings = self.basic.clone();
        if settings.is_null() {
            settings = json!({});
        }
        if !settings.is_object() {
            return Err(BAD);
        }
        settings["seed"] = edits["seed"].clone();
        for key in ["width", "height", "starting_area", "peaceful_mode"] {
            if custom[key] == true {
                settings[key] = edits[key].clone();
            }
        }
        let controls = "autoplace_controls";
        for (name, patch) in edits[controls].as_object().ok_or(BAD)? {
            let rows = &mut settings[controls];
            if !rows.is_null() && !rows.is_object() {
                return Err(BAD);
            }
            let row = &mut rows[name];
            if !row.is_null() && !row.is_object() {
                return Err(BAD);
            }
            for (field, value) in patch.as_object().ok_or(BAD)? {
                row[field] = value.clone();
            }
        }
        Ok(settings)
    }
}
