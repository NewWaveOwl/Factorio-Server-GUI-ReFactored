use super::store::*;
use crate::inspect::Check;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    thread,
    time::Duration,
};

// Reopen between passes. The index lock serializes workers and the due time
// advances with the new backup in a single commit, even across restarts.
pub fn watch(path: &Path) -> Check<()> {
    let expected = Lab::open(path, false, false)?.index.lab;
    loop {
        match run_due(path, &expected) {
            Ok(()) | Err(BUSY) => {}
            Err(e) => return Err(e),
        }
        thread::sleep(Duration::from_secs(10));
    }
}

fn run_due(path: &Path, expected: &str) -> Check<()> {
    let lab = Lab::open(path, false, false)?;
    let timestamp = now()?;
    let due: Vec<_> = lab
        .index
        .servers
        .iter()
        .filter(|(_, v)| v.schedule.as_ref().is_some_and(|j| j.next <= timestamp))
        .map(|(s, _)| s.clone())
        .collect();
    drop(lab);
    for server in due {
        // Reload after each tick so a failed transaction can never
        // leak in-memory changes into another server's commit.
        let mut lab = Lab::open(path, false, false)?;
        if lab.index.lab != expected {
            return Err("scheduler lab changed");
        }
        let result = match lab.tick(&server) {
            Ok(value) => value,
            Err(error) => json!({"error":error}),
        };
        drop(lab);
        writeln!(io::stdout(), "{}", json!({"server":server,"result":result})).disk()?;
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub struct Backup {
    pub source: String,
    pub world: String,
    pub config: Configuration,
    pub archive: Blob,
    pub pinned: bool,
    pub label: String,
    pub scheduled: bool,
    // Set only by a successful two-launch restore rehearsal.
    pub proof: Option<String>,
}

impl Backup {
    pub fn signature(&self) -> Check<String> {
        digest(&(&self.source, &self.world, &self.config, &self.archive))
    }

    pub fn proven(&self) -> Check<bool> {
        Ok(self.proof.as_ref() == Some(&self.signature()?))
    }

    pub fn matches(&self, other: &Self) -> bool {
        self.source == other.source
            && self.world == other.world
            && self.config == other.config
            && self.archive.sha256 == other.archive.sha256
    }
}

#[derive(Serialize, Deserialize)]
pub struct Schedule {
    pub interval_seconds: u64,
    pub keep: usize,
    pub next: u64,
}

impl Lab {
    pub fn backup(&self, s: &str, b: &str) -> Check<&Backup> {
        self.index
            .backups
            .get(key(b)?)
            .filter(|v| v.source == s && v.archive.key == b)
            .ok_or(MISSING)
    }

    pub fn metadata(
        &mut self,
        s: &str,
        b: &str,
        label: Option<String>,
        pin: Option<bool>,
    ) -> Check<Value> {
        self.backup(s, b)?;
        let backup = self.index.backups.get_mut(b).ok_or(MISSING)?;
        if let Some(label) = label {
            if label.trim().is_empty() || label.len() > 100 || label.chars().any(char::is_control) {
                return Err("invalid backup label");
            }
            backup.label = label;
        }
        if let Some(pin) = pin {
            backup.pinned = pin;
        }
        self.commit()?;
        Ok(json!({"backup":b}))
    }

    pub fn schedule(&mut self, s: &str, interval: u64, keep: usize) -> Check<Value> {
        if interval != 0 && (!(60..=31_536_000).contains(&interval) || !(1..=1000).contains(&keep))
        {
            return Err("schedule requires 60–31536000 seconds and 1–1000 unpinned backups");
        }
        self.edit(s)?.schedule = if interval == 0 {
            None
        } else {
            Some(Schedule {
                interval_seconds: interval,
                keep,
                next: now()? + interval,
            })
        };
        self.commit()?;
        Ok(json!({"schedule":self.server(s)?.schedule}))
    }

    pub fn tick(&mut self, s: &str) -> Check<Value> {
        let server = self.server(s)?;
        let Some(job) = &server.schedule else {
            return Ok(json!({"disabled":true}));
        };
        if job.next > now()? {
            return Ok(json!({"next":job.next}));
        }
        let name = server
            .selected
            .clone()
            .unwrap_or_else(|| "Load Latest".into());
        self.capture(s, &name, true)
    }

    pub fn capture(&mut self, s: &str, name: &str, scheduled: bool) -> Check<Value> {
        let config = self.checked(s)?.config.clone();
        let (world, save) = self.save(s, name)?;
        let source = save.path(&self.dir(s)?)?;
        let vault = self.vault()?;
        let archive = stage(&source, &vault, Some(&save.sha256))?;
        archive.verify(&vault)?;
        let b = archive.key.clone();
        let backup = Backup {
            source: s.into(),
            world: world.into(),
            config,
            archive,
            pinned: false,
            label: world.into(),
            scheduled,
            proof: None,
        };
        self.index.backups.insert(b.clone(), backup);
        if scheduled {
            let job = self.edit(s)?.schedule.as_mut().ok_or(MISSING)?;
            job.next = now()? + job.interval_seconds;
        }
        self.commit()?;
        let pruned = if scheduled { self.prune(s, &b)? } else { 0 };
        Ok(json!({"backup":b,"pruned":pruned}))
    }

    // Keep at least one independently rehearsed copy for this exact source,
    // world and configuration. Pinned and manual copies never consume slots.
    fn prune(&mut self, s: &str, fresh: &str) -> Check<usize> {
        let keep = self.server(s)?.schedule.as_ref().ok_or(MISSING)?.keep;
        let vault = self.vault()?;
        let new = self.backup(s, fresh)?;
        new.archive.verify(&vault)?;
        let mut candidates = Vec::new();
        let mut proof = None;
        for (id, b) in &self.index.backups {
            if !b.matches(new) {
                continue;
            }
            if b.proven()? && b.archive.verify(&vault).is_ok() {
                proof = Some(id.clone());
            }
            if b.scheduled && !b.pinned && id != fresh {
                candidates.push(((b.archive.created, b.archive.subsec_nanos), id.clone()));
            }
        }
        let Some(proof) = proof else { return Ok(0) };
        candidates.sort_unstable_by(|a, b| b.cmp(a));
        let mut paths = Vec::new();
        for (_, id) in candidates.into_iter().skip(keep - 1) {
            if id == proof {
                continue;
            }
            let backup = self.backup(s, &id)?;
            paths.push(backup.archive.verify(&vault)?);
            self.index.backups.remove(&id);
        }
        self.commit()?;
        for path in &paths {
            fs::remove_file(path).disk()?;
        }
        Ok(paths.len())
    }
}
