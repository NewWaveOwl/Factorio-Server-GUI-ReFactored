//! Offline, side-by-side upgrades. Never migrate the only copy in place.
use super::{
    Error, Result,
    icons::Icons,
    store::{Store, lock_state},
};
use crate::{inspect::files, tree};
use serde_json::{Value, json};
use sqlx::{Connection, SqliteConnection};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use tempfile::TempDir;

pub async fn diagnostics(db: &mut SqliteConnection, id: &str, status: &Value) -> Result<Value> {
    // Omit actor names, paths, account details, coordinates and log lines.
    let events: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT at,action,outcome FROM audit WHERE instance=? ORDER BY rowid DESC LIMIT 12",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    Ok(
        json!({"version":env!("CARGO_PKG_VERSION"),"revision":option_env!("REFACTORED_REVISION").unwrap_or("development"),
            "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "state":status["state"],"source":status["source"],"telemetry":status["telemetry"].is_object(),
            "events":events.into_iter().map(|(at,action,outcome)|json!({"at":at,"action":action,"outcome":outcome})).collect::<Vec<_>>()
        }),
    )
}

// Even reading a WAL database with SQLite may checkpoint it on close.
// Copy only durable SQLite inputs under the dashboard's exclusive lease.
// The transient shared-memory index must be rebuilt from the copied WAL.
struct Snapshot {
    dir: TempDir,
    _lease: fs::File,
}

impl Snapshot {
    fn capture(source: &Path) -> Result<Self> {
        let (lease, key) = lock_state(source)?;
        let dir = private_dir(&std::env::temp_dir())?;
        fs::write(dir.path().join("manager.key"), key)?;
        for name in [
            "manager.sqlite",
            "manager.sqlite-wal",
            "manager.sqlite-journal",
        ] {
            let Some(path) = files::resolve(source, name)? else {
                if name == "manager.sqlite" {
                    return Err(Error::invalid("Missing dashboard database"));
                }
                continue;
            };
            if !path.is_file() {
                return Err(Error::INTERNAL);
            }
            // A read-only backup must still produce a writable scratch copy.
            let mut input = fs::File::open(path)?;
            let mut output = fs::File::create_new(dir.path().join(name))?;
            io::copy(&mut input, &mut output)?;
        }
        Ok(Self { dir, _lease: lease })
    }
}

fn private_dir(parent: &Path) -> Result<TempDir> {
    let dir = tempfile::Builder::new()
        .prefix(".upgrade-")
        .tempdir_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

async fn verified(dir: &Path) -> Result<Store> {
    let mut store = Store::open(dir).await?;
    let checks: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_all(&mut store.db)
        .await?;
    if checks != ["ok"] || store.order.is_empty() {
        return Err(Error::INTERNAL);
    }
    sqlx::query("SELECT at,instance,actor,action,outcome,detail FROM audit LIMIT 0")
        .execute(&mut store.db)
        .await?;
    for (id, instance) in &store.instances {
        instance.profile.validate_accounts(id, &store.key)?;
    }
    Ok(store)
}

// Only use instance IDs validated from the committed database, including its WAL.
// The snapshot's lease keeps the source offline until publication finishes.
fn private_icons(source: &Path, ids: &[String], target: Option<&Path>) -> Result<()> {
    for id in ids {
        let name = format!("{id}.icons.json");
        if files::resolve(source, &name)?.is_none() {
            continue;
        }
        let bytes = files::json_bytes(source, &name, "Cannot read dashboard icon cache")?;
        serde_json::from_slice::<Icons>(&bytes)
            .map_err(|_| Error::invalid("Invalid dashboard icon cache"))?;
        if let Some(dir) = target {
            fs::File::create_new(dir.join(name))?.write_all(&bytes)?;
        }
    }
    Ok(())
}

pub async fn check(dir: &Path) -> Result<Value> {
    let source = tree::source(dir)?;
    let snapshot = Snapshot::capture(&source)?;
    let store = verified(snapshot.dir.path()).await?;
    private_icons(&source, &store.order, None)?;
    store.db.close().await?;
    Ok(json!({"schema":1,"instances":store.order.len(),"integrity":"ok"}))
}

pub async fn copy(from: &Path, to: &Path) -> Result<Value> {
    let source = tree::source(from)?;
    let target = tree::outside(&source, to)?;
    if target.try_exists()? {
        return Err(Error::invalid("Choose a new state directory"));
    }
    let snapshot = Snapshot::capture(&source)?;
    let mut store = verified(snapshot.dir.path()).await?;
    let staging = private_dir(target.parent().ok_or(Error::INTERNAL)?)?;
    let dir = staging.path();
    // SQLite includes committed WAL pages and telemetry tables in the snapshot.
    let database = dir.join("manager.sqlite");
    sqlx::query("VACUUM INTO ?")
        .bind(database.to_str().ok_or(Error::INTERNAL)?)
        .execute(&mut store.db)
        .await?;
    fs::write(dir.join("manager.key"), store.key)?;
    private_icons(&source, &store.order, Some(dir))?;
    {
        let next = verified(dir).await?;
        if next.order != store.order || next.key != store.key {
            return Err(Error::INTERNAL);
        }
        next.db.close().await?;
    }
    store.db.close().await?;
    fs::rename(dir, &target)?;
    Ok(json!({"schema":1,"instances":store.order.len(),"integrity":"ok"}))
}
