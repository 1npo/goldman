//! The scheduler: which job is due when, and the history of what ran.
//!
//! `[schedule]` in `config.toml` replaces all of the old systemd timers. Defaults are
//! today's timers. Every value is a local time `"HH:MM"` (in the configured time zone),
//! or `"off"`:
//!
//! | key | default | meaning |
//! |---|---|---|
//! | `sync-every-hours` | 4 | sync at hours 0, N, 2N, ... (1 to 24) |
//! | `sync-minute` | 15 | the minute of those hours |
//! | `refresh` | `"06:45"` | ask Plaid to refresh, then sync |
//! | `report-daily` | `"07:00"` | every day |
//! | `report-weekly` | `"07:05"` | every Monday |
//! | `report-monthly` | `"07:10"` | the 1st of each month |
//! | `report-quarterly` | `"07:15"` | the 1st of January, April, July, October |
//! | `report-annual` | `"07:20"` | the 1st of January |
//! | `backup` | `"03:30"` | every day |
//!
//! A run missed while the server was down is not made up (the old timers did); the
//! next scheduled time runs. A job that fails with a retryable error (a locked password
//! store, say) is tried again with backoff until its next scheduled time.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use serde::Serialize;

use crate::error::{Error, Result};

#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    Daily,
    Weekly,
    Monthly,
    Quarterly,
    Annual,
}

impl ReportKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Quarterly => "quarterly",
            Self::Annual => "annual",
        }
    }
}

/// Something the scheduler runs.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Job {
    /// Sync every Item, then classify and check alerts.
    Sync,
    /// Ask Plaid to refresh, wait, then sync.
    Refresh,
    Report(ReportKind),
    Backup,
}

impl Job {
    /// `sync`, `refresh`, `report-daily`, `backup`, ...
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Sync => "sync".to_owned(),
            Self::Refresh => "refresh".to_owned(),
            Self::Report(kind) => format!("report-{}", kind.as_str()),
            Self::Backup => "backup".to_owned(),
        }
    }
}

/// When a job fires.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Trigger {
    /// At `minute` past each hour divisible by `hours`.
    EveryHours {
        hours: i8,
        minute: i8,
    },
    Daily(Time),
    Weekly(Time),
    Monthly(Time),
    Quarterly(Time),
    Annual(Time),
}

impl Trigger {
    /// The first time after `after` that this trigger fires.
    fn next_after(self, after: &ZonedDateTime) -> Option<ZonedDateTime> {
        let tz = after.time_zone();
        let start = after.date();
        for offset in 0..=400 {
            let date = start.checked_add(jiff::Span::new().days(offset)).ok()?;
            let mut times = self.times_on(date);
            times.sort();
            for time in times {
                let Ok(at) = date.to_datetime(time).to_zoned_datetime(tz.clone()) else {
                    continue;
                };
                if at.timestamp() > after.timestamp() {
                    return Some(at);
                }
            }
        }
        None
    }

    fn times_on(self, date: Date) -> Vec<Time> {
        let at = |t: Time, yes: bool| if yes { vec![t] } else { Vec::new() };
        match self {
            Self::EveryHours { hours, minute } => (0..24)
                .filter(|h| h % hours == 0)
                .map(|h| Time::constant(h, minute, 0, 0))
                .collect(),
            Self::Daily(t) => vec![t],
            Self::Weekly(t) => at(t, date.weekday() == jiff::civil::Weekday::Monday),
            Self::Monthly(t) => at(t, date.day() == 1),
            Self::Quarterly(t) => at(t, date.day() == 1 && matches!(date.month(), 1 | 4 | 7 | 10)),
            Self::Annual(t) => at(t, date.day() == 1 && date.month() == 1),
        }
    }
}

/// The jobs and when each fires.
#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    triggers: BTreeMap<Job, Trigger>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self::from_table(&toml::Table::new()).expect("the defaults are valid")
    }
}

