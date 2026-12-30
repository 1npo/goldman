//! What the running server knows about itself, shared by the API and its loops: the
//! job history, the health of the webhook loop, the schedule (which a client can
//! change), and the server's log book.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use super::schedule::{self, History, Schedule};
use crate::config::edit::inline;
use crate::doctor::{Check, Status};
use crate::error::{Error, Result};
use crate::logging::LogBook;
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

impl WebhookState {
    /// The doctor's check of the loop: running, retrying, or stopped.
    #[must_use]
    pub fn check(&self) -> Check {
        const NAME: &str = "webhook loop";
        match self {
            Self::Off => Check::new(NAME, Status::Skip, "the server runs no webhook loop"),
            Self::Starting => Check::new(NAME, Status::Ok, "starting; no pull has answered yet"),
            Self::Running { since } => {
                Check::new(NAME, Status::Ok, format!("pulling since {since}"))
            }
            Self::Retrying {
                message,
                failures,
                since,
            } => Check::new(
                NAME,
                if *failures >= 3 {
                    Status::Fail
                } else {
                    Status::Warn
                },
                format!("{failures} failed pulls since {since}: {message}"),
            ),
            Self::Stopped { message, since } => Check::new(
                NAME,
                Status::Fail,
                format!("stopped at {since}: {message}; restart the server after fixing it"),
            ),
        }
    }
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
