use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;

// helpers.table_to_json serializes an empty Lua array as an empty object.
fn list<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum List<T> {
        Items(Vec<T>),
        Empty(Empty),
    }
    match List::deserialize(d)? {
        List::Items(values) => Ok(values),
        List::Empty(_) => Ok(Vec::new()),
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    schema: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mods: Option<std::collections::BTreeMap<String, String>>,
    pub(crate) world: String,
    pub(crate) tick: i64,
    pub(crate) sequence: i64,
    pub(crate) stats_tick: i64,
    #[serde(deserialize_with = "list")]
    players: Vec<Player>,
    research: Vec<Research>,
    pub(crate) areas: Vec<Area>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Player {
    name: String,
    force: String,
    surface: String,
    x: f64,
    y: f64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Research {
    force: String,
    current: Option<String>,
    level: Option<u32>,
    progress: Option<f64>,
    #[serde(deserialize_with = "list")]
    queue: Vec<String>,
    #[serde(deserialize_with = "list")]
    packs: Vec<Pack>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pack {
    name: String,
    amount: f64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Area {
    pub force: String,
    pub surface: String,
    chart: Chart,
    #[serde(deserialize_with = "list")]
    pub flows: Vec<Flow>,
    #[serde(
        default,
        deserialize_with = "measurement",
        skip_serializing_if = "Option::is_none"
    )]
    stock: Option<Vec<Stock>>,
    #[serde(
        default,
        deserialize_with = "measurement",
        skip_serializing_if = "Option::is_none"
    )]
    deposits: Option<Vec<Deposit>>,
}

fn measurement<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<T>>, D::Error> {
    list(d).map(Some)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stock {
    name: String,
    quality: String,
    count: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Deposit {
    name: String,
    count: u64,
}

impl Area {
    fn valid_resources(&self, rows: &mut usize) -> bool {
        let mut items = HashSet::new();
        let mut resources = HashSet::new();
        for row in self.stock.as_deref().unwrap_or_default() {
            *rows += 1;
            if !label(&row.name)
                || !label(&row.quality)
                || row.count > 9_007_199_254_740_991
                || !items.insert((&row.name, &row.quality))
            {
                return false;
            }
        }
        for row in self.deposits.as_deref().unwrap_or_default() {
            *rows += 1;
            if !label(&row.name)
                || row.count > 9_007_199_254_740_991
                || !resources.insert(&row.name)
            {
                return false;
            }
        }
        *rows <= 512
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Chart {
    x: i32,
    y: i32,
    cells: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Flow {
    pub name: String,
    pub kind: String,
    pub made: f64,
    pub used: f64,
    #[serde(skip_deserializing)]
    pub rates: Vec<Option<[f64; 2]>>,
}

fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 200 && !s.chars().any(char::is_control)
}

impl Research {
    fn valid(&self) -> bool {
        let active = match (&self.current, self.level, self.progress) {
            (Some(name), Some(level), Some(progress)) => {
                label(name) && level > 0 && (0.0..=1.0).contains(&progress)
            }
            (None, None, None) => self.packs.is_empty(),
            _ => false,
        };
        active
            && label(&self.force)
            && self.queue.len() <= 256
            && self.queue.iter().all(|s| label(s))
            && self.packs.len() <= 128
            && self.packs.iter().all(|p| label(&p.name) && p.amount > 0.0)
    }
}

impl Frame {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > super::MAX_BYTES || !bytes.ends_with(b"\n") {
            return None;
        }
        let frame: Self = serde_json::from_slice(bytes).ok()?;
        frame.valid(false).then_some(frame)
    }

    /// A newly generated save may still be at tick zero. Saved reports never
    /// carry player identities, positions, online counts or live rates.
    pub fn saved(bytes: &[u8]) -> Option<serde_json::Value> {
        if bytes.len() > super::MAX_BYTES || !bytes.ends_with(b"\n") {
            return None;
        }
        let mut frame: Self = serde_json::from_slice(bytes).ok()?;
        if !frame.valid(true) || frame.stats_tick != frame.tick {
            return None;
        }
        frame.players.clear();
        if let Some(mods) = &mut frame.mods {
            mods.remove("fsm-save-reader");
        }
        let mut report = serde_json::to_value(frame).ok()?;
        report.as_object_mut()?.remove("players");
        Some(report)
    }

    fn valid(&self, saved: bool) -> bool {
        if self.schema != 1
            || self
                .mods
                .as_ref()
                .is_some_and(|m| m.len() > 512 || !m.iter().all(|(k, v)| label(k) && label(v)))
            || !label(&self.world)
            || !(0..=9_007_199_254_740_991).contains(&self.tick)
            || self.sequence <= 0
            || self.stats_tick < i64::from(!saved)
            || !(0..600).contains(&(self.tick - self.stats_tick))
            || self.players.len() > 256
            || !(1..=32).contains(&self.areas.len())
            || self.research.len() > 32
        {
            return false;
        }
        let mut forces = HashSet::new();
        if !self
            .research
            .iter()
            .all(|r| r.valid() && forces.insert(&r.force))
        {
            return false;
        }
        let mut scopes = HashSet::new();
        let mut count = 0;
        let mut measured = 0;
        let mut surfaces = HashSet::new();
        for area in &self.areas {
            let mut flows = HashSet::new();
            count += area.flows.len();
            if count > 1024
                || !area.valid_resources(&mut measured)
                || (area.deposits.is_some() && !surfaces.insert(&area.surface))
                || !forces.contains(&area.force)
                || !label(&area.surface)
                || !scopes.insert((&area.force, &area.surface))
                || area.chart.cells.len() != 289
                || area.chart.layout.as_ref().is_some_and(|s| {
                    !saved || s.len() != 136 * 136 || !s.bytes().all(|b| b"?.~bmp".contains(&b))
                })
                || !area
                    .chart
                    .cells
                    .bytes()
                    .all(|b| matches!(b, b'?' | b'.' | b'~'))
                || !area.flows.iter().all(|f| {
                    label(&f.name)
                        && matches!(f.kind.as_str(), "item" | "fluid")
                        && flows.insert((&f.kind, &f.name))
                        && [f.made, f.used].iter().all(|n| (0.0..=1.85e19).contains(n))
                })
            {
                return false;
            }
        }
        let mut names = HashSet::new();
        self.players.iter().all(|p| {
            label(&p.name)
                && names.insert(&p.name)
                && scopes.contains(&(&p.force, &p.surface))
                && p.x.abs() <= 1.1e6
                && p.y.abs() <= 1.1e6
        })
    }
}
