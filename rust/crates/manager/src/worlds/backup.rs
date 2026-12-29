use super::store::*;
use crate::inspect::Check;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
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
        // Rehearsals from before the executable version check cannot authorize deletion.
        digest(&(
            "version-checked-v1",
            &self.source,
            &self.world,
            &self.config,
            &self.archive,
        ))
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
    // A valid hash alone cannot distinguish a recovery copy from a second
    // directory entry for the live save. Retired sources can still have backups.
    pub(super) fn independent_copy(&self, backup: &Backup, vault: &Path) -> Check<PathBuf> {
        let path = backup.archive.verify(vault)?;
        if let Some(server) = self.index.servers.get(&backup.source) {
            for (name, live) in &server.saves {
                if (name == &backup.world || live.sha256 == backup.archive.sha256)
                    && same_file::is_same_file(&path, live.path(&self.dir(&backup.source)?)?)
                        .disk()?
                {
                    return Err("backup aliases live save");
                }
            }
        }
        Ok(path)
    }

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
        let archive = Blob::plan(&source, Some(&save.sha256))?;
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
        self.commit_archive(&self.backup(s, &b)?.archive, &source, &vault)?;
        if !scheduled {
            return Ok(json!({"backup":b,"pruned":0}));
        }
        // From here on the backup and the next due time are durable. A
        // cleanup warning must not make the caller retry the capture.
        let mut report = Retention::default();
        if let Err(error) = self.prune(s, &b, &mut report) {
            report.error = Some(error);
        }
        Ok(json!({"backup":b,"pruned":report.pruned,"retention":report}))
    }

    // Keep at least one independently rehearsed copy for this exact source,
    // world and configuration. Pinned and manual copies never consume slots.
    fn prune(&mut self, s: &str, fresh: &str, report: &mut Retention) -> Check<()> {
        let keep = self.server(s)?.schedule.as_ref().ok_or(MISSING)?.keep;
        let vault = self.vault()?;
        let new = self.backup(s, fresh)?;
        self.independent_copy(new, &vault)?;
        let mut candidates = Vec::new();
        let mut proof = None;
        for (id, b) in &self.index.backups {
            if id == fresh || !b.matches(new) {
                continue;
            }
            let Ok(path) = self.independent_copy(b, &vault) else {
                report.damaged.push(id.clone());
                continue;
            };
            if b.proven()? && (proof.is_none() || b.pinned || !b.scheduled) {
                proof = Some((id.clone(), path.clone()));
            }
            if b.scheduled && !b.pinned {
                candidates.push((
                    (b.archive.created, b.archive.subsec_nanos),
                    id.clone(),
                    path,
                ));
            }
        }
        let Some((proof, protected)) = proof else {
            return Ok(());
        };
        candidates.sort_unstable_by(|a, b| b.cmp(a));
        let mut paths = Vec::new();
        for (_, id, path) in candidates.into_iter().skip(keep - 1) {
            if id == proof || same_file::is_same_file(&path, &protected).disk()? {
                continue;
            }
            paths.push((id.clone(), path));
            self.index.backups.remove(&id);
        }
        if paths.is_empty() {
            return Ok(());
        }
        self.independent_copy(self.backup(s, &proof)?, &vault)?;
        self.commit()?;
        report.pruned = paths.len();
        for (id, path) in paths {
            if fs::remove_file(path).is_err() {
                report.orphans.push(id);
            }
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
struct Retention {
    pruned: usize,
    damaged: Vec<String>,
    orphans: Vec<String>,
    error: Option<&'static str>,
}
