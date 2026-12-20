//! `goldman jobs`, `goldman logs`, and `goldman schedule`: what the server says about
//! itself.

use goldman::server::runtime::LogEntry;
use goldman::server::schedule::{JobRun, RunStatus};

use super::Machine;

fn ts(text: &str) -> jiff::Timestamp {
    text.parse().unwrap()
}

#[test]
fn jobs_prints_the_newest_runs_first() {
    let machine = Machine::connected();
    for (job, minute, status) in [
        ("backup", "00", RunStatus::Ok),
        ("report-daily", "05", RunStatus::Failed),
    ] {
        machine.api().server.history.record(JobRun {
            job: job.to_owned(),
            started_at: ts(&format!("2026-12-16T07:{minute}:00Z")),
            finished_at: ts(&format!("2026-12-16T07:{minute}:03Z")),
            status,
            message: format!("{job} said so"),
            detail: None,
        });
    }

    let run = machine.run(&["jobs"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert!(lines[0].starts_with("STARTED"), "{}", run.stdout);
    assert!(
        lines[1].contains("report-daily") && lines[1].contains("failed"),
        "{}",
        run.stdout
    );
    assert!(lines[1].contains("3 s") && lines[1].contains("report-daily said so"));
    assert!(
        lines[2].contains("backup") && lines[2].contains("ok"),
        "{}",
        run.stdout
    );
}

#[test]
fn jobs_says_when_nothing_has_run() {
    let run = Machine::connected().run(&["jobs"]);

    assert_eq!(run.stdout, "No scheduled job has run yet\n");
}

#[test]
fn logs_prints_entries_at_the_level_asked_for() {
    let machine = Machine::connected();
    let book = machine.api().server.log.clone().unwrap();
    for (level, message) in [("INFO", "Job backup started"), ("ERROR", "SMTP down")] {
        book.record(&LogEntry {
            time: ts("2026-12-16T07:00:00Z"),
            level: level.to_owned(),
            message: message.to_owned(),
        });
    }

    let all = machine.run(&["logs"]);
    let errors = machine.run(&["logs", "--level", "error"]);

    assert_eq!(all.code, 0, "{}", all.stderr);
    assert!(
        all.stdout.contains("INFO     Job backup started\n"),
        "{}",
        all.stdout
    );
    assert!(
        all.stdout.contains("ERROR    SMTP down\n"),
        "{}",
        all.stdout
    );
    assert!(
        !errors.stdout.contains("Job backup started"),
        "{}",
        errors.stdout
    );
}

#[test]
fn schedule_lists_the_keys_and_marks_defaults() {
    let run = Machine::connected().run(&["schedule"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.starts_with("KEY"), "{}", run.stdout);
    assert!(
        run.stdout
            .lines()
            .any(|l| l.starts_with("report-weekly") && l.contains("mon 07:05 (default)")),
        "{}",
        run.stdout
    );
}

#[test]
fn schedule_set_changes_the_server_and_says_when_the_job_runs_next() {
    let machine = Machine::connected();

    let run = machine.run(&["schedule", "set", "backup", "off"]);

    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "schedule.backup = off (off)\n")
    );
    assert_eq!(
        machine
            .api()
            .fs
            .text(crate::fakes::api::CONFIG_FILE)
            .unwrap(),
        "[schedule]\nbackup = \"off\"\n"
    );
}

#[test]
fn schedule_reset_puts_the_default_back() {
    let machine = Machine::connected();
    machine.run(&["schedule", "set", "backup", "off"]);

    let run = machine.run(&["schedule", "reset", "backup"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.stdout.starts_with("schedule.backup = 03:30 (next "),
        "{}",
        run.stdout
    );
}

#[test]
fn a_bad_schedule_value_is_an_error() {
    let run = Machine::connected().run(&["schedule", "set", "backup", "25:00"]);

    assert_eq!(run.code, 1);
    assert!(run.stderr.starts_with("error: "), "{}", run.stderr);
    assert!(run.stderr.contains("backup"), "{}", run.stderr);
}

#[test]
fn a_failing_webhook_loop_is_shown_after_any_command() {
    let machine = Machine::connected();
    for _ in 0..3 {
        machine
            .api()
            .server
            .health
            .pull_failed("PERMISSION_DENIED", ts("2026-12-16T07:00:00Z"));
    }

    let run = machine.run(&["jobs"]);

    assert_eq!(run.code, 0);
    assert!(run.stderr.starts_with("warning: "), "{}", run.stderr);
    assert!(run.stderr.contains("PERMISSION_DENIED"), "{}", run.stderr);
}
