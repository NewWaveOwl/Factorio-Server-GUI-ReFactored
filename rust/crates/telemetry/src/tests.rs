use super::*;
use serde_json::{Value, json};
use sqlx::{Connection, SqliteConnection};
use std::fs;

fn sample(tick: i64, n: i64) -> Value {
    json!({"schema":1,"sequence":tick,"tick":tick,"stats_tick":tick,"world":"42",
        "players":[{"name":"Ada","force":"f","surface":"orbit","x":5.5,"y":-8}],
        "research":[{"force":"f","current":"alien-science","progress":0.375,"level":2,
            "queue":["next"],"packs":[{"name":"mod-pack","amount":1}]}],
        "areas":[{"force":"f","surface":"orbit","chart":{"x":-64,"y":-64,"cells":"?".repeat(289)},
            "flows":[{"kind":"fluid","name":"steam","made":n,"used":n/2}]}]})
}
fn bytes(v: &Value) -> Vec<u8> {
    format!("{v}\n").into_bytes()
}
fn frame(tick: i64, n: i64) -> Frame {
    Frame::parse(&bytes(&sample(tick, n))).unwrap()
}
async fn memory() -> History {
    History::open(SqliteConnection::connect("sqlite::memory:").await.unwrap())
        .await
        .unwrap()
}

#[test]
fn bounded_complete_recent_files_only() {
    let tmp = tempfile::tempdir().unwrap();
    let src = Source::open(tmp.path()).unwrap();
    assert!(src.read().is_none());
    let file = tmp.path().join(FILE);
    let mut data = bytes(&sample(600, 10));
    fs::write(&file, &data).unwrap();
    assert!(src.read().is_some());
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(7))
        .unwrap();
    assert!(src.read().is_none());
    data.pop();
    fs::write(&file, data).unwrap();
    assert!(src.read().is_none());
    fs::write(&file, vec![b' '; MAX_BYTES + 1]).unwrap();
    assert!(src.read().is_none());
}

#[test]
fn real_lua_empty_lists_are_supported_without_accepting_arbitrary_objects() {
    let mut data = sample(600, 10);
    data["players"] = json!({});
    data["areas"][0]["flows"] = json!({});
    data["research"] = json!([{"force":"f","queue":{},"packs":{}}]);
    assert!(Frame::parse(&bytes(&data)).is_some());
    data["players"] = json!({"not":"an array"});
    assert!(Frame::parse(&bytes(&data)).is_none());
}

#[test]
fn rejects_ambiguous_or_unscoped_data() {
    for (field, value) in [
        ("/schema", json!(2)),
        ("/research/0/progress", json!(1.5)),
        ("/players/0/surface", json!("nauvis")),
        ("/areas/0/flows/0/made", json!(-1)),
        ("/areas/0/chart/cells", json!("x".repeat(289))),
        ("/stats_tick", json!(601)),
    ] {
        let mut data = sample(600, 10);
        *data.pointer_mut(field).unwrap() = value;
        assert!(Frame::parse(&bytes(&data)).is_none(), "{field}");
    }
    let mut data = sample(600, 10);
    data["areas"] = json!([data["areas"][0], data["areas"][0]]);
    assert!(Frame::parse(&bytes(&data)).is_none());
}

#[tokio::test]
async fn history_is_private_per_instance_and_generation() {
    let mut db = memory().await;
    let rates = "/areas/0/flows/0/rates";
    for id in ["a", "b"] {
        let first = db.ingest(id, 1, frame(600, 10)).await.unwrap().unwrap();
        assert_eq!(first.pointer(rates).unwrap(), &json!([]));
        assert!(db.ingest(id, 1, frame(600, 20)).await.unwrap().is_none());
    }
    let second = db.ingest("a", 1, frame(1200, 20)).await.unwrap().unwrap();
    assert_eq!(second.pointer(rates).unwrap(), &json!([[60.0, 30.0]]));
    let rewind = db.ingest("a", 2, frame(120, 100)).await.unwrap().unwrap();
    assert_eq!(rewind.pointer(rates).unwrap(), &json!([]));
    assert!(db.ingest("a", 1, frame(1800, 99)).await.unwrap().is_none());
    let other = db.ingest("b", 1, frame(1200, 5)).await.unwrap().unwrap();
    assert_eq!(other.pointer(rates).unwrap(), &json!([null]));
}

