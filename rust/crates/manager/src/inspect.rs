mod database;
pub(crate) mod files;
mod layout;
mod saves;

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

pub(crate) type Check<T> = Result<T, &'static str>;

#[derive(Deserialize)]
pub(crate) struct Config {
    pub(crate) factorio_dir: Option<String>,
    pub(crate) servers_root: String,
    pub(crate) sq_lite_database_file: String,
    pub(crate) fsm_data_dir: String,
}

#[derive(Deserialize)]
pub(crate) struct Catalog {
    pub(crate) version: u32,
    pub(crate) servers: Option<Vec<Server>>,
}

#[derive(Deserialize)]
pub(crate) struct Server {
    pub(crate) id: String,
    pub(crate) version: String,
    pub(crate) port: u16,
    pub(crate) rcon_port: u16,
    #[serde(default, deserialize_with = "saves::selection")]
    pub(crate) last_save: String,
    pub(crate) paths: BTreeMap<String, String>,
}

// Only fixed diagnostics and row numbers cross the reporting boundary.
// Go configuration, paths, parse errors and SQLite rows can all contain secrets.
#[derive(Default, Serialize)]
pub struct Report {
    servers: usize,
    saves: usize,
    database: Option<database::Counts>,
    blockers: Vec<Blocker>,
}

#[derive(Serialize)]
struct Blocker {
    #[serde(skip_serializing_if = "Option::is_none")]
    server_row: Option<usize>,
    problem: &'static str,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.blockers.is_empty()
    }

    fn block(&mut self, server_row: Option<usize>, problem: &'static str) {
        self.blockers.push(Blocker {
            server_row,
            problem,
        });
    }
}

pub async fn snapshot(root: &Path) -> Report {
    let mut report = Report::default();
    if let Err(problem) = inspect(root, &mut report).await {
        report.block(None, problem);
    }
    report
}

async fn inspect(root: &Path, report: &mut Report) -> Check<()> {
    let root = root.canonicalize().map_err(|_| "snapshot unavailable")?;
    let config: Config = files::json(&root, "conf.json", "missing or invalid conf.json")?;
    let servers = files::directory(&root, &config.servers_root)?;
    let catalog: Catalog =
        files::json(&servers, "servers.json", "missing or invalid servers.json")?;
    if catalog.version != 1 {
        return Err("unsupported catalog version");
    }

    let mut layout = layout::Layout::new(&root, &servers, &config)?;
    let mut ids = HashSet::new();
    let mut game_ports = HashSet::new();
    let mut rcon_ports = HashSet::new();
    let entries = catalog.servers.unwrap_or_default();
    report.servers = entries.len();
    for (index, server) in entries.iter().enumerate() {
        let row = Some(index + 1);
        if server.id.trim().is_empty() || !ids.insert(server.id.as_str()) {
            report.block(row, "empty or duplicate server ID");
        }
        if server.port == 0 || !game_ports.insert(server.port) {
            report.block(row, "zero or duplicate game port");
        }
        if server.rcon_port == 0 || !rcon_ports.insert(server.rcon_port) {
            report.block(row, "zero or duplicate RCON port");
        }
        match layout.instance(server) {
            Ok(count) => report.saves += count,
            Err(problem) => report.block(row, problem),
        }
    }

    let db = files::file(&root, &config.sq_lite_database_file, "missing database")?;
    report.database = Some(database::inspect(&root, &db, &ids).await?);
    Ok(())
}
