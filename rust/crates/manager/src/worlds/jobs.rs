//! Engines only receive a disposable working copy. A surviving M3 lease blocks
//! subsequent jobs and cleanup until the operator reconciles the child.
use super::store::*;
use crate::{
    inspect::{Check, files},
    tree::Tree,
};
use serde_json::{Value, json};
use server_runtime::{game::Game, instance::Instance};
use std::{fs, path::Path, time::Duration};

impl Lab {
    pub fn job<T>(&self, s: &str, work: impl FnOnce(&Instance, &Path) -> Check<T>) -> Check<T> {
        if !self.trust {
            return Err("game execution requires --trust-game");
        }
        let server = self.checked(s)?;
        let pack = files::directory(&self.dir(s)?, "mods")?;
        let dir = files::directory(&self.root, "runs")?.join(s);
        fs::create_dir(&dir).disk()?;
        let run = dir.join("work");
        let result = (|| {
            let binary = server
                .install
                .join("bin/x64")
                .join(format!("factorio{}", std::env::consts::EXE_SUFFIX));
            crate::discovery::check_version(&dir, &binary, &server.config.version)?;
            let instance = Instance::create(&server.install, &pack, &run, server.cap_mib)
                .map_err(|_| "cannot prepare isolated game")?;
            let copied = files::directory(&run, "mods")?;
            if Tree::read(&copied)?.key() != server.config.mod_files {
                return Err("mod copy changed");
            }
            // Copy only the editable settings. The runtime owns network and secret fields.
            let mut settings: Value = files::json(&run, "server-settings.json", MISSING)?;
            for field in ["name", "description", "max_players", "auto_pause"] {
                if let Some(value) = server.settings.get(field) {
                    settings[field] = value.clone();
                }
            }
            crate::tree::write(&run.join("server-settings.json"), &settings)?;
            let value = work(&instance, &run)?;
            if self.configuration(s, &server.install, &server.config.version)? != server.config {
                return Err("configuration changed during job");
            }
            Ok(value)
        })();
        if files::resolve(&dir, "work/.runtime-owner")?.is_some() {
            return Err("unresolved game in lab runs directory, inspect ownership before cleanup");
        }
        fs::remove_dir_all(&dir).disk()?;
        result
    }

    pub fn rehearse(&mut self, source: &str, b: &str, destination: &str) -> Check<Value> {
        let backup = self.backup(source, b)?;
        if backup.config != self.server(destination)?.config {
            return Err("incompatible game or mods");
        }
        let path = self.independent_copy(backup, &self.vault()?)?;
        self.job(destination, |instance, _| {
            fs::copy(&path, instance.world()).disk()?;
            backup.archive.validate_copy(&instance.world())?;
            for _ in 0..2 {
                let mut game = Game::start(instance).map_err(|_| "restore failed to start")?;
                game.wait_ready(Duration::from_secs(180))
                    .map_err(|_| "restore failed readiness")?;
                let query = game.players();
                game.stop().map_err(|_| "could not publish restored game")?;
                game.wait_stopped(Duration::from_secs(30))
                    .map_err(|_| "unconfirmed exit")?;
                query.map_err(|_| "restored game did not answer RCON")?;
            }
            Ok(())
        })?;
        self.independent_copy(backup, &self.vault()?)?;
        let proof = backup.signature()?;
        self.index.backups.get_mut(b).ok_or(MISSING)?.proof = Some(proof);
        self.commit()?;
        Ok(json!({"backup":b,"destination":destination,"confirmed_exits":2}))
    }
}
