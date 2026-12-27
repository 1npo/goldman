//! What the running server knows about itself, shared by the API and its loops: the
//! job history, the health of the webhook loop, the schedule (which a client can
//! change), and the server's log.

use std::collections::VecDeque;
use std::io::{BufRead, Write as _};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::{self, error::TryRecvError};

use super::schedule::{self, History, Schedule};
use crate::config::edit::inline;
use crate::error::{Error, Result};
use crate::system::Fs;

/// Everything in this module, as the API holds it.
#[derive(Clone, Default)]
pub struct Runtime {
    pub history: History,
    pub health: Health,
    pub schedule: ScheduleControl,
    /// The server's log; `None` in tests that don't look at it.
    pub log: Option<Arc<LogBook>>,
    /// Who calls and who is connected.
    pub clients: super::clients::Clients,
    pub facts: Arc<ServerFacts>,
}

/// What doesn't change while the server runs: the machine, the process, and its files.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ServerFacts {
    pub hostname: Option<String>,
    pub os: String,
    pub arch: String,
    pub pid: u32,
    pub started_at: Option<Timestamp>,
    /// The IANA name of the zone the schedule runs in.
    pub time_zone: Option<String>,
    /// Where it listens.
    pub address: Option<SocketAddr>,
    pub data_dir: PathBuf,
    /// The log `GET /logs` reads; absent when none is kept.
    pub log_file: Option<PathBuf>,
}

// --- The webhook loop's health ---------------------------------------------------

/// How the webhook loop is doing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum WebhookState {
    /// The server runs no webhook loop.
    Off,
    /// Started; no pull has answered yet.
    Starting,
    /// The last pull worked.
    Running { since: Timestamp },
    /// Pulls fail in a way that may pass; the loop keeps trying.
    Retrying {
        message: String,
        failures: u32,
        since: Timestamp,
    },
    /// The loop has ended: webhooks are not received until the server restarts.
    Stopped { message: String, since: Timestamp },
}

/// Failed pulls in a row before clients are warned: a single network blip is not news.
const WARN_AFTER_FAILURES: u32 = 3;

/// The webhook loop's state, set by the loop and read by the API.
#[derive(Clone)]
pub struct Health(Arc<Mutex<WebhookState>>);

impl Default for Health {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(WebhookState::Off)))
    }
}

impl Health {
    #[must_use]
    pub fn webhooks(&self) -> WebhookState {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set(&self, state: WebhookState) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }

    /// A pull worked. Says so in the log when it ends a run of failures.
    pub fn pulled(&self, now: Timestamp) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match &*state {
            WebhookState::Running { .. } => {}
            WebhookState::Retrying { failures, .. } => {
                tracing::info!(
                    "Pub/Sub answers again after {failures} failed pull{}",
                    if *failures == 1 { "" } else { "s" }
                );
                *state = WebhookState::Running { since: now };
            }
            _ => *state = WebhookState::Running { since: now },
        }
    }

    /// A pull failed in a way that may pass.
    pub fn pull_failed(&self, message: &str, now: Timestamp) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *state = match &*state {
            WebhookState::Retrying {
                failures, since, ..
            } => WebhookState::Retrying {
                message: message.to_owned(),
                failures: failures + 1,
                since: *since,
            },
            _ => WebhookState::Retrying {
                message: message.to_owned(),
                failures: 1,
                since: now,
            },
        };
    }

    /// What clients should be told, if anything is wrong.
    #[must_use]
    pub fn warning(&self) -> Option<String> {
        match self.webhooks() {
            WebhookState::Stopped { message, since } => Some(format!(
                "the server's webhook loop stopped at {since}: {message}. Webhooks are not \
                 received (scheduled syncs still run) until the server restarts"
            )),
            WebhookState::Retrying {
                message,
                failures,
                since,
            } if failures >= WARN_AFTER_FAILURES => Some(format!(
                "the server cannot pull webhooks from Pub/Sub ({failures} failures since \
                 {since}): {message}"
            )),
            _ => None,
        }
    }
}

