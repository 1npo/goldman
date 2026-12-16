//! What the running server knows about itself: webhook health, the schedule a client
//! can change, and the log book.

use std::path::Path;
use std::sync::Arc;

use goldman::server::runtime::{
    Health, LogBook, LogEntry, ScheduleControl, WebhookState, severity,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::fakes::MemFs;
use crate::fakes::api::MemLog;

fn ts(text: &str) -> Timestamp {
    text.parse().unwrap()
}

mod health {
    use super::*;

    #[test]
    fn a_new_server_runs_no_webhook_loop_and_warns_of_nothing() {
        let health = Health::default();

        assert_eq!(health.webhooks(), WebhookState::Off);
        assert_eq!(health.warning(), None);
    }

    #[test]
    fn one_or_two_failed_pulls_are_not_worth_a_warning() {
        let health = Health::default();
        health.pull_failed("connection reset", ts("2026-12-16T10:00:00Z"));
        health.pull_failed("connection reset", ts("2026-12-16T10:01:00Z"));

        assert_eq!(health.warning(), None);
    }

    #[test]
    fn three_failed_pulls_in_a_row_warn_with_the_reason_and_the_first_time() {
        let health = Health::default();
        for minute in ["00", "01", "03"] {
            health.pull_failed(
                "No Google Cloud credentials",
                ts(&format!("2026-12-16T10:{minute}:00Z")),
            );
        }

        let warning = health.warning().unwrap();

        assert!(
            warning.contains("3 failures since 2026-12-16T10:00:00Z"),
            "{warning}"
        );
        assert!(warning.contains("No Google Cloud credentials"), "{warning}");
    }

    #[test]
    fn a_pull_that_works_ends_the_warning() {
        let health = Health::default();
        for _ in 0..3 {
            health.pull_failed("down", ts("2026-12-16T10:00:00Z"));
        }

        health.pulled(ts("2026-12-16T10:05:00Z"));

        assert_eq!(health.warning(), None);
        assert_eq!(
            health.webhooks(),
            WebhookState::Running {
                since: ts("2026-12-16T10:05:00Z")
            }
        );
    }

    #[test]
    fn a_stopped_loop_warns_until_the_server_restarts() {
        let health = Health::default();
        health.set(WebhookState::Stopped {
            message: "permission denied on the subscription".to_owned(),
            since: ts("2026-12-16T10:00:00Z"),
        });

        let warning = health.warning().unwrap();

        assert!(warning.contains("webhook loop stopped"), "{warning}");
        assert!(warning.contains("permission denied"), "{warning}");
        assert!(warning.contains("until the server restarts"), "{warning}");
    }
}

mod schedule {
    use super::*;

    const FILE: &str = "/etc/goldman/config.toml";

    fn control(fs: &Arc<MemFs>, text: &str) -> ScheduleControl {
        fs.put(FILE, text);
        let table: toml::Table = text.parse().unwrap();
        let schedule = table
            .get("schedule")
            .and_then(toml::Value::as_table)
            .cloned()
            .unwrap_or_default();
        ScheduleControl::new(schedule, TimeZone::UTC, Some((fs.clone(), FILE.into())))
    }

    #[test]
    fn entries_show_defaults_and_set_values_with_the_next_run() {
        let fs = Arc::new(MemFs::new());
        let control = control(&fs, "[schedule]\nbackup = \"off\"\n");

        let entries = control.entries(ts("2026-12-12T12:00:00Z"));

        let weekly = entries.iter().find(|e| e.key == "report-weekly").unwrap();
        assert_eq!(weekly.value, "mon 07:05");
        assert!(weekly.default);
        assert_eq!(weekly.next, Some(ts("2026-12-14T07:05:00Z")));
        let backup = entries.iter().find(|e| e.key == "backup").unwrap();
        assert_eq!(backup.value, "off");
        assert!(!backup.default);
        assert_eq!(backup.next, None);
        let hours = entries
            .iter()
            .find(|e| e.key == "sync-every-hours")
            .unwrap();
        assert_eq!(hours.value, "4");
    }

    #[test]
    fn a_change_is_saved_in_the_file_and_handed_to_the_scheduler() {
        let fs = Arc::new(MemFs::new());
        let control = control(&fs, "# my server\n[schedule]\nbackup = \"03:30\"\n");

        control.set("report-weekly", Some("sun 07:05")).unwrap();

        assert_eq!(
            fs.text(Path::new(FILE)).unwrap(),
            "# my server\n[schedule]\nbackup = \"03:30\"\nreport-weekly = \"sun 07:05\"\n"
        );
        assert!(control.take_pending().is_some());
        assert!(control.take_pending().is_none());
        let entries = control.entries(ts("2026-12-12T12:00:00Z"));
        let weekly = entries.iter().find(|e| e.key == "report-weekly").unwrap();
        assert_eq!(weekly.next, Some(ts("2026-12-13T07:05:00Z")));
    }

    #[test]
    fn numbers_are_saved_as_numbers() {
        let fs = Arc::new(MemFs::new());
        let control = control(&fs, "");

        control.set("sync-every-hours", Some("6")).unwrap();

        assert_eq!(
            fs.text(Path::new(FILE)).unwrap(),
            "[schedule]\nsync-every-hours = 6\n"
        );
    }

    #[test]
    fn reset_removes_the_key() {
        let fs = Arc::new(MemFs::new());
        let control = control(&fs, "[schedule]\nbackup = \"off\"\n");

        control.set("backup", None).unwrap();

        assert_eq!(fs.text(Path::new(FILE)).unwrap(), "[schedule]\n");
        let entries = control.entries(ts("2026-12-12T12:00:00Z"));
        assert!(entries.iter().find(|e| e.key == "backup").unwrap().default);
    }

    #[test]
    fn a_bad_value_or_key_changes_nothing() {
        let fs = Arc::new(MemFs::new());
        let control = control(&fs, "[schedule]\nbackup = \"03:30\"\n");

        let bad_value = control.set("backup", Some("half past three")).unwrap_err();
        let bad_key = control.set("lunch", Some("12:00")).unwrap_err();

        assert!(
            matches!(bad_value, goldman::Error::Invalid(_)),
            "{bad_value}"
        );
        assert!(bad_key.to_string().contains("not a known key"), "{bad_key}");
        assert_eq!(
            fs.text(Path::new(FILE)).unwrap(),
            "[schedule]\nbackup = \"03:30\"\n"
        );
        assert!(control.take_pending().is_none());
    }

    #[test]
    fn a_missing_file_is_created() {
        let fs = Arc::new(MemFs::new());
        let control = ScheduleControl::new(
            toml::Table::new(),
            TimeZone::UTC,
            Some((fs.clone(), FILE.into())),
        );

        control.set("backup", Some("off")).unwrap();

        assert_eq!(
            fs.text(Path::new(FILE)).unwrap(),
            "[schedule]\nbackup = \"off\"\n"
        );
    }
}

mod log_book {
    use super::*;

    fn entry(time: &str, level: &str, message: &str) -> LogEntry {
        LogEntry {
            time: ts(time),
            level: level.to_owned(),
            message: message.to_owned(),
        }
    }

    fn book() -> LogBook {
        let book = LogBook::new(Box::new(MemLog::default()));
        book.record(&entry(
            "2026-12-16T07:00:00Z",
            "INFO",
            "Job report-daily started",
        ));
        book.record(&entry(
            "2026-12-16T07:00:02Z",
            "ERROR",
            "Job report-daily failed: SMTP down",
        ));
        book.record(&entry("2026-12-16T07:05:00Z", "DEBUG", "pulled 0 messages"));
        book.record(&entry("2026-12-16T07:10:00Z", "WARNING", "Retrying email"));
        book
    }

    #[test]
    fn the_default_level_leaves_out_debug() {
        let messages: Vec<String> = book()
            .query(100, "INFO", None)
            .into_iter()
            .map(|e| e.message)
            .collect();

        assert_eq!(
            messages,
            [
                "Job report-daily started",
                "Job report-daily failed: SMTP down",
                "Retrying email"
            ]
        );
    }

    #[test]
    fn a_level_keeps_that_level_and_worse() {
        let levels: Vec<String> = book()
            .query(100, "WARNING", None)
            .into_iter()
            .map(|e| e.level)
            .collect();

        assert_eq!(levels, ["ERROR", "WARNING"]);
    }

    #[test]
    fn the_limit_keeps_the_newest_oldest_first() {
        let messages: Vec<String> = book()
            .query(2, "DEBUG", None)
            .into_iter()
            .map(|e| e.message)
            .collect();

        assert_eq!(messages, ["pulled 0 messages", "Retrying email"]);
    }

    #[test]
    fn since_leaves_out_older_entries() {
        let entries = book().query(100, "INFO", Some(ts("2026-12-16T07:00:01Z")));

        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn lines_that_are_not_entries_are_skipped() {
        let log = MemLog::default();
        log.0.lock().unwrap().push("garbage".to_owned());
        let book = LogBook::new(Box::new(log));
        book.record(&entry("2026-12-16T07:00:00Z", "INFO", "kept"));

        assert_eq!(book.query(10, "INFO", None).len(), 1);
    }

    #[test]
    fn severity_orders_the_levels() {
        assert!(severity("DEBUG") < severity("INFO"));
        assert!(severity("INFO") < severity("WARNING"));
        assert!(severity("WARNING") < severity("ERROR"));
    }
}