impl Schedule {
    /// Reads `[schedule]`; every problem is reported together.
    pub fn from_table(table: &toml::Table) -> Result<Self> {
        let mut errors = Vec::new();
        for key in table.keys() {
            if !KEYS.contains(&key.as_str()) {
                errors.push(format!("schedule.{key} is not a known key"));
            }
        }
        let hours = int(table, "sync-every-hours", 4, 1, 24, &mut errors);
        let minute = int(table, "sync-minute", 15, 0, 59, &mut errors);
        let mut triggers = BTreeMap::new();
        triggers.insert(
            Job::Sync,
            Trigger::EveryHours {
                hours: i8::try_from(hours).unwrap_or(4),
                minute: i8::try_from(minute).unwrap_or(15),
            },
        );
        let timed: [Timed; 7] = [
            ("refresh", "06:45", Job::Refresh, Trigger::Daily),
            (
                "report-daily",
                "07:00",
                Job::Report(ReportKind::Daily),
                Trigger::Daily,
            ),
            (
                "report-weekly",
                "07:05",
                Job::Report(ReportKind::Weekly),
                Trigger::Weekly,
            ),
            (
                "report-monthly",
                "07:10",
                Job::Report(ReportKind::Monthly),
                Trigger::Monthly,
            ),
            (
                "report-quarterly",
                "07:15",
                Job::Report(ReportKind::Quarterly),
                Trigger::Quarterly,
            ),
            (
                "report-annual",
                "07:20",
                Job::Report(ReportKind::Annual),
                Trigger::Annual,
            ),
            ("backup", "03:30", Job::Backup, Trigger::Daily),
        ];
        for (key, default, job, make) in timed {
            match clock_time(table, key, default) {
                Ok(Some(time)) => {
                    triggers.insert(job, make(time));
                }
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
        }
        if errors.is_empty() {
            Ok(Self { triggers })
        } else {
            Err(Error::Config(errors.join("\n")))
        }
    }

    /// The jobs that are scheduled at all.
    #[must_use]
    pub fn jobs(&self) -> Vec<Job> {
        self.triggers.keys().copied().collect()
    }

    /// The next time `job` is due after `after`.
    #[must_use]
    pub fn next(&self, job: Job, after: &ZonedDateTime) -> Option<ZonedDateTime> {
        self.triggers.get(&job)?.next_after(after)
    }
}

/// A `[schedule]` key, its default time, the job it starts, and how it repeats.
type Timed = (&'static str, &'static str, Job, fn(Time) -> Trigger);

const KEYS: [&str; 9] = [
    "sync-every-hours",
    "sync-minute",
    "refresh",
    "report-daily",
    "report-weekly",
    "report-monthly",
    "report-quarterly",
    "report-annual",
    "backup",
];

fn int(
    table: &toml::Table,
    key: &str,
    default: i64,
    min: i64,
    max: i64,
    errors: &mut Vec<String>,
) -> i64 {
    match table.get(key) {
        None => default,
        Some(toml::Value::Integer(n)) if (min..=max).contains(n) => *n,
        Some(_) => {
            errors.push(format!(
                "schedule.{key} must be a whole number from {min} to {max}"
            ));
            default
        }
    }
}

fn clock_time(
    table: &toml::Table,
    key: &str,
    default: &str,
) -> std::result::Result<Option<Time>, String> {
    let text = match table.get(key) {
        None => default,
        Some(toml::Value::String(s)) => s.as_str(),
        Some(_) => return Err(format!("schedule.{key} must be \"HH:MM\" or \"off\"")),
    };
    if text == "off" {
        return Ok(None);
    }
    let bad = || format!("schedule.{key} must be \"HH:MM\" or \"off\", not \"{text}\"");
    let (h, m) = text.split_once(':').ok_or_else(bad)?;
    let digits = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || !digits(m) {
        return Err(bad());
    }
    let (h, m): (i8, i8) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return Err(bad());
    }
    Ok(Some(Time::constant(h, m, 0, 0)))
}

// --- Running ---------------------------------------------------------------------

/// How a run of a job ended.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum JobResult {
    Done(String),
    /// Failed for good this time.
    Failed(String),
    /// Failed in a way that may pass (a locked password store, Plaid down): try again.
    Retry(String),
}

/// Does the work of a job.
pub trait JobRunner: Send + Sync {
    fn run(&self, job: Job) -> JobResult;
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Ok,
    Failed,
    /// Failed; will be tried again.
    Retrying,
}

