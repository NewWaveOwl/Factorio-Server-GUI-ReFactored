use super::Frame;
use serde_json::Value;
use sqlx::{Connection, SqliteConnection};
use std::collections::HashMap;

// Only cumulative counters enter history. No positions, player names or log data.
type Key = (String, String, String, String);
type Counts = Vec<(Key, [f64; 2])>;
type Point = (i64, HashMap<Key, [f64; 2]>);

pub struct History(SqliteConnection);

impl History {
    pub async fn open(mut db: SqliteConnection) -> sqlx::Result<Self> {
        sqlx::raw_sql("CREATE TABLE IF NOT EXISTS telemetry_head(
          instance TEXT PRIMARY KEY, generation INTEGER, world TEXT, sequence INTEGER, tick INTEGER, stats INTEGER);
          CREATE TABLE IF NOT EXISTS telemetry_points(
          instance TEXT, tick INTEGER, counters TEXT, PRIMARY KEY(instance,tick));")
            .execute(&mut db).await?;
        Ok(Self(db))
    }

    /// Each new launch needs a larger operator-issued generation. Reject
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
            let counts: Counts = frame
                .areas
                .iter()
                .flat_map(|a| {
                    a.flows.iter().map(move |f| {
                        (
                            (
                                a.force.clone(),
                                a.surface.clone(),
                                f.kind.clone(),
                                f.name.clone(),
                            ),
                            [f.made, f.used],
                        )
                    })
                })
                .collect();
            sqlx::query("INSERT INTO telemetry_points VALUES(?,?,?)")
                .bind(id)
                .bind(stats)
                .bind(serde_json::to_string(&counts).map_err(|e| sqlx::Error::Encode(Box::new(e)))?)
                .execute(&mut *tx)
                .await?;
            // Keep the last cumulative reading per 10 game seconds for two
            // minutes, then per minute up to ten minutes. Deltas still sum.
            sqlx::query(
                "DELETE FROM telemetry_points WHERE instance=? AND
                (tick<? OR tick NOT IN (SELECT MAX(tick) FROM telemetry_points WHERE instance=?
                 GROUP BY CASE WHEN tick<? THEN -(tick/3600)-1 ELSE tick/600 END))",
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
        let mut points: Vec<Point> = Vec::new();
        for (tick, data) in rows {
            let counts: Counts =
                serde_json::from_str(&data).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            points.push((tick, counts.into_iter().collect()));
        }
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
    let [a, b] = old.1.get(key)?;
    let [c, d] = new.1.get(key)?;
    if c < a || d < b {
        return None;
    }
    let factor = 3600.0 / dt as f64;
    Some([(c - a) * factor, (d - b) * factor])
}