// --- The schedule ----------------------------------------------------------------

/// One `[schedule]` key as a client sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleEntry {
    pub key: String,
    /// As set, or the default.
    pub value: String,
    /// `value` is the default: the key is not in `config.toml`.
    pub default: bool,
    /// When the job this key times runs next; none when it is off.
    pub next: Option<Timestamp>,
}

struct Control {
    table: toml::Table,
    tz: TimeZone,
    /// The configuration file, which changes are written to.
    file: Option<(Arc<dyn Fs>, PathBuf)>,
    /// A schedule the scheduler has yet to put in force.
    pending: Option<Schedule>,
}

/// The server's `[schedule]`, which a client can read and change.
#[derive(Clone)]
pub struct ScheduleControl(Arc<Mutex<Control>>);

impl Default for ScheduleControl {
    fn default() -> Self {
        Self::new(toml::Table::new(), TimeZone::UTC, None)
    }
}

impl ScheduleControl {
    /// `table` is `[schedule]` as loaded; `file` is where changes are saved.
    #[must_use]
    pub fn new(table: toml::Table, tz: TimeZone, file: Option<(Arc<dyn Fs>, PathBuf)>) -> Self {
        Self(Arc::new(Mutex::new(Control {
            table,
            tz,
            file,
            pending: None,
        })))
    }

    /// Every key, its value, and when its job runs next after `now`.
    #[must_use]
    pub fn entries(&self, now: Timestamp) -> Vec<ScheduleEntry> {
        let control = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let schedule = Schedule::from_table(&control.table).unwrap_or_default();
        let after = now.to_zoned_datetime(control.tz.clone());
        schedule::KEYS
            .iter()
            .map(|&key| {
                let set = control.table.get(key);
                let value = set.map_or_else(
                    || schedule::default_value(key).unwrap_or_default().to_owned(),
                    |v| v.as_str().map_or_else(|| inline(v), str::to_owned),
                );
                let next = schedule::job_of(key)
                    .and_then(|job| schedule.next(job, &after))
                    .map(|at| at.timestamp());
                ScheduleEntry {
                    key: key.to_owned(),
                    value,
                    default: set.is_none(),
                    next,
                }
            })
            .collect()
    }

    /// Sets `key` (or, with `None`, puts it back to its default), saves it in the
    /// configuration file, and hands the new schedule to the scheduler.
    pub fn set(&self, key: &str, value: Option<&str>) -> Result<()> {
        if !schedule::KEYS.contains(&key) {
            return Err(Error::Invalid(format!(
                "schedule.{key} is not a known key; the keys are {}",
                schedule::KEYS.join(", ")
            )));
        }
        let mut control = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut table = control.table.clone();
        let value = value.map(|v| schedule::value_for(key, v));
        match &value {
            Some(v) => {
                table.insert(key.to_owned(), v.clone());
            }
            None => {
                table.remove(key);
            }
        }
        let schedule = Schedule::from_table(&table).map_err(|e| match e {
            Error::Config(m) => Error::Invalid(m),
            e => e,
        })?;
        if let Some((fs, path)) = &control.file {
            let text = match fs.read_to_string(path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => {
                    return Err(Error::Config(format!(
                        "Cannot read {}: {e}",
                        path.display()
                    )));
                }
            };
            let text = crate::config::edit::set_key(&text, "schedule", key, value.as_ref())?;
            fs.write_private(path, text.as_bytes())
                .map_err(|e| Error::Config(format!("Cannot write {}: {e}", path.display())))?;
        }
        tracing::info!(
            "schedule.{key} is now {}",
            value
                .as_ref()
                .map_or_else(|| "its default".to_owned(), inline)
        );
        control.table = table;
        control.pending = Some(schedule);
        Ok(())
    }

    /// A schedule changed since the last call, for the scheduler to put in force.
    #[must_use]
    pub fn take_pending(&self) -> Option<Schedule> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending
            .take()
    }
}

// --- The log ---------------------------------------------------------------------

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