/// One run of a job, as the API shows it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct JobRun {
    pub job: String,
    pub started_at: Timestamp,
    pub finished_at: Timestamp,
    pub status: RunStatus,
    pub message: String,
}

const HISTORY: usize = 100;

/// The newest runs, kept in memory.
#[derive(Clone, Default)]
pub struct History(Arc<Mutex<VecDeque<JobRun>>>);

impl History {
    pub fn record(&self, run: JobRun) {
        let mut runs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if runs.len() == HISTORY {
            runs.pop_front();
        }
        runs.push_back(run);
    }

    /// Newest first.
    #[must_use]
    pub fn list(&self) -> Vec<JobRun> {
        let runs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        runs.iter().rev().cloned().collect()
    }
}

const RETRY_FIRST: SignedDuration = SignedDuration::from_secs(60);
const RETRY_MAX: SignedDuration = SignedDuration::from_secs(30 * 60);

struct Retry {
    at: Timestamp,
    failures: u32,
}

/// Decides, from the clock, which jobs to run, and runs them.
pub struct Scheduler {
    schedule: Schedule,
    tz: TimeZone,
    /// Per job: the time up to which firings have been handled.
    seen: BTreeMap<Job, Timestamp>,
    retries: BTreeMap<Job, Retry>,
}

impl Scheduler {
    #[must_use]
    pub fn new(schedule: Schedule, tz: TimeZone, start: Timestamp) -> Self {
        let seen = schedule.jobs().into_iter().map(|j| (j, start)).collect();
        Self {
            schedule,
            tz,
            seen,
            retries: BTreeMap::new(),
        }
    }

    /// The jobs due at `now`, once each, in a fixed order. A regular firing replaces a
    /// pending retry of the same job.
    pub fn due(&mut self, now: Timestamp) -> Vec<Job> {
        let mut due = Vec::new();
        for job in self.schedule.jobs() {
            let seen = self.seen[&job];
            let after = seen.to_zoned_datetime(self.tz.clone());
            let fires = self
                .schedule
                .next(job, &after)
                .is_some_and(|at| at.timestamp() <= now);
            if fires {
                self.seen.insert(job, now);
                self.retries.remove(&job);
                due.push(job);
            } else if self.retries.get(&job).is_some_and(|r| r.at <= now) {
                due.push(job);
            }
        }
        due
    }

    /// Runs what is due at `now` and records it. Returns the finished runs.
    pub fn tick(
        &mut self,
        now: &dyn Fn() -> Timestamp,
        runner: &dyn JobRunner,
        history: &History,
    ) -> Vec<JobRun> {
        let mut runs = Vec::new();
        for job in self.due(now()) {
            let started_at = now();
            let result = runner.run(job);
            let finished_at = now();
            let (status, message) = match result {
                JobResult::Done(m) => {
                    self.retries.remove(&job);
                    (RunStatus::Ok, m)
                }
                JobResult::Failed(m) => {
                    self.retries.remove(&job);
                    (RunStatus::Failed, m)
                }
                JobResult::Retry(m) => {
                    let failures = self.retries.get(&job).map_or(1, |r| r.failures + 1);
                    let delay = RETRY_FIRST
                        .checked_mul(1 << (failures - 1).min(16))
                        .map_or(RETRY_MAX, |d| d.min(RETRY_MAX));
                    self.retries.insert(
                        job,
                        Retry {
                            at: finished_at + delay,
                            failures,
                        },
                    );
                    (RunStatus::Retrying, m)
                }
            };
            let run = JobRun {
                job: job.name(),
                started_at,
                finished_at,
                status,
                message,
            };
            history.record(run.clone());
            runs.push(run);
        }
        runs
    }

    /// The next regular time each scheduled job fires after `now`.
    #[must_use]
    pub fn upcoming(&self, now: Timestamp) -> Vec<(Job, Timestamp)> {
        let after = now.to_zoned_datetime(self.tz.clone());
        self.schedule
            .jobs()
            .into_iter()
            .filter_map(|job| Some((job, self.schedule.next(job, &after)?.timestamp())))
            .collect()
    }
}
