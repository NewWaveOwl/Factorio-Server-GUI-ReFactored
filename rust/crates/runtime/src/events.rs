use std::{
    io::{self, BufRead, BufReader, Read},
    path::PathBuf,
    sync::mpsc::{Receiver, sync_channel},
    thread,
};

#[derive(Debug, PartialEq)]
pub enum Event {
    Loaded(PathBuf),
    Start(Option<PathBuf>),
    Finished,
    Failed,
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
        ("Info", "AppManager", s) if s.starts_with("Saving to ") => Some(Event::Start(None)),
        ("Info", "AppManagerStates", "Saving finished") => Some(Event::Finished),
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
                if let Some(event) = parse(text) {
                    // End subscriptions at the source, even if the owner is idle.
                    if let Event::Loaded(path) = &event {
                        if loaded || *path != expected {
                            logs.close();
                            let _ = tx.try_send(event);
                            break;
                        }
                        loaded = true;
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
}

impl Tracker {
    pub fn event(&mut self, event: Event, target: Option<&std::path::Path>) -> io::Result<bool> {
        match event {
            Event::Loaded(_) => return Err(io::Error::other("world changed")),
            Event::Start(path) => {
                self.active += 1;
                self.matched = self.active == 1 && target.is_some() && path.as_deref() == target;
                if target.is_some() && !self.matched {
                    return Err(io::Error::other("unrelated or overlapping save"));
                }
            }
            Event::Failed | Event::Finished => {
                self.active = self.active.saturating_sub(1);
                let matched = std::mem::take(&mut self.matched);
                if target.is_some() && (event == Event::Failed || !matched) {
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
    fn rejects_chat_autosaves_and_overlaps() {
        for line in [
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
        assert!(tracker.event(Event::Finished, target).is_err());
        assert!(!tracker.idle());
        assert!(!tracker.event(Event::Finished, None).unwrap());
        assert!(tracker.idle());
        assert!(
            tracker
                .event(Event::Start(Some("old.zip".into())), target)
                .is_err()
        );
    }
}
