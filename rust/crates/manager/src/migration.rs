//! A candidate is published once. Replays compare both trees and never overwrite.
mod database;
mod policy;
use crate::{
    inspect::{self, Check, Config, files},
    tree::{self, Tree},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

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

fn journal(output: &Path, key: &str) -> Check<fs::File> {
    let create = match fs::create_dir(output) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        _ => return Err(IO),
    };
    let mut file = if create {
        fs::File::create_new(output.join("intent")).map_err(|_| IO)?
    } else {
        fs::File::open(files::file(output, "intent", CONFLICT)?).map_err(|_| CONFLICT)?
    };
    file.try_lock().map_err(|_| "import already in progress")?;
    if create {
        file.write_all(key.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|_| IO)?;
    } else {
        let mut previous = String::new();
        (&mut file)
            .take(65)
            .read_to_string(&mut previous)
            .map_err(|_| CONFLICT)?;
        if previous != key {
            return Err(CONFLICT);
        }
    }
    Ok(file)
}

fn verified(ready: &Path, key: &str) -> Check<Receipt> {
    let receipt: Receipt = files::json(ready, "receipt.json", CONFLICT)?;
    let data = files::directory(ready, "snapshot")?;
    if receipt.schema != 1
        || receipt.activation_enabled
        || receipt.source != key
        || receipt.candidate != Tree::read(&data)?.key()
    {
        return Err(CONFLICT);
    }
    Ok(receipt)
}

pub async fn import(input: &Path, output: &Path) -> Check<Receipt> {
    let input = tree::source(input)?;
    let target = tree::outside(&input, output)?;
    if !inspect::snapshot(&input).await.ok() {
        return Err("snapshot blocked by inspection");
    }
    let source = Tree::read(&input)?;
    let key = source.key();
    let _lock = journal(&target, &key)?;
    if let Some(ready) = files::resolve(&target, "ready")? {
        return verified(&ready, &key);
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

fn candidate_db(target: &Path) -> Check<PathBuf> {
    let target = tree::source(target)?;
    let ready = files::directory(&target, "ready")?;
    let intent = files::file(&target, "intent", CONFLICT)?;
    let key = fs::read_to_string(intent).map_err(|_| CONFLICT)?;
    verified(&ready, &key)?;
    let copy = files::directory(&ready, "snapshot")?;
    let config: Config = files::json(&copy, "conf.json", IO)?;
    files::file(&copy, &config.sq_lite_database_file, IO)
}

// Offline hash compatibility check only. Never issue a session or authorize an action.
pub async fn verify_login(target: &Path) -> Check<serde_json::Value> {
    let db = candidate_db(target)?;
    let credentials =
        serde_json::from_reader(std::io::stdin().take(4096)).map_err(|_| "invalid login input")?;
    database::verify(&db, credentials).await?;
    Ok(serde_json::json!({"password_matches":true,"session_created":false}))
}
