//! Locate values in Factorio's binary property tree. Splice only the selected
//! scalar, retaining unknown entries, flags, key order and numeric encodings.
use super::*;
use std::ops::Range;
const INVALID: &str = "unsupported settings data or undeclared value";
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    budget: usize,
}
struct Item {
    range: Range<usize>,
    value: Value,
    children: Map<Item>,
}
impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Check<&[u8]> {
        let start = self.pos;
        self.pos = self.pos.checked_add(n).ok_or(INVALID)?;
        self.data.get(start..self.pos).ok_or(INVALID)
    }
    fn num(&mut self) -> Check<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }
    fn text(&mut self) -> Check<String> {
        if self.take(1)?[0] != 0 {
            return Ok(String::new());
        }
        let n = self.take(1)?[0];
        let n = if n == 255 { self.num()? } else { n.into() };
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| INVALID)
    }
    fn node(&mut self, depth: usize) -> Check<Item> {
        if depth > 32 || self.budget == 0 {
            return Err(INVALID);
        }
        self.budget -= 1;
        let start = self.pos;
        let kind = self.take(2)?[0];
        let mut children = Map::new();
        let value = match kind {
            0 => Value::Null,
            1 => json!(self.take(1)?[0] != 0),
            2 => json!(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            3 => json!(self.text()?),
            4 | 5 => {
                for _ in 0..self.num()? {
                    let key = self.text()?;
                    let child = self.node(depth + 1)?;
                    if kind == 5 && children.insert(key, child).is_some() {
                        return Err(INVALID);
                    }
                }
                Value::Null
            }
            6 => json!(i64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            7 => json!(u64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            _ => return Err(INVALID),
        };
        Ok(Item {
            range: start..self.pos,
            value,
            children,
        })
    }
}
fn parse(bytes: &[u8]) -> Check<Item> {
    if bytes.len() < 9 || bytes[8] != 0 || bytes[0..2] != [2, 0] {
        return Err(INVALID);
    }
    let mut cursor = Cursor {
        data: bytes,
        pos: 9,
        budget: 100_000,
    };
    let tree = cursor.node(0)?;
    if cursor.pos != bytes.len() || bytes[9] != 5 {
        return Err(INVALID);
    }
    for scope in ["startup", "runtime-global", "runtime-per-user"] {
        if tree
            .children
            .get(scope)
            .is_none_or(|item| bytes[item.range.start] != 5)
        {
            return Err(INVALID);
        }
    }
    Ok(tree)
}
fn text(s: &str) -> Vec<u8> {
    let mut result = vec![0, s.len().min(255) as u8];
    if s.len() >= 255 {
        result.extend((s.len() as u32).to_le_bytes());
    }
    result.extend(s.as_bytes());
    result
}
fn encode(decl: &Value, v: &Value) -> Check<Vec<u8>> {
    if decl["allowed_values"]
        .as_array()
        .is_some_and(|items| !items.contains(v))
    {
        return Err(INVALID);
    }
    let mut result = Vec::new();
    match decl["type"].as_str() {
        Some("bool-setting") => result.extend([1, 0, v.as_bool().ok_or(INVALID)? as u8]),
        Some("string-setting") => {
            let s = v.as_str().ok_or(INVALID)?;
            if s.len() > 16384 || s.is_empty() && decl["allow_blank"] != true {
                return Err(INVALID);
            }
            result.extend([3, 0]);
            result.extend(text(s));
        }
        Some("int-setting" | "double-setting") => {
            let n = v.as_f64().ok_or(INVALID)?;
            if decl["minimum_value"].as_f64().is_some_and(|min| n < min)
                || decl["maximum_value"].as_f64().is_some_and(|max| n > max)
            {
                return Err(INVALID);
            }
            if decl["type"] == "int-setting" {
                let integer = v.as_i64().ok_or(INVALID)?;
                result.extend([6, 0]);
                result.extend(integer.to_le_bytes());
            } else {
                result.extend([2, 0]);
                result.extend(n.to_le_bytes());
            }
        }
        _ => return Err(INVALID),
    }
    Ok(result)
}
fn empty(v: &str) -> Check<Vec<u8>> {
    let mut bytes = Vec::new();
    for n in mods::version(v)? {
        bytes.extend(u16::try_from(n).map_err(|_| INVALID)?.to_le_bytes());
    }
    bytes.extend([0, 0, 0, 5, 0, 3, 0, 0, 0]);
    for scope in ["startup", "runtime-global", "runtime-per-user"] {
        bytes.extend(text(scope));
        bytes.extend([5, 0, 0, 0, 0, 0]);
    }
    Ok(bytes)
}
impl Workshop {
    pub(super) fn settings_blob(&self, file: &Path) -> Check<String> {
        if file.metadata().map_err(|_| IO)?.len() > 8 << 20 {
            return Err(INVALID);
        }
        parse(&fs::read(file).map_err(|_| IO)?)?;
        self.store(file)
    }
    pub(super) fn settings(
        &self,
        s: &Instance,
        m: &mut Manifest,
        edit: Option<(&str, &str, &Value)>,
    ) -> Check<Value> {
        if s.installed.version != m.version || s.installed.mods != m.mods {
            return Err("apply mod changes before editing settings");
        }
        let catalog = s
            .catalog
            .as_ref()
            .ok_or("apply once to discover settings")?;
        let tx = catalog["transaction"].as_str().ok_or(INVALID)?;
        let slot = catalog["configuration"]["slot"].as_str().ok_or(INVALID)?;
        let dir = files::directory(&self.root, &format!("catalogs/{tx}/{slot}"))?;
        let current: Value = files::json(&dir, "current.json", INVALID)?;
        if current["configuration"] != catalog["configuration"] || current["state"] != "ready" {
            return Err(INVALID);
        }
        let file = format!(
            "{}/mod-settings-dump.json",
            current["directory"].as_str().ok_or(INVALID)?
        );
        let declarations: Value = files::json(&dir, &file, "no settings declared by this game")?;
        let mut bytes = if let Some(key) = &m.settings {
            fs::read(self.blob(key)?).map_err(|_| IO)?
        } else {
            empty(&m.version)?
        };
        let result = properties(&mut bytes, &declarations, edit)?;
        if edit.is_some() {
            let tmp = tempfile::NamedTempFile::new_in(&self.root).map_err(|_| IO)?;
            fs::write(tmp.path(), bytes).map_err(|_| IO)?;
            m.settings = Some(self.settings_blob(tmp.path())?);
        }
        Ok(result)
    }
}

fn properties(
    bytes: &mut Vec<u8>,
    declarations: &Value,
    edit: Option<(&str, &str, &Value)>,
) -> Check<Value> {
    let tree = parse(bytes)?;
    let mut rows = Vec::new();
    for group in declarations.as_object().ok_or(INVALID)?.values() {
        for (key, decl) in group.as_object().ok_or(INVALID)? {
            let scope = decl["setting_type"].as_str().ok_or(INVALID)?;
            let Some(section) = tree.children.get(scope) else {
                continue;
            };
            let item = section
                .children
                .get(key)
                .and_then(|row| row.children.get("value"));
            if let Some((target, name, value)) = edit
                && name == key
                && scope == target
            {
                let mut encoded = encode(decl, value)?;
                if let Some(item) = item {
                    encoded[1] = bytes[item.range.start + 1];
                    bytes.splice(item.range.clone(), encoded);
                } else {
                    let mut new = text(key);
                    new.extend([5, 0, 1, 0, 0, 0]);
                    new.extend(text("value"));
                    new.extend(encoded);
                    let pos = section.range.start + 2;
                    bytes[pos..pos + 4]
                        .copy_from_slice(&(section.children.len() as u32 + 1).to_le_bytes());
                    bytes.splice(section.range.end..section.range.end, new);
                }
                return Ok(json!({"restart":scope=="startup"}));
            }
            rows.push(json!({"declaration":decl,"value":item.map(|i|&i.value).unwrap_or(&decl["default_value"])}));
        }
    }
    if edit.is_some() {
        return Err(INVALID);
    }
    Ok(json!(rows))
}

#[cfg(feature = "dashboard")]
pub(crate) fn incompatible_startup(declarations: &Value, edits: &Value) -> Check<Vec<String>> {
    let changes = edits
        .as_object()
        .filter(|v| v.len() <= 128)
        .ok_or(INVALID)?;
    let mut remaining = changes.keys().collect::<std::collections::BTreeSet<_>>();
    for group in declarations.as_object().ok_or(INVALID)?.values() {
        for (name, decl) in group.as_object().ok_or(INVALID)? {
            if decl["setting_type"] == "startup"
                && let Some(value) = changes.get(name)
                && encode(decl, value).is_ok()
            {
                remaining.remove(name);
            }
        }
    }
    Ok(remaining.into_iter().cloned().collect())
}

#[cfg(feature = "dashboard")]
pub(crate) fn startup(
    dir: &Path,
    version: &str,
    declarations: &Value,
    edits: &Value,
) -> Check<Value> {
    let mut bytes = match files::resolve(dir, "mod-settings.dat")? {
        Some(file) if file.metadata().map_err(|_| IO)?.len() <= 8 << 20 => {
            fs::read(file).map_err(|_| IO)?
        }
        Some(_) => return Err(INVALID),
        None => empty(version)?,
    };
    if !edits.is_null() {
        let changes = edits
            .as_object()
            .filter(|v| v.len() <= 128)
            .ok_or(INVALID)?;
        for (name, v) in changes {
            properties(&mut bytes, declarations, Some(("startup", name, v)))?;
        }
        if !changes.is_empty() {
            parse(&bytes)?;
            fs::write(dir.join("mod-settings.dat"), &bytes).map_err(|_| IO)?;
        }
    }
    let mut rows = properties(&mut bytes, declarations, None)?;
    rows.as_array_mut()
        .ok_or(INVALID)?
        .retain(|row| row["declaration"]["setting_type"] == "startup");
    Ok(rows)
}
