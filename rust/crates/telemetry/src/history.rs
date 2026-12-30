use super::Frame;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Connection, SqliteConnection};
use std::collections::HashMap;

// Only cumulative counters enter history. No positions, player names or log data.
type Key = (String, String, String, String);
type Counts = Vec<(Key, Counters)>;
type Point = (i64, HashMap<Key, Counters>);

#[derive(Deserialize, Serialize)]
struct Counters {
    made: f64,
    used: f64,
    // Older databases have only [made, used]. Do not infer continuity for
    // already compacted intervals when the reset boundary is unknown.
    #[serde(default)]
    since: Option<i64>,
}

fn decode((tick, data): (i64, String)) -> sqlx::Result<Point> {
    let counts: Counts =
        serde_json::from_str(&data).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    Ok((tick, counts.into_iter().collect()))
}

// Carry each series' first continuous tick forward before dropping any rows.
// A reset or disappearing prototype only breaks that specific series.
fn counters(frame: &Frame, previous: Option<&Point>) -> Counts {
    let mut counts = Vec::new();
    for area in &frame.areas {
        for flow in &area.flows {
            let key = (
                area.force.clone(),
                area.surface.clone(),
                flow.kind.clone(),
                flow.name.clone(),
            );
            let since = previous
                .and_then(|(tick, series)| {
                    let old = series.get(&key)?;
                    (flow.made >= old.made && flow.used >= old.used)
                        .then_some(old.since.unwrap_or(*tick))
                })
                .unwrap_or(frame.stats_tick);
            counts.push((
                key,
                Counters {
                    made: flow.made,
                    used: flow.used,
                    since: Some(since),
                },
            ));
        }
    }
    counts
}

pub struct History(SqliteConnection);

impl History {
    pub async fn open(mut db: SqliteConnection) -> sqlx::Result<Self> {
        sqlx::raw_sql("CREATE TABLE IF NOT EXISTS telemetry_head(
          instance TEXT PRIMARY KEY, generation INTEGER, world TEXT, sequence INTEGER, tick INTEGER, stats INTEGER);
          CREATE TABLE IF NOT EXISTS telemetry_runs(
          instance TEXT PRIMARY KEY, launch TEXT NOT NULL, generation INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS telemetry_points(
          instance TEXT, tick INTEGER, counters TEXT, PRIMARY KEY(instance,tick));")
            .execute(&mut db).await?;
        Ok(Self(db))
    }

    /// Stable across dashboard restarts, strictly newer after a change of M3 lease.
    pub async fn generation(&mut self, id: &str, launch: &str) -> sqlx::Result<i64> {
        let mut tx = self.0.begin().await?;
        let last: Option<(String, i64)> =
            sqlx::query_as("SELECT launch,generation FROM telemetry_runs WHERE instance=?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        let head: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(generation),0) FROM telemetry_head WHERE instance=?",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if let Some((owner, generation)) = &last
            && owner == launch
            && *generation >= head
        {
            tx.commit().await?;
            return Ok(*generation);
        }
        let generation = head
            .max(last.map_or(0, |v| v.1))
            .checked_add(1)
            .ok_or_else(|| sqlx::Error::Protocol("generation exhausted".into()))?;
        sqlx::query("INSERT OR REPLACE INTO telemetry_runs VALUES(?,?,?)")
            .bind(id)
            .bind(launch)
            .bind(generation)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(generation)
    }

    /// Each new launch needs a larger generation. Reject
    /// delayed files even across manager restarts. Never join across a rewind.
    pub async fn ingest(
        &mut self,
        id: &str,
        generation: i64,
        mut frame: Frame,
    ) -> sqlx::Result<Option<Value>> {
        if id.is_empty() || generation <= 0 {
            return Ok(None);
        }
        let mut tx = self.0.begin().await?;
        let head: Option<(i64, String, i64, i64, i64)> = sqlx::query_as(
            "SELECT generation,world,sequence,tick,stats FROM telemetry_head WHERE instance=?",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let mut reset = true;
        let mut new_stats = true;
        if let Some((run, world, seq, tick, stats)) = head {
            if generation < run || (generation == run && frame.sequence <= seq) {
                return Ok(None);
            }
            reset = generation != run || world != frame.world || frame.tick < tick;
            if !reset && (frame.tick == tick || frame.stats_tick < stats) {
                return Ok(None);
            }
            new_stats = reset || frame.stats_tick != stats;
        }
        if reset {
            sqlx::query("DELETE FROM telemetry_points WHERE instance=?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        let stats = frame.stats_tick;
        if new_stats {
            let previous = sqlx::query_as(
                "SELECT tick,counters FROM telemetry_points WHERE instance=? ORDER BY tick DESC LIMIT 1"
            ).bind(id).fetch_optional(&mut *tx).await?.map(decode).transpose()?;
            let counts = counters(&frame, previous.as_ref());
            sqlx::query("INSERT INTO telemetry_points VALUES(?,?,?)")
                .bind(id)
                .bind(stats)
                .bind(serde_json::to_string(&counts).map_err(|e| sqlx::Error::Encode(Box::new(e)))?)
                .execute(&mut *tx)
                .await?;
            // End each recent bucket on its scheduled tick. A travel refresh
            // at 6,720 belongs with 7,200, leaving 6,600 for the minute rollup.
            sqlx::query(
                "DELETE FROM telemetry_points WHERE instance=? AND
                (tick<? OR tick NOT IN (SELECT MAX(tick) FROM telemetry_points WHERE instance=?
                 GROUP BY CASE WHEN tick<? THEN -(tick/3600)-1 ELSE (tick-1)/600 END))",
            )
            .bind(id)
            .bind(stats - 36000)
            .bind(id)
            .bind(stats - 7200)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("INSERT OR REPLACE INTO telemetry_head VALUES(?,?,?,?,?,?)")
            .bind(id)
            .bind(generation)
            .bind(&frame.world)
            .bind(frame.sequence)
            .bind(frame.tick)
            .bind(stats)
            .execute(&mut *tx)
            .await?;
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT tick,counters FROM telemetry_points WHERE instance=? ORDER BY tick",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let points = rows
            .into_iter()
            .map(decode)
            .collect::<sqlx::Result<Vec<_>>>()?;
        for area in &mut frame.areas {
            for flow in &mut area.flows {
                let key = (
                    area.force.clone(),
                    area.surface.clone(),
                    flow.kind.clone(),
                    flow.name.clone(),
                );
                flow.rates = points
                    .windows(2)
                    .map(|w| rate(&w[0], &w[1], &key))
                    .collect();
            }
        }
        let mut result = serde_json::json!(frame);
        result["generation"] = generation.into();
        result["ticks"] = serde_json::json!(points.iter().map(|p| p.0).collect::<Vec<_>>());
        Ok(Some(result))
    }
}

fn rate(old: &Point, new: &Point, key: &Key) -> Option<[f64; 2]> {
    let dt = new.0 - old.0;
    if !(1..=3600).contains(&dt) {
        return None;
    }
    let a = old.1.get(key)?;
    let b = new.1.get(key)?;
    if b.since? > old.0 || b.made < a.made || b.used < a.used {
        return None;
    }
    let factor = 3600.0 / dt as f64;
    Some([(b.made - a.made) * factor, (b.used - a.used) * factor])
}
