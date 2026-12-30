//! A candidate is published once. Replays compare both trees and never overwrite.
mod database;
#[cfg(feature = "dashboard")]
pub(crate) use database::validate_bcrypt;
mod journal;
pub(crate) mod policy;
use crate::{
    inspect::{self, Check, Config, files},
    tree::{self, Tree},
};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::{fs, io::Read, path::Path};

const IO: &str = "cannot stage candidate";
const CONFLICT: &str = "destination does not match this import";

#[derive(Serialize, Deserialize)]
pub struct Receipt {
    schema: u32,
    source: String,
    candidate: String,
    accounts: database::Accounts,
    activation_enabled: bool,
}

async fn verified(ready: &Path, key: &str) -> Check<(Receipt, SqliteConnection)> {
    let receipt: Receipt = files::json(ready, "receipt.json", CONFLICT)?;
    let data = files::directory(ready, "snapshot")?;
    if receipt.schema != 1
        || receipt.activation_enabled
        || receipt.source != key
        || receipt.candidate != Tree::read(&data)?.key()
    {
        return Err(CONFLICT);
    }
    policy::verify_location(&data)?;
    let config: Config = files::json(&data, "conf.json", CONFLICT)?;
    let path = files::file(&data, &config.sq_lite_database_file, CONFLICT)?;
    let db = database::open_verified(&path, key, &receipt.accounts).await?;
    Ok((receipt, db))
}

pub async fn import(input: &Path, output: &Path) -> Check<Receipt> {
    let input = tree::source(input)?;
    let target = tree::outside(&input, output)?;
    if !inspect::snapshot(&input).await.ok() {
        return Err("snapshot blocked by inspection");
    }
    let source = Tree::read(&input)?;
    let key = source.key();
    let _lock = journal::acquire(&target, &key)?;
    // Resolve the final directory name too, including Windows case and short aliases.
    let target = tree::source(&target)?;
    if let Some(ready) = files::resolve(&target, "ready")? {
        let (receipt, _) = verified(&ready, &key).await?;
        return Ok(receipt);
    }
    // An interrupted stage is untrusted. Replay from the same immutable source
    // in a fresh directory, never follow old partial files or delete a user's data.
    let stage = tempfile::Builder::new()
        .prefix(".pending-")
        .tempdir_in(&target)
        .map_err(|_| IO)?;
    let copy = stage.path().join("snapshot");
    source.copy(&input, &copy)?;
    let config: Config = files::json(&copy, "conf.json", IO)?;
    let ready = target.join("ready");
    let servers = policy::isolate(&copy, &ready.join("snapshot"), &config)?;
    let db = files::file(&copy, &config.sq_lite_database_file, IO)?;
    let accounts = database::upgrade(&db, &servers, &key).await?;
    if !inspect::snapshot(&copy).await.ok() || Tree::read(&input)? != source {
        return Err("snapshot changed or staged validation failed");
    }
    let receipt = Receipt {
        schema: 1,
        source: key,
        candidate: Tree::read(&copy)?.key(),
        accounts,
        activation_enabled: false,
    };
    tree::write(&stage.path().join("receipt.json"), &receipt)?;
    fs::rename(stage.path(), ready).map_err(|_| IO)?;
    Ok(receipt)
}

// Offline hash compatibility check only. Never issue a session or authorize an action.
pub async fn verify_login(target: &Path) -> Check<serde_json::Value> {
    let target = tree::source(target)?;
    let ready = files::directory(&target, "ready")?;
    let intent = files::file(&target, "intent", CONFLICT)?;
    let key = fs::read_to_string(intent).map_err(|_| CONFLICT)?;
    let (_, mut db) = verified(&ready, &key).await?;
    let credentials =
        serde_json::from_reader(std::io::stdin().take(4096)).map_err(|_| "invalid login input")?;
    database::verify(&mut db, credentials).await?;
    Ok(serde_json::json!({"password_matches":true,"session_created":false}))
}

#[cfg(feature = "dashboard")]
pub(crate) async fn dashboard_source(
    target: &Path,
) -> Check<(std::path::PathBuf, SqliteConnection)> {
    let root = tree::source(target)?;
    let ready = files::directory(&root, "ready")?;
    let key = fs::read_to_string(files::file(&root, "intent", CONFLICT)?).map_err(|_| CONFLICT)?;
    let (_, db) = verified(&ready, &key).await?;
    Ok((files::directory(&ready, "snapshot")?, db))
}
