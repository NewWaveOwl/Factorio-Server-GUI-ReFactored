use super::{Check, files};
use serde::Serialize;
use sqlx::{ConnectOptions, sqlite::SqliteConnectOptions};
use std::{collections::HashSet, path::Path};

#[derive(Serialize)]
pub(super) struct Counts {
    users: i64,
    mod_assets: usize,
    manifests: usize,
}

pub(super) async fn inspect(root: &Path, path: &Path, ids: &HashSet<&str>) -> Check<Counts> {
    // Immutable SQLite ignores journals. Only accept a standalone backup.
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        match std::fs::symlink_metadata(sidecar) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err("database requires a standalone backup"),
        }
    }
    let mut db = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .immutable(true)
        .connect()
        .await
        .map_err(|_| "cannot open snapshot database")?;

    let counts = read_counts(&mut db)
        .await
        .map_err(|_| "invalid database or unsupported schema")?;
    let (users, assets, manifests, dangling) = counts;
    if dangling != 0 || manifests.iter().any(|id| !ids.contains(id.as_str())) {
        return Err("unresolved mod manifest reference");
    }
    for (artifact, source) in &assets {
        // Bundled DLC is catalogued without a standalone mod ZIP.
        if !artifact.is_empty() || source != "dlc" {
            // Windows Go deployments persist native relative separators in SQLite.
            // Validate each component after normalization, just as for catalog paths.
            files::file(root, &artifact.replace('\\', "/"), "missing mod asset")?;
        }
    }
    Ok(Counts {
        users,
        mod_assets: assets.len(),
        manifests: manifests.len(),
    })
}

type DatabaseRows = (i64, Vec<(String, String)>, Vec<String>, i64);

async fn read_counts(db: &mut sqlx::SqliteConnection) -> sqlx::Result<DatabaseRows> {
    let users = sqlx::query_scalar("SELECT count(*) FROM users WHERE deleted_at IS NULL")
        .fetch_one(&mut *db)
        .await?;
    let assets = sqlx::query_as(
        "SELECT artifact_path, source_type FROM mod_assets WHERE deleted_at IS NULL",
    )
    .fetch_all(&mut *db)
    .await?;
    let manifests =
        sqlx::query_scalar("SELECT server_id FROM server_mod_manifests WHERE deleted_at IS NULL")
            .fetch_all(&mut *db)
            .await?;
    let dangling = sqlx::query_scalar(
        "SELECT count(*) FROM server_mod_manifest_items i
         LEFT JOIN server_mod_manifests m ON m.id = i.server_mod_manifest_id AND m.deleted_at IS NULL
         LEFT JOIN mod_assets a ON a.id = i.mod_asset_id AND a.deleted_at IS NULL
         WHERE i.deleted_at IS NULL AND (m.id IS NULL OR a.id IS NULL)"
    ).fetch_one(db).await?;
    Ok((users, assets, manifests, dangling))
}
