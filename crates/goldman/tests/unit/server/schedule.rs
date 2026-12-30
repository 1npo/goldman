//! The scheduler: when each job is due, retries, and the history.

use std::sync::Mutex;

use goldman::server::schedule::{
    History, Job, JobResult, JobRunner, ReportKind, RunStatus, Schedule, Scheduler,
};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};

fn at(text: &str) -> ZonedDateTime {
    text.parse::<Timestamp>()
        .unwrap()
        .to_zoned_datetime(TimeZone::UTC)
}

fn next(schedule: &Schedule, job: Job, after: &str) -> String {
    schedule
        .next(job, &at(after))
        .map(|z| z.strftime("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn table(text: &str) -> toml::Table {
    text.parse().unwrap()
}

#[test]
fn the_defaults_are_the_old_systemd_timers() {
    let s = Schedule::default();
    let from = "2026-12-12T12:00:00Z";
    assert_eq!(next(&s, Job::Sync, from), "2026-12-12 12:15");
    assert_eq!(
        next(&s, Job::Sync, "2026-12-12T23:30:00Z"),
        "2026-12-13 00:15"
    );
    assert_eq!(next(&s, Job::Refresh, from), "2026-12-13 06:45");
    assert_eq!(next(&s, Job::Backup, from), "2026-12-13 03:30");
    assert_eq!(
        next(&s, Job::Report(ReportKind::Daily), from),
        "2026-12-13 07:00"
    );
    // 2026-12-12 is a Saturday; the next Monday is the 14th.
    assert_eq!(
        next(&s, Job::Report(ReportKind::Weekly), from),
        "2026-12-14 07:05"
    );
    assert_eq!(
        next(&s, Job::Report(ReportKind::Monthly), from),
        "2027-01-01 07:10"
    );
    assert_eq!(
        next(
            &s,
            Job::Report(ReportKind::Quarterly),
            "2027-01-02T00:00:00Z"
        ),
        "2027-04-01 07:15"
    );
    assert_eq!(
        next(&s, Job::Report(ReportKind::Annual), from),
        "2027-01-01 07:20"
    );
}

#[test]
fn a_time_exactly_now_is_not_after_now() {
    let s = Schedule::default();
    assert_eq!(
        next(&s, Job::Backup, "2026-12-12T03:30:00Z"),
        "2026-12-13 03:30"
    );
}

#[test]
fn the_schedule_can_be_changed_or_turned_off() {
    let s = Schedule::from_table(&table(
        "sync-every-hours = 6\nsync-minute = 5\nbackup = \"off\"\nreport-daily = \"08:30\"\n",
    ))
    .unwrap();
    assert_eq!(
        next(&s, Job::Sync, "2026-12-12T01:00:00Z"),
        "2026-12-12 06:05"
    );
    assert_eq!(
        next(&s, Job::Report(ReportKind::Daily), "2026-12-12T01:00:00Z"),
        "2026-12-12 08:30"
    );
    assert!(!s.jobs().contains(&Job::Backup));
}

#[test]
fn every_problem_is_reported() {
    let error = Schedule::from_table(&table(
        "sync-every-hours = 0\nbackup = \"25:00\"\nrefresh = 5\nbogus = 1\n",
    ))
    .unwrap_err()
    .to_string();
    for part in [
        "bogus is not a known key",
        "sync-every-hours",
        "backup",
        "refresh",
    ] {
        assert!(error.contains(part), "{part} in {error}");
    }
}

#[test]
fn times_follow_the_zone() {
    let tz = TimeZone::get("America/New_York").unwrap();
    let after = "2026-12-12T12:00:00Z"
        .parse::<Timestamp>()
        .unwrap()
        .to_zoned_datetime(tz);
    let when = Schedule::default().next(Job::Backup, &after).unwrap();
    assert_eq!(when.timestamp().to_string(), "2026-12-13T08:30:00Z");
}

struct Script(Mutex<Vec<JobResult>>, Mutex<Vec<Job>>);

impl Script {
    fn new(results: Vec<JobResult>) -> Self {
        Self(Mutex::new(results), Mutex::default())
    }
}

impl JobRunner for Script {
    fn run(&self, job: Job) -> JobResult {
        self.1.lock().unwrap().push(job);
        let mut results = self.0.lock().unwrap();
        if results.len() > 1 {
            results.remove(0)
        } else {
            results[0].clone()
        }
    }
}

fn only_backup() -> Schedule {
    let mut t =
        table("report-daily = \"off\"\nreport-weekly = \"off\"\nreport-monthly = \"off\"\n");
    for k in ["report-quarterly", "report-annual", "refresh"] {
        t.insert(k.to_owned(), "off".into());
    }
    // Sync always exists; once a day at 00:59 keeps it out of these tests.
    t.insert("sync-every-hours".to_owned(), 24.into());
    t.insert("sync-minute".to_owned(), 59.into());
    Schedule::from_table(&t).unwrap()
}

fn ts(text: &str) -> Timestamp {
    text.parse().unwrap()
}

#[test]
fn a_job_runs_once_when_its_time_passes() {
    let schedule = only_backup();
    let mut scheduler = Scheduler::new(schedule, TimeZone::UTC, ts("2026-12-12T03:00:00Z"));
    let runner = Script::new(vec![JobResult::Done("ok".into())]);
    let history = History::default();

    let early = scheduler.tick(&|| ts("2026-12-12T03:29:00Z"), &runner, &history);
    let on_time = scheduler.tick(&|| ts("2026-12-12T03:30:05Z"), &runner, &history);
    let again = scheduler.tick(&|| ts("2026-12-12T03:31:00Z"), &runner, &history);

    assert!(early.is_empty());
    assert_eq!(on_time.len(), 1);
    assert_eq!(on_time[0].job, "backup");
    assert_eq!(on_time[0].status, RunStatus::Ok);
    assert!(again.is_empty());
    assert_eq!(history.list().len(), 1);
}

/// SERVER-B006.
#[test]
fn a_retryable_failure_is_tried_again_with_backoff_until_it_works() {
    let mut scheduler = Scheduler::new(only_backup(), TimeZone::UTC, ts("2026-12-12T03:00:00Z"));
    let runner = Script::new(vec![
        JobResult::Retry("store locked".into()),
        JobResult::Retry("store locked".into()),
        JobResult::Done("ok".into()),
    ]);
    let history = History::default();
    let start = ts("2026-12-12T03:30:00Z");

    scheduler.tick(&|| start, &runner, &history); // fails, retry in 60 s
    assert!(
        scheduler
            .tick(&|| start + SignedDuration::from_secs(59), &runner, &history)
            .is_empty()
    );
    scheduler.tick(&|| start + SignedDuration::from_secs(60), &runner, &history); // fails, retry in 120 s
    assert!(
        scheduler
            .tick(
                &|| start + SignedDuration::from_secs(179),
                &runner,
                &history
            )
            .is_empty()
    );
    let last = scheduler.tick(
        &|| start + SignedDuration::from_secs(180),
        &runner,
        &history,
    );
    assert!(
        scheduler
            .tick(
                &|| start + SignedDuration::from_secs(10_000),
                &runner,
                &history
            )
            .is_empty()
    );

    assert_eq!(last[0].status, RunStatus::Ok);
    let statuses: Vec<_> = history.list().iter().map(|r| r.status.clone()).collect();
    assert_eq!(
        statuses,
        [RunStatus::Ok, RunStatus::Retrying, RunStatus::Retrying]
    );
}

/// SERVER-B006.
#[test]
fn the_next_regular_run_replaces_a_pending_retry() {
    let mut scheduler = Scheduler::new(only_backup(), TimeZone::UTC, ts("2026-12-12T03:00:00Z"));
    let runner = Script::new(vec![JobResult::Retry("locked".into())]);
    let history = History::default();
    scheduler.tick(&|| ts("2026-12-12T03:30:00Z"), &runner, &history);

    // The retries are capped at 30 minutes, so by the next day only one run is due.
    let runs = scheduler.tick(&|| ts("2026-12-13T03:30:00Z"), &runner, &history);

    assert_eq!(runs.iter().filter(|r| r.job == "backup").count(), 1);
}

fn run(job: &str) -> goldman::server::schedule::JobRun {
    goldman::server::schedule::JobRun {
        job: job.to_owned(),
        started_at: ts("2026-12-12T00:00:00Z"),
        finished_at: ts("2026-12-12T00:00:05Z"),
        status: RunStatus::Ok,
        message: "done".to_owned(),
        detail: None,
    }
}

#[test]
fn the_history_keeps_the_newest_five_hundred() {
    let history = History::default();
    for i in 0..505 {
        history.record(run(&format!("job-{i}")));
    }
    let runs = history.list();
    assert_eq!(runs.len(), 500);
    assert_eq!(runs[0].job, "job-504");
    assert_eq!(runs[499].job, "job-5");
}

mod saved_history {
    use super::*;
    use crate::fakes::MemFs;
    use std::path::Path;
    use std::sync::Arc;

    const FILE: &str = "/data/goldman/jobs.json";

    #[test]
    fn each_run_is_saved_and_read_back_by_the_next_server() {
        let fs = Arc::new(MemFs::new());
        let first = History::open(fs.clone(), FILE.into());
        first.record(run("backup"));
        first.record(run("sync"));

        let second = History::open(fs.clone(), FILE.into());

        let jobs: Vec<String> = second.list().into_iter().map(|r| r.job).collect();
        assert_eq!(jobs, ["sync", "backup"]);
        assert_eq!(fs.mode(Path::new(FILE)), Some(0o600));
    }

    #[test]
    fn a_damaged_file_starts_an_empty_history() {
        let fs = Arc::new(MemFs::new());
        fs.put(FILE, "not json");

        let history = History::open(fs.clone(), FILE.into());

        assert!(history.list().is_empty());
    }

    #[test]
    fn no_file_starts_an_empty_history() {
        let history = History::open(Arc::new(MemFs::new()), FILE.into());

        assert!(history.list().is_empty());
    }
}

mod weekly_report {
    use super::*;

    #[test]
    fn a_time_alone_means_monday() {
        let s = Schedule::from_table(&table("report-weekly = \"08:00\"\n")).unwrap();
        // 2026-12-12 is a Saturday.
        assert_eq!(
            next(&s, Job::Report(ReportKind::Weekly), "2026-12-12T12:00:00Z"),
            "2026-12-14 08:00"
        );
    }

    #[test]
    fn a_day_before_the_time_picks_that_day() {
        for (value, expected) in [
            ("sun 07:05", "2026-12-13 07:05"),
            ("Friday 18:30", "2026-12-18 18:30"),
            ("SAT 13:00", "2026-12-12 13:00"),
        ] {
            let s =
                Schedule::from_table(&table(&format!("report-weekly = \"{value}\"\n"))).unwrap();
            assert_eq!(
                next(&s, Job::Report(ReportKind::Weekly), "2026-12-12T12:00:00Z"),
                expected,
                "{value}"
            );
        }
    }

    #[test]
    fn an_unknown_day_or_a_day_elsewhere_is_refused() {
        for text in [
            "report-weekly = \"someday 07:05\"\n",
            "report-weekly = \"mon\"\n",
            "report-daily = \"mon 07:00\"\n",
        ] {
            assert!(Schedule::from_table(&table(text)).is_err(), "{text}");
        }
    }
}

mod replacing {
    use super::*;

    #[test]
    fn a_moved_job_fires_at_its_new_time_and_not_at_the_old_one() {
        let mut scheduler =
            Scheduler::new(only_backup(), TimeZone::UTC, ts("2026-12-12T03:00:00Z"));
        let runner = Script::new(vec![JobResult::Done("ok".into())]);
        let history = History::default();
        let mut moved = table(
            "report-daily = \"off\"\nreport-weekly = \"off\"\nreport-monthly = \"off\"\n\
             report-quarterly = \"off\"\nreport-annual = \"off\"\nrefresh = \"off\"\n\
             backup = \"04:00\"\n",
        );
        moved.insert("sync-every-hours".to_owned(), 24.into());
        moved.insert("sync-minute".to_owned(), 59.into());

        scheduler.replace(
            Schedule::from_table(&moved).unwrap(),
            ts("2026-12-12T03:10:00Z"),
        );
        let at_old_time = scheduler.tick(&|| ts("2026-12-12T03:30:05Z"), &runner, &history);
        let at_new_time = scheduler.tick(&|| ts("2026-12-12T04:00:05Z"), &runner, &history);

        assert!(at_old_time.is_empty());
        assert_eq!(at_new_time.len(), 1);
    }

    #[test]
    fn a_job_turned_off_never_runs() {
        let mut scheduler =
            Scheduler::new(only_backup(), TimeZone::UTC, ts("2026-12-12T03:00:00Z"));
        let runner = Script::new(vec![JobResult::Done("ok".into())]);
        let mut off = table("backup = \"off\"\n");
        for k in [
            "report-daily",
            "report-weekly",
            "report-monthly",
            "report-quarterly",
            "report-annual",
            "refresh",
        ] {
            off.insert(k.to_owned(), "off".into());
        }
        off.insert("sync-every-hours".to_owned(), 24.into());
        off.insert("sync-minute".to_owned(), 59.into());

        scheduler.replace(
            Schedule::from_table(&off).unwrap(),
            ts("2026-12-12T03:10:00Z"),
        );
        let runs = scheduler.tick(&|| ts("2026-12-12T03:30:05Z"), &runner, &History::default());

        assert!(runs.is_empty());
    }
}
