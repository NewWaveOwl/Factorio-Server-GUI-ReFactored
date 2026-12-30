use crate::inspect::Check;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sqlx::{ConnectOptions, Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{collections::HashSet, path::Path};

const DB: &str = "unsupported or inconsistent Go database";
const DENIED: &str = "credential verification failed";

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Accounts {
    owners: i64,
    admins: i64,
    viewers: i64,
    deleted: i64,
    proposed_memberships: i64,
}

pub(super) async fn upgrade(path: &Path, servers: &[String], key: &str) -> Check<Accounts> {
    let mut db = SqliteConnectOptions::new()
        .filename(path)
        .pragma("trusted_schema", "OFF")
        .connect()
        .await
        .map_err(|_| DB)?;
    let mut tx = db.begin().await.map_err(|_| DB)?;
    validate(&mut tx).await.map_err(|_| DB)?;
    sqlx::query("UPDATE mod_assets SET artifact_path=replace(artifact_path,char(92),'/') WHERE deleted_at IS NULL AND instr(artifact_path,char(92))>0")
        .execute(&mut *tx).await.map_err(|_|DB)?;
    sqlx::raw_sql(include_str!("001.sql"))
        .execute(&mut *tx)
        .await
        .map_err(|_| DB)?;
    sqlx::query("INSERT INTO import_history VALUES(1,?,0,0)")
        .bind(key)
        .execute(&mut *tx)
        .await
        .map_err(|_| DB)?;
    map_users(&mut tx, servers).await?;
    let result = counts(&mut tx).await?;
    tx.commit().await.map_err(|_| DB)?;
    db.close().await.map_err(|_| DB)?;
    Ok(result)
}

async fn validate(db: &mut SqliteConnection) -> sqlx::Result<()> {
    let integrity: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_all(&mut *db)
        .await?;
    if integrity != ["ok"]
        || sqlx::query("PRAGMA foreign_key_check")
            .fetch_optional(&mut *db)
            .await?
            .is_some()
    {
        return Err(sqlx::Error::RowNotFound);
    }
    // The legacy tables are retained in place. Check the columns needed for a
    // lossless handoff even when every source table is empty.
    for query in [
        "SELECT id,name,version,artifact_path FROM mod_assets LIMIT 0",
        "SELECT id,server_id,settings_data,settings_source FROM server_mod_manifests LIMIT 0",
        "SELECT id,enabled,to_delete FROM server_mod_manifest_items LIMIT 0",
        "SELECT id,name FROM mod_presets LIMIT 0",
        "SELECT id,enabled FROM mod_preset_items LIMIT 0",
    ] {
        sqlx::query(query).execute(&mut *db).await?;
    }
    for query in [
        "SELECT 1 FROM mod_preset_items i
 LEFT JOIN mod_assets a ON a.id=i.mod_asset_id AND a.deleted_at IS NULL
 LEFT JOIN mod_presets p ON p.id=i.mod_preset_id AND p.deleted_at IS NULL
 WHERE i.deleted_at IS NULL AND (p.id IS NULL OR a.id IS NULL)",
        "SELECT 1 FROM server_mod_manifests WHERE deleted_at IS NULL GROUP BY server_id HAVING count(*)>1",
        "SELECT 1 FROM sqlite_schema WHERE type='trigger' OR name IN ('sessions','pending_requests','import_history','proposed_memberships')",
    ] {
        if sqlx::query(query).fetch_optional(&mut *db).await?.is_some() {
            return Err(sqlx::Error::RowNotFound);
        }
    }
    Ok(())
}

fn hash(encoded: &str) -> Check<String> {
    let decoded = STANDARD.decode(encoded).map_err(|_| DB)?;
    let hash = String::from_utf8(decoded).map_err(|_| DB)?;
    validate_bcrypt(&hash)?;
    Ok(hash)
}

pub(crate) fn validate_bcrypt(hash: &str) -> Check<()> {
    // HashParts parses the prefix, cost and field lengths, but does not
    // decode either bcrypt field or enforce the canonical separators.
    let parts = hash.parse::<bcrypt::HashParts>().map_err(|_| DB)?;
    if !(4..=16).contains(&parts.get_cost()) {
        return Err("password cost requires manual review");
    }
    if hash.len() != 60
        || !hash.is_ascii()
        || !hash.starts_with("$2")
        || hash[3..7] != format!("${:02}$", parts.get_cost())
        || bcrypt::BASE_64.decode(&hash[7..29]).is_err()
        || bcrypt::BASE_64.decode(&hash[29..]).is_err()
    {
        return Err(DB);
    }
    Ok(())
}

fn proposed_role(role: &str) -> Check<&'static str> {
    match role {
        "owner" => Ok("owner"),
        "admin" => Ok("admin"),
        "viewer" | "user" => Ok("viewer"),
        _ => Err("unmapped account role"),
    }
}