#[tokio::test]
async fn travel_refresh_does_not_displace_the_scheduled_production_sample() {
    let mut db = memory().await;
    for tick in (600..=14_400).step_by(120) {
        if tick % 600 != 0 && tick != 6_720 {
            continue;
        }
        let reading = frame(tick, tick / 60);
        let report = db.ingest("a", 1, reading).await.unwrap().unwrap();
        let ticks = report["ticks"].as_array().unwrap();
        assert_eq!(ticks.last(), Some(&json!(tick)));
        if tick == 14_400 {
            assert_eq!(&ticks[..2], &[json!(3000), json!(6600)]);
        }
        for rate in report["areas"][0]["flows"][0]["rates"].as_array().unwrap() {
            assert_eq!(rate, &json!([60.0, 30.0]), "at tick {tick}, {ticks:?}");
        }
    }
}

#[tokio::test]
async fn continuous_half_hour_preserves_rates_and_bounds_every_window() {
    let mut db = memory().await;
    let mut stats = 0;
    for tick in (600..=108_000).step_by(120) {
        // Exercise repeated early refreshes as well as the scheduled samples.
        if tick % 600 == 0 || matches!(tick % 7200, 3120 | 3360) {
            stats = tick;
        }
        let mut reading = frame(tick, stats / 60);
        reading.stats_tick = stats;
        let report = db.ingest("a", 1, reading).await.unwrap().unwrap();
        let ticks = report["ticks"].as_array().unwrap();
        assert_eq!(ticks.last(), Some(&json!(stats)));
        assert!(ticks.len() <= 22);
        assert!(ticks[0].as_i64().unwrap() >= stats - 36_000);
        let rates = report["areas"][0]["flows"][0]["rates"].as_array().unwrap();
        assert_eq!(rates.len(), ticks.len() - 1);
        assert!(rates.iter().all(|rate| rate == &json!([60.0, 30.0])));
        if stats >= 36_600 {
            assert!(ticks[0].as_i64().unwrap() <= stats - 32_400);
        }
    }
}

#[tokio::test]
async fn history_rolls_up_and_resets_on_world_change_or_tick_rollback() {
    let mut db = memory().await;
    let mut report = Value::Null;
    for n in 1..=80 {
        report = db
            .ingest("a", 1, frame(n * 600, n * 10))
            .await
            .unwrap()
            .unwrap();
    }
    let ticks = report["ticks"].as_array().unwrap();
    assert!(ticks.len() <= 23 && ticks.len() > 12);
    assert!(ticks[0].as_i64().unwrap() >= 12_000);
    let mut next = frame(49_200, 900);
    next.world = "other".into();
    let report = db.ingest("a", 1, next).await.unwrap().unwrap();
    assert_eq!(report["ticks"], json!([49200]));
    let mut older = frame(1200, 5);
    older.sequence = 49_300;
    older.world = "other".into();
    let report = db.ingest("a", 1, older).await.unwrap().unwrap();
    assert_eq!(report["ticks"], json!([1200]));
}

#[tokio::test]
async fn restart_retains_the_watermark_and_separates_force_surface_and_kind() {
    let temp = tempfile::tempdir().unwrap();
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(temp.path().join("history.sqlite"))
        .create_if_missing(true);
    let open = || SqliteConnection::connect_with(&options);
    let mut db = History::open(open().await.unwrap()).await.unwrap();
    db.ingest("a", 1, frame(600, 10)).await.unwrap().unwrap();
    drop(db);
    let mut db = History::open(open().await.unwrap()).await.unwrap();
    assert!(db.ingest("a", 1, frame(600, 10)).await.unwrap().is_none());
    let mut next = sample(1200, 20);
    let mut copy = next["areas"][0].clone();
    copy["surface"] = json!("ground");
    next["areas"].as_array_mut().unwrap().push(copy);
    let mut second = next["areas"][0].clone();
    second["force"] = json!("g");
    next["areas"].as_array_mut().unwrap().push(second);
    next["research"]
        .as_array_mut()
        .unwrap()
        .push(json!({"force":"g","queue":[],"packs":[]}));
    next["areas"][0]["flows"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"steam","kind":"item","made":50,"used":5}));
    let report = db
        .ingest("a", 1, Frame::parse(&bytes(&next)).unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        report["areas"][0]["flows"][0]["rates"],
        json!([[60.0, 30.0]])
    );
    for (area, flow) in [(0, 1), (1, 0), (2, 0)] {
        assert_eq!(report["areas"][area]["flows"][flow]["rates"], json!([null]));
    }
}

