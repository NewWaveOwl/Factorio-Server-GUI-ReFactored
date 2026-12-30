//! A cursor stays on one game generation. Slow readers lose old lines without
//! back-pressuring the child, the lifecycle queue or other readers.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

const CAPACITY: usize = 256;

#[derive(Default)]
struct Buffer {
    lines: VecDeque<Arc<str>>,
    next: u64,
    closed: bool,
}

type Shared = Arc<Mutex<Buffer>>;

pub struct LogCursor {
    shared: Shared,
    next: u64,
}

pub struct Batch {
    pub missed: u64,
    pub lines: Vec<Arc<str>>,
    pub closed: bool,
}

impl LogCursor {
    /// A nonzero missed count tells clients to show a gap before these lines.
    pub fn read(&mut self) -> Batch {
        let buffer = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let first = buffer.next - buffer.lines.len() as u64;
        let missed = first.saturating_sub(self.next);
        let start = self.next.saturating_sub(first) as usize;
        self.next = buffer.next;
        Batch {
            missed,
            lines: buffer.lines.iter().skip(start).cloned().collect(),
            closed: buffer.closed,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Logs(Shared);

impl Logs {
    pub fn tail(&self, n: usize) -> LogCursor {
        let buffer = self.0.lock().unwrap_or_else(|e| e.into_inner());
        LogCursor {
            shared: self.0.clone(),
            next: buffer.next - n.min(buffer.lines.len()) as u64,
        }
    }

    pub fn push(&self, line: String) {
        let line = Arc::from(line);
        let mut buffer = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if buffer.lines.len() == CAPACITY {
            buffer.lines.pop_front();
        }
        buffer.lines.push_back(line);
        buffer.next += 1;
    }

    pub fn close(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
    }
}

#[derive(Clone)]
pub(crate) struct Filter {
    secrets: [Arc<str>; 2],
}

impl Filter {
    pub fn new(rcon: &str, join: &str) -> Self {
        Self {
            secrets: [rcon.into(), join.into()],
        }
    }

    pub fn line(&self, line: &str) -> String {
        if line.len() > 2048
            || line.chars().any(char::is_control)
            || self
                .secrets
                .iter()
                .any(|s| !s.is_empty() && line.contains(s.as_ref()))
        {
            return "[redacted]".into();
        }
        let lower = line.to_ascii_lowercase();
        if [
            "password",
            "secret",
            "token",
            "authorization",
            "cookie",
            "api_key",
            "api-key",
            "rcon-bind",
            "program arguments",
            "\\",
            "/",
        ]
        .iter()
        .any(|s| lower.contains(s))
        {
            return "[redacted]".into();
        }
        line.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_tail_reports_gaps_and_closes() {
        let log = Logs::default();
        let mut slow = log.tail(0);
        for i in 0..CAPACITY + 3 {
            log.push(i.to_string());
        }
        let batch = slow.read();
        assert_eq!(batch.missed, 3);
        assert_eq!(batch.lines.len(), CAPACITY);
        assert_eq!(log.tail(2).read().lines.len(), 2);
        log.close();
        let last = slow.read();
        assert!(last.closed && last.lines.is_empty());
    }

    #[test]
    fn hides_credentials_paths_and_terminal_controls() {
        let filter = Filter::new("dummy-console", "dummy-game");
        for value in [
            "secret text",
            "Token=123",
            "C:\\work",
            "/tmp/private",
            "x dummy-game",
            "dummy-console",
            "\x1b[2J",
        ] {
            assert_eq!(filter.line(value), "[redacted]");
        }
    }
}
