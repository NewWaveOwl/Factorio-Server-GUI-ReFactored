use same_file::Handle;
use std::{
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, sync_channel},
    thread,
};

#[derive(Debug, PartialEq)]
pub enum Event {
    Loaded(PathBuf),
    AutoSave(PathBuf),
    Start(Option<PathBuf>),
    Finished(Option<Completed>),
    Failed,
}

#[derive(Debug, PartialEq)]
pub enum Completed {
    World(Handle),
    Rotation(String, Handle),
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

fn parse(line: &str) -> Option<Event> {
    let (time, msg) = line.trim_start().split_once(' ')?;
    let (s, ms) = time.split_once('.')?;
    if !digits(s) || !digits(ms) {
        return None;
    }
    if let Some(load) = msg.strip_prefix("Loading map ") {
        let (path, n) = load.strip_suffix(" bytes.")?.rsplit_once(": ")?;
        return digits(n).then(|| Event::Loaded(path.into()));
    }
    let (severity, rest) = msg.split_once(' ')?;
    let (loc, text) = rest.split_once(": ")?;
    let (file, line) = loc.split_once(".cpp:")?;
    if !digits(line) {
        return None;
    }
    match (severity, file, text) {
        ("Info", "AppManager", s) if s.starts_with("Saving to ") => {
            let slot = s
                .strip_prefix("Saving to _autosave")
                .and_then(|s| s.strip_suffix(" (blocking)."))
                .filter(|n| digits(n) && n.len() <= 10)
                .map(|n| PathBuf::from(format!("_autosave{n}.zip")));
            Some(Event::Start(slot))
        }
        ("Info", "ServerMultiplayerManager", s) => s
            .strip_prefix("Auto saving map as ")
            .map(|path| Event::AutoSave(path.into())),
        ("Info", "AppManagerStates", "Saving finished") => Some(Event::Finished(None)),
        (
            "Error" | "Info",
            "ScenarioSaver" | "ParallelScenarioSaver" | "AppManager" | "AppManagerStates",
            s,
        ) if [
            "Saving failed",
            "Saving scenario failed",
            "Saving map failed",
            "Saving game failed",
            "Failed to save",
        ]
        .iter()
        .any(|p| s.starts_with(p)) =>
        {
            Some(Event::Failed)
        }
        ("Info", "AppManager", s) => s
            .strip_prefix("Saving game as ")
            .map(|path| Event::Start(Some(path.into()))),
        _ => None,
    }
}

// Factorio replaces the loaded ZIP when the last player leaves. Pin its identity
// on the reader thread, before a delayed dashboard poll can see a different file.
#[derive(Default)]
enum AutoSave {
    #[default]
    Idle,
    Announced,
    Writing,
    Rotation(String),
}

impl AutoSave {
    fn observe(&mut self, event: &mut Event, world: &Path) {
        *self = match (&*self, event) {
            (_, Event::AutoSave(path)) if path == world => Self::Announced,
            (Self::Announced, Event::Start(Some(path))) if path == world => Self::Writing,
            (Self::Writing, Event::Finished(file)) => {
                *file = crate::publication::regular(world)
                    .ok()
                    .map(Completed::World);
                Self::Idle
            }
            (_, Event::Start(Some(path))) => path
                .to_str()
                .filter(|name| {
                    name.strip_prefix("_autosave")
                        .and_then(|n| n.strip_suffix(".zip"))
                        .is_some_and(digits)
                })
                .map_or(Self::Idle, |name| Self::Rotation(name.to_owned())),
            (Self::Rotation(name), Event::Finished(file)) => {
                *file = world
                    .parent()
                    .and_then(|dir| crate::publication::regular(&dir.join(name)).ok())
                    .map(|handle| Completed::Rotation(name.clone(), handle));
                Self::Idle
            }
            _ => Self::Idle,
        };
    }
}

// A separate reader per child prevents output from crossing generations.
// Fail closed on overflow or truncated lines, and continue draining the pipe.
pub fn listen(
    reader: impl Read + Send + 'static,
    logs: crate::logs::Logs,
    filter: crate::logs::Filter,
    expected: PathBuf,
) -> Receiver<Event> {
    let (tx, rx) = sync_channel(128);
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        let mut loaded = false;
        let mut auto = AutoSave::default();
        loop {
            line.clear();
            if reader
                .by_ref()
                .take(65536)
                .read_until(b'\n', &mut line)
                .is_err()
                || !line.ends_with(b"\n")
            {
                break;
            }
            if let Ok(s) = std::str::from_utf8(&line) {
                let text = s.trim_end();
                if let Some(mut event) = parse(text) {
                    // End subscriptions at the source, even if the owner is idle.
                    if let Event::Loaded(path) = &event {
                        if loaded || *path != expected {
                            logs.close();
                            let _ = tx.try_send(event);
                            break;
                        }
                        loaded = true;
                    }
                    if loaded {
                        auto.observe(&mut event, &expected);
                    }
                    if tx.try_send(event).is_err() {
                        break;
                    }
                }
                logs.push(filter.line(text));
            }
        }
        logs.close();
        drop(tx);
        let _ = io::copy(&mut reader, &mut io::sink());
    });
    rx
}