#[tokio::test]
async fn player_refreshes_do_not_create_fake_production_intervals() {
    let mut db = memory().await;
    db.ingest("a", 1, frame(600, 10)).await.unwrap().unwrap();
    let mut refresh = frame(720, 10);
    refresh.stats_tick = 600;
    let report = db.ingest("a", 1, refresh).await.unwrap().unwrap();
    assert_eq!(report["ticks"], json!([600]));
    let next = db.ingest("a", 1, frame(1200, 20)).await.unwrap().unwrap();
    assert_eq!(next["areas"][0]["flows"][0]["rates"], json!([[60.0, 30.0]]));
}

#[tokio::test]
async fn rollup_never_bridges_counter_resets() {
    let mut db = memory().await;
    let mut report = Value::Null;
    for (tick, made) in [(3000, 100), (3600, 10), (4200, 120), (12000, 150)] {
        let mut data = sample(tick, made);
        let flows = data["areas"][0]["flows"].as_array_mut().unwrap();
        // An independent series stays continuous while only consumption resets on the third.
        flows.push(json!({"name":"ore","kind":"item","made":tick/60,"used":0}));
        flows.push(json!({"name":"water","kind":"fluid","made":0,"used":made}));
        let reading = Frame::parse(&bytes(&data)).unwrap();
        report = db.ingest("a", 1, reading).await.unwrap().unwrap();
    }
    assert_eq!(report["ticks"], json!([3000, 4200, 12000]));
    let flows = &report["areas"][0]["flows"];
    assert_eq!(flows[0]["rates"], json!([null, null]));
    assert_eq!(flows[1]["rates"], json!([[60.0, 0.0], null]));
    assert_eq!(flows[2]["rates"], json!([null, null]));
}

#[tokio::test]
async fn legacy_counters_resume_without_guessing_past_continuity() {
    let temp = tempfile::tempdir().unwrap();
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(temp.path().join("old.sqlite"))
        .create_if_missing(true);
    let mut db = History::open(SqliteConnection::connect_with(&options).await.unwrap())
        .await
        .unwrap();
    db.ingest("a", 1, frame(600, 10)).await.unwrap();
    db.ingest("a", 1, frame(1200, 20)).await.unwrap();
    drop(db);
    let mut conn = SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::query("UPDATE telemetry_points SET counters=? WHERE tick=1200")
        .bind(r#"[[["f","orbit","fluid","steam"],[20,10]]]"#)
        .execute(&mut conn)
        .await
        .unwrap();
    let mut db = History::open(conn).await.unwrap();
    let result = db.ingest("a", 1, frame(1800, 30)).await.unwrap().unwrap();
    assert_eq!(
        result["areas"][0]["flows"][0]["rates"],
        json!([null, [60.0, 30.0]])
    );
}

#[test]
fn resource_gauges_are_optional_bounded_and_unambiguous() {
    let mut v = sample(600, 10);
    let row = json!({"name":"mod-pack","count":9,"quality":"rare"});
    v["areas"][0]["stock"] = json!([row]);
    v["areas"][0]["deposits"] = json!({});
    assert!(Frame::parse(&bytes(&v)).is_some());
    v["areas"][0]["stock"] = json!([row, row]);
    assert!(Frame::parse(&bytes(&v)).is_none());
    v["areas"][0]["stock"] = json!([]);
    v["areas"][0]["deposits"] = json!([{"name":"ore","count":-1}]);
    assert!(Frame::parse(&bytes(&v)).is_none());
    v["areas"][0]["deposits"] = json!(
        (0..513)
            .map(|i| json!({"name":format!("ore{i}"),"count":1}))
            .collect::<Vec<_>>()
    );
    assert!(Frame::parse(&bytes(&v)).is_none());
}

#[tokio::test]
async fn runtime_generations_follow_the_lease_and_existing_history() {
    let mut history = memory().await;
    history
        .ingest("a", 8, frame(600, 10))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(history.generation("a", "first").await.unwrap(), 9);
    assert_eq!(history.generation("a", "first").await.unwrap(), 9);
    assert_eq!(history.generation("a", "second").await.unwrap(), 10);
    assert_eq!(history.generation("b", "first").await.unwrap(), 1);
}
