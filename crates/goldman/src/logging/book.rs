//! The log book: the server's and the app's kept log lines, which can be read back and
//! followed.

use std::collections::VecDeque;
use std::io::{BufRead, Write as _};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::{self, error::TryRecvError};

/// One line of the server's log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub time: Timestamp,
    /// `ERROR`, `WARNING`, `INFO`, or `DEBUG`.
    pub level: String,
    pub message: String,
}

/// How severe a level is: higher is worse. Unknown levels count as `INFO`.
#[must_use]
pub fn severity(level: &str) -> u8 {
    match level {
        "DEBUG" => 0,
        "WARNING" => 2,
        "ERROR" => 3,
        _ => 1,
    }
}

/// Where log lines are kept: one JSON object per line.
pub trait LogStore: Send + Sync {
    fn append(&self, line: &str);
    /// Every kept line, oldest first.
    fn lines(&self) -> Vec<String>;
}

/// The server's log, kept so clients can read it (`GET /logs`).
pub struct LogBook {
    store: Box<dyn LogStore>,
    /// Hands each new entry to those who follow the log.
    new: broadcast::Sender<LogEntry>,
    /// Held while an entry is kept and handed on, and while a follower starts, so that a
    /// follower gets every entry once: with those kept so far, or as a new one.
    turn: Mutex<()>,
}

/// How many entries a follower may fall behind before it misses some.
const BACKLOG: usize = 2048;

impl LogBook {
    #[must_use]
    pub fn new(store: Box<dyn LogStore>) -> Self {
        Self {
            store,
            new: broadcast::channel(BACKLOG).0,
            turn: Mutex::new(()),
        }
    }

    pub fn record(&self, entry: &LogEntry) {
        let line = serde_json::to_string(entry).expect("a log entry is JSON");
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        self.store.append(&line);
        let _ = self.new.send(entry.clone()); // an error is that nobody follows
    }

    /// The newest `limit` entries at `min_level` or worse, oldest first, and every one
    /// after them.
    #[must_use]
    pub fn follow(&self, limit: usize, min_level: &str) -> (Vec<LogEntry>, LogTail) {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let tail = LogTail {
            new: self.new.subscribe(),
            floor: severity(min_level),
        };
        (self.query(limit, min_level, None, None), tail)
    }

    /// The newest `limit` entries at `min_level` or worse, from `since` to `until` (both
    /// included), oldest first.
    #[must_use]
    pub fn query(
        &self,
        limit: usize,
        min_level: &str,
        since: Option<Timestamp>,
        until: Option<Timestamp>,
    ) -> Vec<LogEntry> {
        let floor = severity(min_level);
        let mut kept: VecDeque<LogEntry> = VecDeque::new();
        for line in self.store.lines() {
            let Ok(entry) = serde_json::from_str::<LogEntry>(&line) else {
                continue;
            };
            if severity(&entry.level) < floor
                || since.is_some_and(|s| entry.time < s)
                || until.is_some_and(|u| entry.time > u)
            {
                continue;
            }
            if kept.len() == limit {
                kept.pop_front();
            }
            kept.push_back(entry);
        }
        kept.into()
    }
}

/// The entries a follower has yet to read.
pub struct LogTail {
    new: broadcast::Receiver<LogEntry>,
    floor: u8,
}

/// What came since a follower last looked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewEntries {
    pub entries: Vec<LogEntry>,
    /// How many came too fast to be kept for this follower, at any level.
    pub missed: u64,
}

impl NewEntries {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.missed == 0
    }
}

impl LogTail {
    /// Everything that has come, without waiting.
    pub fn take(&mut self) -> NewEntries {
        let mut found = NewEntries::default();
        loop {
            match self.new.try_recv() {
                Ok(entry) if severity(&entry.level) >= self.floor => found.entries.push(entry),
                Ok(_) => {}
                Err(TryRecvError::Lagged(n)) => found.missed += n,
                Err(TryRecvError::Empty | TryRecvError::Closed) => return found,
            }
        }
    }
}

/// The newest lines, in memory: the app's own log, which lasts as long as it runs.
pub struct RecentLog {
    lines: Mutex<VecDeque<String>>,
    kept: usize,
}

impl RecentLog {
    #[must_use]
    pub fn new(kept: usize) -> Self {
        Self {
            lines: Mutex::default(),
            kept,
        }
    }
}

impl LogStore for RecentLog {
    fn append(&self, line: &str) {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() >= self.kept {
            lines.pop_front();
        }
        lines.push_back(line.to_owned());
    }

    fn lines(&self) -> Vec<String> {
        let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines.iter().cloned().collect()
    }
}

/// The log in `server.jsonl` in a folder, moved to `server.1.jsonl` when it passes
/// `max_bytes`, so at most two files' worth is kept.
pub struct FileLog {
    dir: PathBuf,
    max_bytes: u64,
    lock: Mutex<()>,
}

impl FileLog {
    /// About 8 MiB of log in all.
    pub const DEFAULT_MAX_BYTES: u64 = 4 * 1024 * 1024;

    #[must_use]
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self {
            dir,
            max_bytes,
            lock: Mutex::new(()),
        }
    }

    fn current(&self) -> PathBuf {
        self.dir.join("server.jsonl")
    }

    fn previous(&self) -> PathBuf {
        self.dir.join("server.1.jsonl")
    }
}

impl LogStore for FileLog {
    fn append(&self, line: &str) {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        // Errors here can't be logged (that would come back here), so they are dropped;
        // stderr still has the line.
        let _ = crate::system::create_private_dir(&self.dir);
        let current = self.current();
        if std::fs::metadata(&current).is_ok_and(|m| m.len() >= self.max_bytes) {
            let _ = std::fs::rename(&current, self.previous());
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if let Ok(mut file) = options.open(&current) {
            let _ = writeln!(file, "{line}");
        }
    }

    fn lines(&self) -> Vec<String> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut lines = Vec::new();
        for path in [self.previous(), self.current()] {
            if let Ok(file) = std::fs::File::open(&path) {
                lines.extend(std::io::BufReader::new(file).lines().map_while(Result::ok));
            }
        }
        lines
    }
}
