//! What the running server knows about itself: webhook health, the schedule a client
//! can change, and who calls it.

use std::path::Path;
use std::sync::Arc;

use goldman::server::runtime::{Health, ScheduleControl, WebhookState};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::fakes::MemFs;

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

mod webhook_check {
    use goldman::doctor::Status;

    use super::*;

    #[test]
    fn each_state_is_a_check() {
        let since = ts("2026-12-16T07:00:00Z");
        let cases = [
            (WebhookState::Off, Status::Skip),
            (WebhookState::Starting, Status::Ok),
            (WebhookState::Running { since }, Status::Ok),
            (
                WebhookState::Retrying {
                    message: "reset".to_owned(),
                    failures: 1,
                    since,
                },
                Status::Warn,
            ),
            (
                WebhookState::Retrying {
                    message: "reset".to_owned(),
                    failures: 3,
                    since,
                },
                Status::Fail,
            ),
            (
                WebhookState::Stopped {
                    message: "no credentials".to_owned(),
                    since,
                },
                Status::Fail,
            ),
        ];
        for (state, status) in cases {
            let check = state.check();
            assert_eq!(check.status, status, "{state:?}");
            assert_eq!(check.name, "webhook loop");
        }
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

mod clients {
    use goldman::protocol::agent;
    use goldman::server::clients::{ClientId, Clients};

    use super::*;

    fn who(device: &str) -> ClientId {
        ClientId::new(
            device.to_owned(),
            Some("::ffff:192.168.1.7".parse().unwrap()),
            "goldman/0.36.0 (app; linux x86_64)",
        )
    }

    #[test]
    fn a_client_is_connected_while_any_stream_of_its_is_open() {
        let clients = Clients::default();
        clients.seen(&who("laptop"), ts("2026-12-16T07:00:00Z"));
        let first = clients.opened(&who("laptop"), None, ts("2026-12-16T07:00:00Z"));
        let second = clients.opened(&who("laptop"), None, ts("2026-12-16T07:05:00Z"));
        let since = || clients.list()[0].connected_since;

        assert_eq!(since(), Some(ts("2026-12-16T07:00:00Z")));
        clients.closed(&who("laptop"), first, ts("2026-12-16T07:06:00Z"));
        assert_eq!(since(), Some(ts("2026-12-16T07:05:00Z")));
        clients.closed(&who("laptop"), second, ts("2026-12-16T07:07:00Z"));
        assert_eq!(since(), None);
        assert_eq!(clients.list()[0].last_seen, ts("2026-12-16T07:07:00Z"));
    }

    #[test]
    fn the_program_the_version_and_the_platform_come_from_the_agent() {
        let clients = Clients::default();
        clients.seen(&who("laptop"), ts("2026-12-16T07:00:00Z"));
        let old = ClientId::new("old".to_owned(), None, "goldman/0.35.1");
        clients.seen(&old, ts("2026-12-16T06:00:00Z"));

        let list = clients.list();
        assert_eq!(list[0].program.as_deref(), Some("app"));
        assert_eq!(list[0].version.as_deref(), Some("0.36.0"));
        assert_eq!(list[0].platform.as_deref(), Some("linux x86_64"));
        assert_eq!(list[0].address, Some("192.168.1.7".parse().unwrap()));
        assert_eq!(list[1].platform, None);
        assert_eq!(list[1].version.as_deref(), Some("0.35.1"));
        assert!(agent("cli").contains(" (cli; "), "{}", agent("cli"));
    }

    #[test]
    fn a_client_from_before_programs_were_named_is_known_by_what_it_does() {
        let clients = Clients::default();
        let old = ClientId::new("old".to_owned(), None, "goldman/0.35.1");
        let other = ClientId::new("other".to_owned(), None, "curl/8.0");
        clients.seen(&old, ts("2026-12-16T07:00:00Z"));
        clients.seen(&other, ts("2026-12-16T06:00:00Z"));
        let programs = || {
            let list = clients.list();
            list.into_iter().map(|c| c.program).collect::<Vec<_>>()
        };

        assert_eq!(programs(), [Some("cli".to_owned()), None]);
        let _stream = clients.opened(&old, None, ts("2026-12-16T07:00:00Z"));
        assert_eq!(programs(), [Some("app".to_owned()), None]);
    }

    #[test]
    fn a_client_says_how_long_it_was_connected_before_the_server_restarted() {
        let clients = Clients::default();
        let now = ts("2026-12-16T07:00:00Z");
        clients.seen(&who("laptop"), now);
        let first = || {
            let c = clients.list().remove(0);
            (c.connected_since, c.connected_since_known)
        };

        let silent = clients.opened(&who("laptop"), None, now);
        assert_eq!(first(), (Some(now), false));
        clients.closed(&who("laptop"), silent, now);

        let hour = std::time::Duration::from_hours(1);
        let told = clients.opened(&who("laptop"), Some(hour), now);
        assert_eq!(first(), (Some(ts("2026-12-16T06:00:00Z")), true));
        clients.closed(&who("laptop"), told, now);

        // Longer than time itself: not believed.
        let _stream = clients.opened(&who("laptop"), Some(std::time::Duration::MAX), now);
        assert_eq!(first(), (Some(now), false));
    }

    #[test]
    fn a_connected_client_is_never_forgotten() {
        let clients = Clients::default();
        clients.seen(&who("laptop"), ts("2026-12-16T07:00:00Z"));
        let _stream = clients.opened(&who("laptop"), None, ts("2026-12-16T07:00:00Z"));
        for i in 0..150 {
            clients.seen(&who(&format!("d{i}")), ts("2026-12-16T08:00:00Z"));
        }

        let list = clients.list();
        assert_eq!(list.len(), 100);
        assert_eq!(list[0].device, "laptop");
    }
}
