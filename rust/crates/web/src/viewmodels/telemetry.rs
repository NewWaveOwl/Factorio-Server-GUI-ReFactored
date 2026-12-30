//! Geometry and display values for the authenticated, read-only reports.
use serde_json::Value;
use std::fmt::Write;

pub fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}

pub struct Marker {
    pub name: String,
    pub coordinates: String,
    pub position: Option<String>,
}

pub struct Map {
    pub land: String,
    pub water: String,
    pub buildings: [String; 3],
    pub size: usize,
    pub players: Vec<Marker>,
}

impl Map {
    pub fn new(area: &Value, players: &Value) -> Self {
        let chart = &area["chart"];
        let mut land = String::new();
        let mut water = String::new();
        let mut buildings: [String; 3] = Default::default();
        let (cells, size) = match chart["layout"].as_str() {
            Some(grid) => (grid, 136),
            None => (chart["cells"].as_str().unwrap_or_default(), 17),
        };
        // Merge runs so the dense saved map needs only a few SVG paths.
        let mut i = 0;
        let bytes = cells.as_bytes();
        while i < bytes.len() {
            let start = i;
            i += 1;
            while i < bytes.len() && !i.is_multiple_of(size) && bytes[i] == bytes[start] {
                i += 1;
            }
            let target = match bytes[start] {
                b'.' => &mut land,
                b'~' => &mut water,
                b'b' => &mut buildings[0],
                b'm' => &mut buildings[1],
                b'p' => &mut buildings[2],
                _ => continue,
            };
            let _ = write!(
                target,
                "M{} {}h{}v1h-{}Z",
                start % size,
                start / size,
                i - start,
                i - start
            );
        }
        let players = rows(players)
            .iter()
            .filter(|p| p["force"] == area["force"] && p["surface"] == area["surface"])
            .map(|p| {
                let (x, y) = (number(&p["x"]), number(&p["y"]));
                // Samples are tile centres. The grid covers 17 cells of 8 tiles each.
                let percent = |v: f64, origin: &Value| (v - number(origin) + 4.) * 100. / 136.;
                let (left, top) = (percent(x, &chart["x"]), percent(y, &chart["y"]));
                let inside = (0.0..=100.).contains(&left) && (0.0..=100.).contains(&top);
                Marker {
                    name: p["name"].as_str().unwrap_or_default().into(),
                    coordinates: format!("X {x:.1}   Y {y:.1}"),
                    position: inside.then(|| format!("left:{left:.3}%;top:{top:.3}%")),
                }
            })
            .collect();
        Self {
            land,
            water,
            buildings,
            size,
            players,
        }
    }
}

pub struct Series {
    pub values: [String; 2],
    pub paths: [String; 2],
}

impl Series {
    pub fn new(flow: &Value, ticks: &Value) -> Self {
        let peak = Self::peak(flow);
        Self::scaled(flow, ticks, peak)
    }

    pub fn peak(flow: &Value) -> f64 {
        rows(&flow["rates"])
            .iter()
            .flat_map(rows)
            .map(number)
            .fold(f64::EPSILON, f64::max)
    }

    pub fn scaled(flow: &Value, ticks: &Value, peak: f64) -> Self {
        let rates = rows(&flow["rates"]);
        let ticks = rows(ticks);
        let first = ticks.first().map(number).unwrap_or_default();
        let span = (ticks.last().map(number).unwrap_or_default() - first).max(1.);
        let paths = std::array::from_fn(|channel| {
            let mut path = String::new();
            // Each interval is horizontal. Missing counters leave a real gap.
            for (rate, window) in rates.iter().zip(ticks.windows(2)) {
                if let Some(value) = rate[channel].as_f64() {
                    let x = |t: &Value| (number(t) - first) * 120. / span;
                    let y = 29. - value * 26. / peak;
                    let _ = write!(path, "M{:.2} {y:.2}H{:.2}", x(&window[0]), x(&window[1]));
                }
            }
            path
        });
        let values = std::array::from_fn(|channel| {
            rates
                .last()
                .and_then(|r| r[channel].as_f64())
                .map(|v| format!("{v:.1}"))
                .unwrap_or_else(|| "—".into())
        });
        Self { values, paths }
    }
}

pub struct Icons<'a> {
    snapshot: &'a Value,
    matched: bool,
}

impl<'a> Icons<'a> {
    pub fn new(snapshot: &'a Value, data: &Value) -> Self {
        Self {
            snapshot,
            matched: data["mods"].is_object() && data["mods"] == snapshot["server"]["mods"],
        }
    }

    pub fn src(&self, kind: &str, name: &str) -> Option<String> {
        if !self.matched {
            return None;
        }
        let id = self.snapshot["instance"].as_str()?;
        let icon = self.snapshot["icons"][format!("{kind}/{name}")].as_u64()?;
        Some(format!("/api/v1/{id}/icons/{icon}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn icon_ids_are_scoped_to_the_active_mod_versions() {
        let snapshot =
            json!({"instance":"a","server":{"mods":{"example":"1.0"}},"icons":{"item/x":12}});
        let frame = json!({"mods":{"example":"1.0"}});
        assert_eq!(
            Icons::new(&snapshot, &frame).src("item", "x").as_deref(),
            Some("/api/v1/a/icons/12")
        );
        assert!(Icons::new(&snapshot, &frame).src("fluid", "x").is_none());
        assert!(
            Icons::new(&snapshot, &json!({"mods":{"example":"2.0"}}))
                .src("item", "x")
                .is_none()
        );
    }
    #[test]
    fn marker_uses_physical_scope_and_cell_centres() {
        let area =
            json!({"surface":"orbit","force":"crew","chart":{"x":-64,"y":-64,"cells":"~.?"}});
        let players = json!([{"name":"A","surface":"orbit","force":"crew","x":0,"y":0},
            {"name":"B","surface":"ground","force":"crew"},{"name":"C","surface":"orbit","force":"other"}]);
        let map = Map::new(&area, &players);
        assert_eq!(map.players.len(), 1);
        assert_eq!(
            map.players[0].position.as_deref(),
            Some("left:50.000%;top:50.000%")
        );
        assert_eq!(map.water, "M0 0h1v1h-1Z");
    }
    #[test]
    fn missing_rate_is_not_zero() {
        let s = Series::new(&json!({"rates":[[0,3],null]}), &json!([0, 60, 180]));
        assert_eq!(s.values, ["—", "—"]);
        assert_eq!(s.paths[0], "M0.00 29.00H40.00");
    }
}