#[derive(Default)]
pub struct Tracker {
    active: u32,
    matched: bool,
    pub replacement: Option<Handle>,
    pub rotation: Option<(String, Handle)>,
}

impl Tracker {
    pub fn event(&mut self, event: Event, target: Option<&std::path::Path>) -> io::Result<bool> {
        match event {
            Event::Loaded(_) => return Err(io::Error::other("world changed")),
            Event::AutoSave(_) => {}
            Event::Start(path) => {
                self.active += 1;
                self.matched = self.active == 1 && target.is_some() && path.as_deref() == target;
                if target.is_some() && !self.matched {
                    return Err(io::Error::other("unrelated or overlapping save"));
                }
            }
            Event::Failed | Event::Finished(_) => {
                let failed = event == Event::Failed;
                if self.active == 1
                    && let Event::Finished(Some(file)) = event
                {
                    match file {
                        Completed::World(handle) => {
                            self.replacement = Some(handle);
                            self.rotation = None;
                        }
                        Completed::Rotation(name, handle) => self.rotation = Some((name, handle)),
                    }
                }
                self.active = self.active.saturating_sub(1);
                let matched = std::mem::take(&mut self.matched);
                if target.is_some() && (failed || !matched) {
                    return Err(io::Error::other("failed or ambiguous save"));
                }
                return Ok(matched);
            }
        }
        Ok(false)
    }

    pub fn idle(&self) -> bool {
        self.active == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_loaded_worlds_complete_auto_save_can_refresh_ownership() {
        let temp = tempfile::tempdir().unwrap();
        let world = temp.path().join("World.zip");
        std::fs::write(&world, []).unwrap();
        for (notice, start, success) in [
            (&world, &world, true),
            (&world, &PathBuf::from("other.zip"), false),
            (&PathBuf::from("other.zip"), &world, false),
        ] {
            let mut auto = AutoSave::default();
            auto.observe(&mut Event::AutoSave(notice.clone()), &world);
            auto.observe(&mut Event::Start(Some(start.clone())), &world);
            let mut finish = Event::Finished(None);
            auto.observe(&mut finish, &world);
            assert_eq!(matches!(finish, Event::Finished(Some(_))), success);
        }
    }

    #[test]
    fn rejects_chat_autosaves_and_overlaps() {
        for line in [
            "[CHAT] 4.22 Info ServerMultiplayerManager.cpp:1230: Auto saving map as new.zip",
            "[CHAT] 4.22 Info AppManagerStates.cpp:9: Saving finished",
            "4.2 Info AppManagerStates.cpp:x: Saving finished",
            "1.0 Info AppManagerStates.cpp:12: Saving finished lol",
        ] {
            assert!(parse(line).is_none());
        }
        let mut tracker = Tracker::default();
        let target = Some(std::path::Path::new("new.zip"));
        tracker
            .event(
                parse("4.21 Info AppManager.cpp:437: Saving game as new.zip").unwrap(),
                target,
            )
            .unwrap();
        assert!(
            tracker
                .event(
                    parse("4.22 Info AppManager.cpp:4: Saving to auto.zip").unwrap(),
                    target
                )
                .is_err()
        );
        assert!(tracker.event(Event::Finished(None), target).is_err());
        assert!(!tracker.idle());
        assert!(!tracker.event(Event::Finished(None), None).unwrap());
        assert!(tracker.idle());
        assert!(
            tracker
                .event(Event::Start(Some("old.zip".into())), target)
                .is_err()
        );
    }
}
