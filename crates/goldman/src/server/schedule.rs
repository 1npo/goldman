//! The scheduler: which job is due when, and the history of what ran.
//!
//! `[schedule]` in `config.toml` replaces all of the old systemd timers. Defaults are
//! today's timers. Every value is a local time `"HH:MM"` (in the configured time zone),
//! or `"off"`; `report-weekly` may start with a day (`"sun 07:05"`, `"friday 18:00"`):
//!
//! | key | default | meaning |
//! |---|---|---|
//! | `sync-every-hours` | 4 | sync at hours 0, N, 2N, ... (1 to 24) |
//! | `sync-minute` | 15 | the minute of those hours |
//! | `refresh` | `"06:45"` | ask Plaid to refresh, then sync |
//! | `report-daily` | `"07:00"` | every day |
//! | `report-weekly` | `"mon 07:05"` | every week, on the day given (Monday without one) |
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

use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::system::Fs;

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
    Weekly(Weekday, Time),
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
            Self::Weekly(day, t) => at(t, date.weekday() == day),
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
        match weekly_time(table) {
            Ok(Some((day, time))) => {
                triggers.insert(Job::Report(ReportKind::Weekly), Trigger::Weekly(day, time));
            }
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
        let timed: [Timed; 6] = [
            ("refresh", "06:45", Job::Refresh, Trigger::Daily),
            (
                "report-daily",
                "07:00",
                Job::Report(ReportKind::Daily),
                Trigger::Daily,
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

/// The keys `[schedule]` takes, in the order `goldman schedule` lists them.
pub const KEYS: [&str; 9] = [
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

/// What a key means when `[schedule]` leaves it out.
#[must_use]
pub fn default_value(key: &str) -> Option<&'static str> {
    Some(match key {
        "sync-every-hours" => "4",
        "sync-minute" => "15",
        "refresh" => "06:45",
        "report-daily" => "07:00",
        "report-weekly" => "mon 07:05",
        "report-monthly" => "07:10",
        "report-quarterly" => "07:15",
        "report-annual" => "07:20",
        "backup" => "03:30",
        _ => return None,
    })
}

/// The job a key times, for showing when it runs next.
#[must_use]
pub fn job_of(key: &str) -> Option<Job> {
    Some(match key {
        "sync-every-hours" | "sync-minute" => Job::Sync,
        "refresh" => Job::Refresh,
        "report-daily" => Job::Report(ReportKind::Daily),
        "report-weekly" => Job::Report(ReportKind::Weekly),
        "report-monthly" => Job::Report(ReportKind::Monthly),
        "report-quarterly" => Job::Report(ReportKind::Quarterly),
        "report-annual" => Job::Report(ReportKind::Annual),
        "backup" => Job::Backup,
        _ => return None,
    })
}

/// `value` as TOML for `key`: a whole number for the two sync keys, text otherwise.
/// Checked by [`Schedule::from_table`], not here.
#[must_use]
pub fn value_for(key: &str, value: &str) -> toml::Value {
    match key {
        "sync-every-hours" | "sync-minute" => value.parse::<i64>().map_or_else(
            |_| toml::Value::String(value.to_owned()),
            toml::Value::Integer,
        ),
        _ => toml::Value::String(value.to_owned()),
    }
}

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
    parse_time(text)
        .map(Some)
        .ok_or_else(|| format!("schedule.{key} must be \"HH:MM\" or \"off\", not \"{text}\""))
}

/// `report-weekly`: `"HH:MM"` (on Monday), `"DAY HH:MM"`, or `"off"`.
fn weekly_time(table: &toml::Table) -> std::result::Result<Option<(Weekday, Time)>, String> {
    const KEY: &str = "report-weekly";
    let bad = |text: &str| {
        format!(
            "schedule.{KEY} must be \"HH:MM\", a day and a time such as \"sun 07:05\", \
             or \"off\", not \"{text}\""
        )
    };
    let text = match table.get(KEY) {
        None => "mon 07:05",
        Some(toml::Value::String(s)) => s.as_str(),
        Some(_) => return Err(bad("a value that is not text")),
    };
    if text == "off" {
        return Ok(None);
    }
    let (day, time) = match text.split_once(' ') {
        Some((day, time)) => (parse_weekday(day).ok_or_else(|| bad(text))?, time.trim()),
        None => (Weekday::Monday, text),
    };
    let time = parse_time(time).ok_or_else(|| bad(text))?;
    Ok(Some((day, time)))
}

/// `"07:05"`: two digits, a colon, two digits.
fn parse_time(text: &str) -> Option<Time> {
    let (h, m) = text.split_once(':')?;
    let digits = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || !digits(m) {
        return None;
    }
    let (h, m): (i8, i8) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then(|| Time::constant(h, m, 0, 0))
}

/// `mon` or `monday`, in any case.
fn parse_weekday(text: &str) -> Option<Weekday> {
    let text = text.to_ascii_lowercase();
    let days = [
        ("monday", Weekday::Monday),
        ("tuesday", Weekday::Tuesday),
        ("wednesday", Weekday::Wednesday),
        ("thursday", Weekday::Thursday),
        ("friday", Weekday::Friday),
        ("saturday", Weekday::Saturday),
        ("sunday", Weekday::Sunday),
    ];
    days.into_iter()
        .find(|(name, _)| text == *name || text == name[..3])
        .map(|(_, day)| day)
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

    /// Per-Item numbers of the run of `job` that just finished, if it has any (a sync, or a
    /// refresh, which ends in one).
    fn detail(&self, _job: Job) -> Option<Vec<crate::sync::ItemResult>> {
        None
    }

    /// Called on every look at the clock, before any job: for small retries that are
    /// not jobs of their own (an email that failed). Must return quickly.
    fn poll(&self) {}
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Ok,
    Failed,
    /// Failed; will be tried again.
    Retrying,
}

/// One run of a job, as the API shows it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct JobRun {
    pub job: String,
    pub started_at: Timestamp,
    pub finished_at: Timestamp,
    pub status: RunStatus,
    pub message: String,
    /// What each Item did, for a sync or refresh; absent for other jobs and for older runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Vec<crate::sync::ItemResult>>,
}

const HISTORY: usize = 500;

/// The newest runs, oldest first, and where they are kept between runs of the server.
#[derive(Default)]
struct Runs {
    runs: VecDeque<JobRun>,
    file: Option<(Arc<dyn Fs>, std::path::PathBuf)>,
}

/// The newest runs (up to 500), in memory and, when [`History::open`] made it, in a
/// JSON file that the next start of the server reads back.
#[derive(Clone, Default)]
pub struct History(Arc<Mutex<Runs>>);

impl History {
    /// The history saved in `path`, if any; later runs are saved there too. A file
    /// that can't be read starts an empty history, with a warning.
    pub fn open(fs: Arc<dyn Fs>, path: std::path::PathBuf) -> Self {
        let runs = match fs.read(&path) {
            Ok(bytes) => serde_json::from_slice::<VecDeque<JobRun>>(&bytes).unwrap_or_else(|e| {
                tracing::warn!("Ignoring the job history in {}: {e}", path.display());
                VecDeque::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => VecDeque::new(),
            Err(e) => {
                tracing::warn!("Cannot read the job history in {}: {e}", path.display());
                VecDeque::new()
            }
        };
        Self(Arc::new(Mutex::new(Runs {
            runs,
            file: Some((fs, path)),
        })))
    }

    pub fn record(&self, run: JobRun) {
        let mut runs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        while runs.runs.len() >= HISTORY {
            runs.runs.pop_front();
        }
        runs.runs.push_back(run);
        if let Some((fs, path)) = &runs.file {
            let json = serde_json::to_vec(&runs.runs).expect("job runs are JSON");
            if let Err(e) = fs.write_private(path, &json) {
                tracing::warn!("Cannot save the job history in {}: {e}", path.display());
            }
        }
    }

    /// Newest first.
    #[must_use]
    pub fn list(&self) -> Vec<JobRun> {
        let runs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        runs.runs.iter().rev().cloned().collect()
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

    /// Puts `schedule` in force from `now`: a new or moved job first fires at its next
    /// time after `now`; a job no longer scheduled is dropped, with its retry.
    pub fn replace(&mut self, schedule: Schedule, now: Timestamp) {
        let jobs = schedule.jobs();
        self.seen.retain(|job, _| jobs.contains(job));
        self.retries.retain(|job, _| jobs.contains(job));
        for job in jobs {
            if self.schedule.triggers.get(&job) != schedule.triggers.get(&job) {
                self.seen.insert(job, now);
            }
        }
        self.schedule = schedule;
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
            tracing::info!("Job {} started", job.name());
            let result = runner.run(job);
            let detail = runner.detail(job);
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
            match status {
                RunStatus::Ok => tracing::info!("Job {} finished: {message}", job.name()),
                RunStatus::Failed => tracing::error!("Job {} failed: {message}", job.name()),
                RunStatus::Retrying => tracing::warn!(
                    "Job {} failed and will be tried again: {message}",
                    job.name()
                ),
            }
            let run = JobRun {
                job: job.name(),
                started_at,
                finished_at,
                status,
                message,
                detail,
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
