//! Isolated, read-only game dashboard. This module has no game command channel.
mod access;
mod catalog;
mod crypto;
mod feed;
mod http;
mod icons;
mod locales;
mod network;
mod release;
mod reports;
mod runtime;
mod store;

use crate::inspect::Check;
use serde_json::Value;
use std::{ffi::OsString, io::Read, path::Path};

pub const HELP: &str = "Dashboard commands (build with --features dashboard):
  dashboard init STATE
  dashboard import LAB STATE [--cache DIRECTORY [--icons]]
  dashboard check STATE
  dashboard upgrade STATE NEW_STATE
  dashboard restore STATE NEW_STATE
  dashboard recover STATE   (JSON on stdin, dashboard stopped)
  dashboard serve STATE PORT [--feed DIRECTORY] [--telemetry INSTANCE GENERATION SCRIPT_OUTPUT | --runtime INSTANCE M3_ROOT]... [--https IP:PORT CERT KEY]";

#[derive(Debug, Clone, Copy)]
struct Error(u16, &'static str);
type Result<T> = std::result::Result<T, Error>;
impl Error {
    const INTERNAL: Self = Self(500, "Dashboard storage or configuration unavailable");
    const DENIED: Self = Self(403, "Access denied");
    fn invalid(message: &'static str) -> Self {
        Self(400, message)
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::INTERNAL
    }
}
impl From<sqlx::Error> for Error {
    fn from(_: sqlx::Error) -> Self {
        Self::INTERNAL
    }
}
impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::invalid("Invalid document")
    }
}
impl From<&'static str> for Error {
    fn from(message: &'static str) -> Self {
        Self::invalid(message)
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub async fn run(args: &[OsString]) -> Check<Value> {
    command(args).await.map_err(|err| err.1)
}
async fn command(args: &[OsString]) -> Result<Value> {
    match args {
        [cmd, path] if cmd == "init" => store::initialize(Path::new(path), None, None, false).await,
        [cmd, lab, path] if cmd == "import" => {
            store::initialize(Path::new(path), Some(Path::new(lab)), None, false).await
        }
        [cmd, lab, path, flag, cache, tail @ ..]
            if cmd == "import"
                && flag == "--cache"
                && (tail.is_empty() || matches!(tail,[opt] if opt=="--icons")) =>
        {
            store::initialize(
                Path::new(path),
                Some(Path::new(lab)),
                Some(Path::new(cache)),
                !tail.is_empty(),
            )
            .await
        }
        [cmd, path] if cmd == "check" => release::check(Path::new(path)).await,
        [cmd, from, to] if cmd == "upgrade" || cmd == "restore" => {
            release::copy(Path::new(from), Path::new(to)).await
        }
        [cmd, path] if cmd == "recover" => {
            let mut store = store::Store::open(Path::new(path)).await?;
            let data = serde_json::from_reader(std::io::stdin().take(8192))?;
            store.recover(data).await
        }
        [cmd, path, port, options @ ..] if cmd == "serve" => {
            let store = store::Store::open(Path::new(path)).await?;
            let port = port
                .to_str()
                .and_then(|p| p.parse().ok())
                .ok_or(Error::invalid(HELP))?;
            http::serve(store, Path::new(path), port, options).await
        }
        _ => Err(Error::invalid(HELP)),
    }
}