// Both initial publication and replay report the rows SQLite actually holds.
async fn counts(db: &mut SqliteConnection) -> Check<Accounts> {
    let (deleted, proposed_memberships) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM users WHERE deleted_at IS NOT NULL),
                (SELECT count(*) FROM proposed_memberships)",
    )
    .fetch_one(&mut *db)
    .await
    .map_err(|_| DB)?;
    let mut counts = Accounts {
        owners: 0,
        admins: 0,
        viewers: 0,
        deleted,
        proposed_memberships,
    };
    let roles: Vec<(String, i64)> =
        sqlx::query_as("SELECT role,count(*) FROM users WHERE deleted_at IS NULL GROUP BY role")
            .fetch_all(db)
            .await
            .map_err(|_| DB)?;
    for (role, total) in roles {
        match proposed_role(&role)? {
            "owner" => counts.owners += total,
            "admin" => counts.admins += total,
            _ => counts.viewers += total,
        }
    }
    if counts.owners + counts.admins == 0 {
        return Err("no active administrator");
    }
    Ok(counts)
}

async fn map_users(db: &mut SqliteConnection, servers: &[String]) -> Check<()> {
    let users: Vec<(i64, String, String, String)> =
        sqlx::query_as("SELECT id,username,role,password FROM users WHERE deleted_at IS NULL")
            .fetch_all(&mut *db)
            .await
            .map_err(|_| DB)?;
    let mut names = HashSet::new();
    for (id, name, role, password) in users {
        if id <= 0 || name.trim().is_empty() || !names.insert(name.trim().to_lowercase()) {
            return Err("ambiguous account identity");
        }
        hash(&password)?;
        let proposal = proposed_role(&role)?;
        for server in servers {
            sqlx::query("INSERT INTO proposed_memberships VALUES(?,?,?)")
                .bind(id)
                .bind(server)
                .bind(proposal)
                .execute(&mut *db)
                .await
                .map_err(|_| DB)?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct Credentials {
    username: String,
    password: String,
}

pub(super) async fn open_verified(
    path: &Path,
    key: &str,
    expected: &Accounts,
) -> Check<SqliteConnection> {
    let mut db = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .immutable(true)
        .pragma("trusted_schema", "OFF")
        .connect()
        .await
        .map_err(|_| DB)?;
    let history: Vec<(i64, String, i64, i64)> = sqlx::query_as(
        "SELECT version,source_sha256,allow_bootstrap,activated FROM import_history",
    )
    .fetch_all(&mut db)
    .await
    .map_err(|_| DB)?;
    if history != [(1, key.to_owned(), 0, 0)] || &counts(&mut db).await? != expected {
        return Err(super::CONFLICT);
    }
    Ok(db)
}

pub(super) async fn verify(db: &mut SqliteConnection, credentials: Credentials) -> Check<()> {
    let encoded: String =
        sqlx::query_scalar("SELECT password FROM users WHERE username=? AND deleted_at IS NULL")
            .bind(credentials.username)
            .fetch_one(db)
            .await
            .map_err(|_| DENIED)?;
    if !bcrypt::verify(credentials.password, &hash(&encoded)?).unwrap_or(false) {
        return Err(DENIED);
    }
    Ok(())
}
