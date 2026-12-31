use super::*;
use std::collections::BTreeSet;

pub(super) fn target(rule: &str) -> (&str, bool) {
    let rule = rule.trim();
    let optional = rule.starts_with(['?', '+', '!']) || rule.starts_with("(?)");
    let name = rule
        .strip_prefix("(?)")
        .unwrap_or(rule)
        .trim_start_matches(['?', '+', '~', '!'])
        .split(['<', '>', '='])
        .next()
        .unwrap_or("")
        .trim();
    (name, optional)
}
impl Manifest {
    pub(super) fn select(&mut self, state: &State, v: &str, channel: &str) -> Check<()> {
        let game = state.versions.get(v).ok_or("install this version first")?;
        if !matches!(channel, "stable" | "experimental" | "pinned") {
            return Err(BAD);
        }
        self.version = v.into();
        self.channel = channel.into();
        for (name, pin) in &mut self.mods {
            if let Some(info) = game.bundled.get(name) {
                pin.version = info.version.clone();
            }
        }
        Ok(())
    }
    pub(super) fn validate(&self) -> Check<()> {
        version(&self.version)?;
        if self.mods.len() > 2048
            || !matches!(
                self.channel.as_str(),
                "" | "stable" | "experimental" | "pinned"
            )
        {
            return Err(BAD);
        }
        let mut names = BTreeSet::new();
        for (name, pin) in &self.mods {
            component(name)?;
            version(&pin.version)?;
            if !names.insert(name.to_lowercase()) {
                return Err(BAD);
            }
        }
        Ok(())
    }
    pub(super) fn uses(&self, key: &str) -> bool {
        self.mods
            .iter()
            .any(|(name, pin)| format!("{name}@{}", pin.version) == key)
    }
    pub(super) fn list(&self, mut original: Value, game: &Game) -> Check<Value> {
        let mut entries = Vec::new();
        for (name, pin) in &self.mods {
            let mut entry = original["mods"]
                .as_array()
                .and_then(|list| list.iter().find(|e| e["name"] == *name))
                .cloned()
                .unwrap_or_else(|| json!({"name":name}));
            entry["enabled"] = json!(pin.enabled);
            entry["version"] = json!(pin.version);
            entries.push(entry);
        }
        // Factorio may enable an omitted bundled expansion by default.
        for name in game.bundled.keys().filter(|n| !self.mods.contains_key(*n)) {
            entries.push(json!({"name":name,"enabled":false}));
        }
        original["mods"] = json!(entries);
        Ok(original)
    }
}
impl State {
    pub(super) fn artifact(&self, m: &Manifest, name: &str, pin: &Pin) -> Check<Option<&Asset>> {
        if self
            .versions
            .get(&m.version)
            .ok_or(BAD)?
            .bundled
            .contains_key(name)
        {
            return Ok(None);
        }
        let asset = self.library.get(&format!("{name}@{}", pin.version));
        // Factorio retains disabled selections after a ZIP is removed.
        if pin.enabled && asset.is_none() {
            return Err("missing enabled mod artifact");
        }
        Ok(asset)
    }
    pub(super) fn info(&self, m: &Manifest, name: &str) -> Option<&Info> {
        let pin = m.mods.get(name)?;
        let game = self.versions.get(&m.version)?;
        let info = if let Some(info) = game.bundled.get(name) {
            info
        } else {
            &self.library.get(&format!("{name}@{}", pin.version))?.info
        };
        (info.version == pin.version).then_some(info)
    }
    pub(super) fn issues(&self, m: &Manifest) -> Vec<String> {
        let mut errors = Vec::new();
        if m.validate().is_err() {
            errors.push("invalid manifest".into());
            return errors;
        }
        let Some(game) = self.versions.get(&m.version) else {
            return vec![format!("install Factorio {}", m.version)];
        };
        let active: Map<String> = m
            .mods
            .iter()
            .filter(|(_, p)| p.enabled)
            .map(|(k, p)| (k.clone(), p.version.clone()))
            .collect();
        if active.get("base") != Some(&m.version) {
            errors.push("enable the pinned base game".into());
        }
        let series = m.version.rsplit_once('.').unwrap().0;
        let mut edges = Map::<BTreeSet<String>>::new();
        for (name, pin) in &m.mods {
            if !pin.enabled {
                continue;
            }
            let Some(info) = self.info(m, name) else {
                errors.push(format!("missing {name} {}", pin.version));
                continue;
            };
            if !info.factorio_version.is_empty() && info.factorio_version != series {
                errors.push(format!("{name} targets Factorio {}", info.factorio_version));
            }
            if !game.bundled.contains_key(name) && name == "core" {
                errors.push("core is reserved".into())
            }
            for rule in &info.dependencies {
                let (dep, _) = target(rule);
                if mods::dependency(rule, &active).is_err() {
                    errors.push(if rule.trim_start().starts_with('!') {
                        format!("{name} conflicts with {dep} ({rule})")
                    } else {
                        format!("{name} requires {rule}")
                    });
                }
                if !rule.trim_start().starts_with(['~', '!', '+']) && active.contains_key(dep) {
                    edges
                        .entry(name.clone())
                        .or_default()
                        .insert(dep.to_owned());
                }
            }
        }
        while !edges.is_empty() {
            let count = edges.len();
            let names: BTreeSet<_> = edges.keys().cloned().collect();
            edges.retain(|_, deps| !deps.is_disjoint(&names));
            if edges.len() == count {
                errors.push("dependency cycle".into());
                break;
            }
        }
        errors
    }
    pub(super) fn missing(&self, m: &Manifest) -> Option<String> {
        if m.mods.get("base").is_none_or(|p| !p.enabled) {
            return Some("base".into());
        }
        for (name, pin) in &m.mods {
            if !pin.enabled {
                continue;
            }
            let Some(info) = self.info(m, name) else {
                return Some(name.clone());
            };
            for rule in &info.dependencies {
                let (dep, optional) = target(rule);
                if !optional && m.mods.get(dep).is_none_or(|p| !p.enabled) {
                    return Some(dep.into());
                }
            }
        }
        None
    }
    // Keep explicit enabled pins fixed. Search compatible local versions of
    // missing transitive dependencies, bounded against pathological graphs.
    pub(super) fn resolve(&self, m: &mut Manifest, budget: &mut usize, depth: usize) -> bool {
        if *budget == 0 || depth > 128 {
            return false;
        }
        *budget -= 1;
        let Some(name) = self.missing(m) else {
            return self.issues(m).is_empty();
        };
        if m.mods.get(&name).is_some_and(|p| p.enabled) {
            return false;
        }
        let Some(game) = self.versions.get(&m.version) else {
            return false;
        };
        let mut choices = if let Some(info) = game.bundled.get(&name) {
            vec![info.version.clone()]
        } else {
            self.library
                .values()
                .filter(|a| a.info.name == name)
                .map(|a| a.info.version.clone())
                .collect()
        };
        choices.sort_by_key(|v| mods::version(v).ok());
        let old = m.mods.remove(&name);
        for version in choices.into_iter().rev() {
            m.mods.insert(
                name.clone(),
                Pin {
                    version,
                    enabled: true,
                },
            );
            if self.resolve(m, budget, depth + 1) {
                return true;
            }
        }
        m.mods.remove(&name);
        if let Some(old) = old {
            m.mods.insert(name, old);
        }
        false
    }
    pub(super) fn preview(&self, id: &str) -> Check<Value> {
        let s = self.server(id)?;
        let Some(m) = &s.desired else {
            return Ok(
                json!({"issues":["no manifest — create or reset it first"],"changes":[],"can_apply":false}),
            );
        };
        let mut changes = Vec::new();
        for name in s
            .installed
            .mods
            .keys()
            .chain(m.mods.keys())
            .collect::<BTreeSet<_>>()
        {
            let old = s.installed.mods.get(name);
            let new = m.mods.get(name);
            if old != new {
                changes.push(json!({"name":name,"from":old,"to":new}));
            }
        }
        let issues = self.issues(m);
        Ok(
            json!({"can_apply":issues.is_empty(),"issues":issues,"changes":changes,"settings_changed":s.installed.settings!=m.settings,"version_changed":s.installed.version!=m.version}),
        )
    }
}
