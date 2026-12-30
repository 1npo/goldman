//! The server's jobs and webhook handler, against a fake Plaid and a fake mailer.

use std::sync::Arc;
use std::time::Duration;

use crate::fakes::plaid::*;
use crate::fakes::services::*;
use crate::support::*;
use goldman::config::PlaidEnvironment;
use goldman::domain::classify::{Method, Redo};
use goldman::domain::{FixedClock, ItemStatus, Money};
use goldman::error::{Error, Result};
use goldman::secrets::SecretName;
use goldman::server::listener::{ListenHandler, SyncAttempt};
use goldman::server::schedule::{Job, JobResult, JobRunner, ReportKind};
use goldman::server::services::{AlertReport, Operations, ReportOutcome, Services, Settings};
use goldman::services::plaid::PlaidError;
use goldman::services::tokens::{Resume, TokenEntry};
use goldman::storage::{Database, Tx};
use goldman::sync::ItemResultKind;
use jiff::tz::TimeZone;

// --- Jobs ------------------------------------------------------------------------

#[test]
fn the_sync_job_stores_what_plaid_sends() {
    let s = setup(false);
    one_page(&s);

    let result = s.services.run_job(Job::Sync);

    assert_eq!(
        result,
        JobResult::Done("First Platypus Bank: +1 ~0 -0".to_owned())
    );
    assert_eq!(s.db.begin().unwrap().items().unwrap().len(), 1);
}

#[test]
fn a_sync_with_no_linked_items_is_done() {
    let s = setup(false);
    *s.rig.linked.lock().unwrap() = Ok(Vec::new());

    assert_eq!(
        s.services.run_job(Job::Sync),
        JobResult::Done("No Items are linked".to_owned())
    );
}

/// SERVER-B006.
#[test]
fn a_locked_password_store_makes_a_job_retry() {
    let s = setup(false);
    *s.rig.plaid_locked.lock().unwrap() = true;

    let result = s.services.run_job(Job::Sync);

    assert!(
        matches!(&result, JobResult::Retry(m) if m.contains("locked")),
        "{result:?}"
    );
}

/// SERVER-B006.
#[test]
fn an_unreadable_token_store_makes_a_job_retry() {
    let s = setup(false);
    *s.rig.linked.lock().unwrap() = Err("Cannot read the token store".to_owned());

    assert!(matches!(s.services.run_job(Job::Sync), JobResult::Retry(_)));
}

/// SERVER-B006.
#[test]
fn a_transient_plaid_failure_retries_and_a_permanent_one_fails() {
    let s = setup(false);
    s.rig.plaid.fail(
        "sync_transactions",
        PlaidError::new("Plaid is down").transient(),
    );
    assert!(matches!(s.services.run_job(Job::Sync), JobResult::Retry(_)));

    s.rig
        .plaid
        .fail("sync_transactions", PlaidError::new("bad request"));
    assert!(matches!(
        s.services.run_job(Job::Sync),
        JobResult::Failed(_)
    ));
}

#[test]
fn an_item_that_needs_a_new_login_is_marked_and_the_job_is_done() {
    let s = setup(false);
    s.rig.plaid.fail(
        "sync_transactions",
        PlaidError::new("login").with_code("ITEM_LOGIN_REQUIRED"),
    );

    let result = s.services.run_job(Job::Sync);

    assert!(matches!(result, JobResult::Done(_)), "{result:?}");
    assert_eq!(stored_status(&s).unwrap().0, ItemStatus::LoginRequired);
}

#[test]
fn the_refresh_job_asks_plaid_waits_and_syncs() {
    let s = setup(true);
    one_page(&s);

    let result = s.services.run_job(Job::Refresh);

    assert!(matches!(result, JobResult::Done(_)), "{result:?}");
    assert_eq!(s.rig.plaid.called("refresh_transactions").len(), 1);
    assert_eq!(*s.rig.pauses.lock().unwrap(), [Duration::from_mins(2)]);
    assert_eq!(s.rig.plaid.called("sync_transactions").len(), 1);
}

#[test]
fn a_refresh_reports_what_each_item_changed_like_a_sync() {
    let s = setup(true);
    one_page(&s);

    let result = JobRunner::run(&s.services, Job::Refresh);
    let detail = JobRunner::detail(&s.services, Job::Refresh).expect("a refresh ends in a sync");

    assert!(matches!(result, JobResult::Done(_)), "{result:?}");
    assert_eq!(detail.len(), 1);
    assert_eq!(detail[0].institution, "First Platypus Bank");
    assert_eq!(detail[0].added, 1);
    // Taken once: the next job does not inherit it.
    assert!(JobRunner::detail(&s.services, Job::Refresh).is_none());
}

#[test]
fn the_refresh_job_does_nothing_when_refresh_is_off() {
    let s = setup(false);

    let result = s.services.run_job(Job::Refresh);

    assert!(matches!(result, JobResult::Done(m) if m.contains("off")));
    assert!(s.rig.plaid.called("refresh_transactions").is_empty());
}

#[test]
fn a_report_is_sent_once() {
    let s = setup(false);

    let first = s.services.run_job(Job::Report(ReportKind::Daily));
    let second = s.services.run_job(Job::Report(ReportKind::Daily));

    assert!(
        matches!(&first, JobResult::Done(m) if m.starts_with("Sent")),
        "{first:?}"
    );
    assert!(
        matches!(&second, JobResult::Done(m) if m.starts_with("Already sent")),
        "{second:?}"
    );
    assert_eq!(s.rig.sent.sent().len(), 1);
}

#[test]
fn a_report_without_email_fails() {
    let s = setup(false);
    *s.rig.mail_off.lock().unwrap() = true;

    assert!(matches!(
        s.services.run_job(Job::Report(ReportKind::Daily)),
        JobResult::Failed(_)
    ));
}

#[test]
fn the_backup_job_asks_for_a_stamped_copy_and_keeps_fourteen() {
    let s = setup(false);

    let result = s.services.run_job(Job::Backup);

    assert_eq!(
        result,
        JobResult::Done("Backed up as 20261121-120000".to_owned())
    );
    assert_eq!(
        *s.rig.backups.lock().unwrap(),
        [("20261121-120000".to_owned(), 14)]
    );
}

// --- The webhook handler ----------------------------------------------------------

#[test]
fn a_webhook_sync_of_an_unlinked_item_is_skipped() {
    let s = setup(false);

    assert_eq!(s.services.sync("other"), SyncAttempt::Skipped);
}

#[test]
fn a_webhook_sync_returns_the_result_and_a_failure_keeps_the_messages() {
    let s = setup(false);
    one_page(&s);
    let SyncAttempt::Synced(result) = s.services.sync("item-1") else {
        panic!("not synced");
    };
    assert_eq!(result.added, 1);

    s.rig
        .plaid
        .fail("sync_transactions", PlaidError::new("down").transient());
    assert_eq!(s.services.sync("item-1"), SyncAttempt::Failed);
    *s.rig.linked.lock().unwrap() = Err("locked".to_owned());
    assert_eq!(s.services.sync("item-1"), SyncAttempt::Failed);
}

#[test]
fn a_webhook_for_a_login_that_is_needed_skips_marks_and_emails() {
    let s = setup(false);
    s.rig.plaid.fail(
        "sync_transactions",
        PlaidError::new("login").with_code("ITEM_LOGIN_REQUIRED"),
    );

    assert_eq!(s.services.sync("item-1"), SyncAttempt::Skipped);

    assert_eq!(stored_status(&s).unwrap().0, ItemStatus::LoginRequired);
    assert_eq!(s.rig.sent.sent().len(), 1);
}

#[test]
fn a_status_webhook_is_emailed_then_stored() {
    let s = setup(false);

    let done = s.services.set_item_status(
        &webhook("ERROR"),
        &set(ItemStatus::LoginRequired, Some("ITEM_LOGIN_REQUIRED")),
    );

    assert!(done);
    assert_eq!(
        stored_status(&s),
        Some((
            ItemStatus::LoginRequired,
            Some("ITEM_LOGIN_REQUIRED".to_owned())
        ))
    );
    assert_eq!(s.rig.sent.sent().len(), 1);
}

/// SERVER-B007.
#[test]
fn a_repeated_status_is_not_emailed_again() {
    let s = setup(false);
    let action = set(ItemStatus::LoginRequired, Some("ITEM_LOGIN_REQUIRED"));
    s.services.set_item_status(&webhook("ERROR"), &action);

    assert!(s.services.set_item_status(&webhook("ERROR"), &action));

    assert_eq!(s.rig.sent.sent().len(), 1);
}

mod status_email_retries {
    use super::*;
    use goldman::server::services::MAIL_ATTEMPTS;
    use goldman::storage::MemoryDb;
    use jiff::SignedDuration;

    /// Services whose mailer is `notifier`, on a clock the test moves.
    fn with_mailer(
        s: &Setup,
        notifier: Arc<crate::support::FakeNotifier>,
    ) -> (Services<Backed, Arc<MemoryDb>>, Arc<FixedClock>) {
        let rig = Rig::new(notifier, s.rig.linked.lock().unwrap().clone());
        let clock = Arc::new(FixedClock::new(t0(), TimeZone::UTC));
        let services = Services::new(
            Backed(rig),
            s.db.clone(),
            clock.clone(),
            settings(false),
            goldman::server::Bus::new(),
        );
        (services, clock)
    }

    fn pending_disconnect(services: &Services<Backed, Arc<MemoryDb>>) -> bool {
        services.set_item_status(
            &webhook("PENDING_DISCONNECT"),
            &set(ItemStatus::PendingDisconnect, Some("PENDING_DISCONNECT")),
        )
    }

    #[test]
    fn a_failed_email_still_stores_the_status_and_waits_to_be_sent_again() {
        let s = setup(false);
        let notifier = Arc::new(crate::support::FakeNotifier::failing_first(1));
        let (services, _) = with_mailer(&s, notifier.clone());

        assert!(pending_disconnect(&services));

        assert_eq!(stored_status(&s).unwrap().0, ItemStatus::PendingDisconnect);
        assert_eq!(services.mail_waiting(), 1);
        assert!(notifier.sent().is_empty());
    }

    #[test]
    fn the_email_is_sent_again_a_minute_later() {
        let s = setup(false);
        let notifier = Arc::new(crate::support::FakeNotifier::failing_first(1));
        let (services, clock) = with_mailer(&s, notifier.clone());
        pending_disconnect(&services);

        clock.advance(SignedDuration::from_secs(59));
        services.retry_mail();
        let too_soon = notifier.sent().len();
        clock.advance(SignedDuration::from_secs(1));
        services.retry_mail();

        assert_eq!(too_soon, 0);
        assert_eq!(notifier.sent().len(), 1);
        assert_eq!(services.mail_waiting(), 0);
    }

    #[test]
    fn each_failure_doubles_the_wait_until_goldman_gives_up() {
        let s = setup(false);
        let notifier = Arc::new(crate::support::FakeNotifier::failing("smtp down"));
        let (services, clock) = with_mailer(&s, notifier.clone());
        pending_disconnect(&services);

        let mut tried_at = Vec::new();
        for minute in 1..=120 {
            clock.advance(SignedDuration::from_mins(1));
            let before = *notifier.tries.lock().unwrap();
            services.retry_mail();
            if *notifier.tries.lock().unwrap() > before {
                tried_at.push(minute);
            }
        }

        // After the first try at 0: 1, then 1+2, 3+4, 7+8, 15+16, 31+32 minutes.
        assert_eq!(tried_at, [1, 3, 7, 15, 31, 63]);
        assert_eq!(*notifier.tries.lock().unwrap(), MAIL_ATTEMPTS);
        assert_eq!(services.mail_waiting(), 0);
    }

    #[test]
    fn the_scheduler_poll_sends_the_retries() {
        use goldman::server::schedule::JobRunner as _;
        let s = setup(false);
        let notifier = Arc::new(crate::support::FakeNotifier::failing_first(1));
        let (services, clock) = with_mailer(&s, notifier.clone());
        pending_disconnect(&services);

        clock.advance(SignedDuration::from_mins(1));
        services.poll();

        assert_eq!(notifier.sent().len(), 1);
    }
}

#[test]
fn a_status_without_email_set_up_is_still_stored() {
    let s = setup(false);
    *s.rig.mail_off.lock().unwrap() = true;

    assert!(s.services.set_item_status(
        &webhook("PENDING_DISCONNECT"),
        &set(ItemStatus::PendingDisconnect, Some("PENDING_DISCONNECT")),
    ));

    assert_eq!(stored_status(&s).unwrap().0, ItemStatus::PendingDisconnect);
}

#[test]
fn a_status_for_an_unlinked_item_is_acked_and_ignored() {
    let s = setup(false);
    let mut other = webhook("LOGIN_REPAIRED");
    other.item_id = Some("nope".to_owned());

    assert!(
        s.services
            .set_item_status(&other, &set(ItemStatus::Ok, None))
    );
    assert_eq!(stored_status(&s), None);
}

#[test]
fn the_idle_sync_lists_the_linked_items_or_none_when_unreadable() {
    let s = setup(false);
    assert_eq!(s.services.linked_items(), Some(vec!["item-1".to_owned()]));

    *s.rig.linked.lock().unwrap() = Err("locked".to_owned());
    assert_eq!(s.services.linked_items(), None);
}

// --- Operations the API asks for -------------------------------------------------------

#[test]
fn a_requested_sync_reports_how_it_went() {
    let s = setup(false);
    one_page(&s);

    let report = s.services.sync_now(None, false).unwrap();

    assert!(report.ok);
    assert_eq!(report.items, ["First Platypus Bank: +1 ~0 -0"]);
    assert_eq!(report.environment, "sandbox");
    assert_eq!(report.alerts, Some(AlertReport::default()));
    assert_eq!(report.error, None);
}

/// What `run` logs, one line per event.
fn logged(run: impl FnOnce()) -> Vec<String> {
    #[derive(Clone, Default)]
    struct Lines(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let lines = Lines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_target(false)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, run);
    let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
    text.lines().map(|l| l.trim().to_owned()).collect()
}

#[test]
fn a_requested_sync_is_in_the_log_from_start_to_finish() {
    let s = setup(false);
    one_page(&s);

    let lines = logged(|| {
        s.services.sync_now(None, false).unwrap();
        s.services.sync_now(Some("nope"), false).unwrap_err();
    });

    let at = |text: &str| {
        lines
            .iter()
            .position(|l| l == text)
            .unwrap_or_else(|| panic!("{text:?} is not in {lines:#?}"))
    };
    let started = at("INFO Sync started, as a client asked");
    let synced = at("INFO synced First Platypus Bank +1 ~0 -0");
    let finished = at("INFO Sync finished: First Platypus Bank: +1 ~0 -0");
    assert!(started < synced && synced < finished);
    at("ERROR Sync failed: No linked Item nope in the sandbox environment");
}

#[test]
fn a_requested_sync_lists_each_item_s_numbers_for_the_page() {
    let s = setup(false);
    one_page(&s);

    let report = s.services.sync_now(None, false).unwrap();

    assert_eq!(report.item_results.len(), 1);
    let r = &report.item_results[0];
    assert_eq!(r.institution, "First Platypus Bank");
    assert_eq!((r.added, r.modified, r.removed), (1, 0, 0));
    assert_eq!(r.outcome, ItemResultKind::Ok);
    assert_eq!(r.error, None);
}

#[test]
fn a_failing_item_is_listed_with_its_error() {
    let s = setup(false);
    s.rig
        .plaid
        .fail("sync_transactions", PlaidError::new("bad request"));

    let report = s.services.sync_now(None, false).unwrap();

    assert_eq!(report.item_results.len(), 1);
    assert_eq!(report.item_results[0].outcome, ItemResultKind::Failed);
    assert!(
        report.item_results[0]
            .error
            .as_deref()
            .unwrap()
            .contains("bad request")
    );
}

#[test]
fn the_sync_job_keeps_the_per_item_detail_for_the_run_history() {
    let s = setup(false);
    one_page(&s);

    let _ = s.services.run_job(Job::Sync);
    let detail = goldman::server::schedule::JobRunner::detail(&s.services, Job::Sync);

    let detail = detail.expect("sync has detail");
    assert_eq!(detail[0].institution, "First Platypus Bank");
    assert_eq!(detail[0].added, 1);
}

#[test]
fn a_requested_sync_of_one_item_syncs_only_that_item() {
    let s = setup(false);
    two_items(&s);
    one_page(&s);

    let report = s.services.sync_now(Some("item-1"), false).unwrap();

    assert_eq!(report.items, ["First Platypus Bank: +1 ~0 -0"]);
}

#[test]
fn a_requested_sync_of_an_unknown_item_is_not_found() {
    let s = setup(false);

    let error = s.services.sync_now(Some("nope"), false).unwrap_err();

    assert_eq!(
        error.to_string(),
        "No linked Item nope in the sandbox environment"
    );
}

#[test]
fn a_requested_sync_with_nothing_linked_syncs_nothing() {
    let s = setup(false);
    *s.rig.linked.lock().unwrap() = Ok(Vec::new());

    let report = s.services.sync_now(None, false).unwrap();

    assert!(report.ok);
    assert!(report.items.is_empty());
    assert!(s.rig.plaid.called("sync_transactions").is_empty());
}

#[test]
fn a_failed_refresh_is_listed_and_the_sync_still_runs() {
    let s = setup(true);
    one_page(&s);
    s.rig
        .plaid
        .fail("refresh_transactions", PlaidError::new("not enabled"));

    let report = s.services.sync_now(None, true).unwrap();

    assert!(!report.ok);
    assert_eq!(report.refresh_errors.len(), 1);
    assert!(
        report.refresh_errors[0].starts_with("First Platypus Bank: refresh failed: "),
        "{:?}",
        report.refresh_errors
    );
    assert_eq!(report.items, ["First Platypus Bank: +1 ~0 -0"]);
}

#[test]
fn a_requested_sync_with_a_failing_item_is_not_ok() {
    let s = setup(false);
    s.rig
        .plaid
        .fail("sync_transactions", PlaidError::new("bad request"));

    assert!(!s.services.sync_now(None, false).unwrap().ok);
}

#[test]
fn a_requested_refresh_needs_refresh_to_be_on() {
    let s = setup(false);

    let error = s.services.sync_now(None, true).unwrap_err();

    assert!(matches!(error, Error::Config(m) if m.starts_with("--refresh calls Plaid")));
}

#[test]
fn a_locked_store_is_an_error_for_a_requested_sync() {
    let s = setup(false);
    *s.rig.plaid_locked.lock().unwrap() = true;

    assert!(matches!(
        s.services.sync_now(None, false),
        Err(Error::Secret(_))
    ));
}

#[test]
fn the_test_email_is_sent_and_needs_email_set_up() {
    let s = setup(false);
    let to = s.services.email_test().unwrap();
    assert_eq!(s.rig.sent.sent()[0].subject, "Goldman test email");
    assert_eq!(to, ["me@example.com"]);

    *s.rig.mail_off.lock().unwrap() = true;
    assert!(matches!(s.services.email_test(), Err(Error::Config(_))));
}

#[test]
fn a_report_can_be_forced_and_asked_for_by_date() {
    let s = setup(false);
    let day = jiff::civil::date(2026, 10, 15);

    let first = s
        .services
        .send_report(ReportKind::Monthly, Some(day), false)
        .unwrap();
    let again = s
        .services
        .send_report(ReportKind::Monthly, Some(day), false)
        .unwrap();
    s.services
        .send_report(ReportKind::Monthly, Some(day), true)
        .unwrap();

    assert_eq!(first.outcome, ReportOutcome::Sent);
    assert_eq!(first.period, "2026-10");
    assert_eq!(again.outcome, ReportOutcome::AlreadySent);
    assert_eq!(s.rig.sent.sent().len(), 2);
    assert!(
        s.rig.sent.sent()[0].subject.contains("2026-10"),
        "{}",
        s.rig.sent.sent()[0].subject
    );
}

#[test]
fn checking_alerts_with_nothing_due_says_so() {
    let s = setup(false);

    assert_eq!(
        s.services.check_alerts(false).unwrap(),
        AlertReport::default()
    );
    assert!(s.services.check_alerts(true).unwrap().subjects.is_empty());
}

// --- The remaining operations ----------------------------------------------------------

fn error_of<T: std::fmt::Debug>(result: Result<T>) -> Error {
    result.unwrap_err()
}

#[test]
fn a_sample_alert_is_sent_with_a_test_tag() {
    let s = setup(false);

    let to = s.services.alerts_test().unwrap();

    assert_eq!(to, ["me@example.com"]);
    let sent = s.rig.sent.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].subject.ends_with("[test]"), "{}", sent[0].subject);
    assert!(sent[0].covers.is_empty());
}

#[test]
fn a_sample_alert_without_email_set_up_is_a_config_error() {
    let s = setup(false);
    *s.rig.mail_off.lock().unwrap() = true;

    assert!(matches!(
        error_of(s.services.alerts_test()),
        Error::Config(_)
    ));
}

#[test]
fn reclassifying_with_nothing_to_classify_says_so() {
    let s = setup(false);

    let done = s.services.reclassify(ALL_TIME, None, Method::Both).unwrap();

    assert_eq!(
        done.summary,
        "Categorized 0: 0 rule, 0 decision model, 0 need a category"
    );
    assert_eq!(done.alerts, Some(AlertReport::default()));
}

const ALL_TIME: Redo = Redo::Between {
    since: None,
    until: None,
};

#[test]
fn a_finished_reclassify_leaves_its_final_counts() {
    let s = setup(false);
    one_page(&s);
    s.services.run_job(Job::Sync);
    let before = s.services.reclassify_progress();

    s.services.reclassify(ALL_TIME, None, Method::Both).unwrap();

    let after = s.services.reclassify_progress();
    assert_eq!((before.progress, before.last), (None, None));
    assert_eq!(after.progress, None);
    let last = after.last.unwrap();
    assert_eq!((last.total, last.done), (1, 1));
}

#[test]
fn a_refused_reclassify_leaves_no_counts_behind() {
    let s = setup(false);
    s.services.reclassify(ALL_TIME, None, Method::Both).unwrap();
    let backwards = Redo::Between {
        since: Some("2026-11-02".parse().unwrap()),
        until: Some("2026-11-01".parse().unwrap()),
    };

    let refused = s.services.reclassify(backwards, None, Method::Both);

    assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
    let after = s.services.reclassify_progress();
    assert_eq!((after.progress, after.last), (None, None));
}

#[test]
fn a_link_token_for_a_new_item_asks_plaid_without_a_token() {
    let s = setup(false);

    let token = s.services.link_token(None).unwrap();

    assert_eq!(token, "link-sandbox-1");
    assert_eq!(
        s.rig.plaid.called("create_link_token"),
        [(String::new(), None)]
    );
}

#[test]
fn a_link_token_for_update_mode_passes_the_items_access_token() {
    let s = setup(false);

    s.services.link_token(Some("item-1")).unwrap();

    assert_eq!(
        s.rig.plaid.called("create_link_token"),
        [(FAKE_ACCESS_TOKEN.to_owned(), None)]
    );
}

#[test]
fn a_link_token_for_an_unknown_item_is_not_found() {
    let s = setup(false);

    assert!(matches!(
        error_of(s.services.link_token(Some("nope"))),
        Error::NotFound(_)
    ));
    assert!(s.rig.plaid.called("create_link_token").is_empty());
}

#[test]
fn a_link_token_while_the_store_is_locked_is_a_secret_error() {
    let s = setup(false);
    *s.rig.plaid_locked.lock().unwrap() = true;

    assert!(matches!(
        error_of(s.services.link_token(None)),
        Error::Secret(_)
    ));
}

fn link_metadata() -> serde_json::Value {
    serde_json::json!({
        "institution": {"institution_id": "ins_2", "name": "Second Bank"},
        "accounts": [{"id": "a-1", "name": "Checking", "mask": "1111", "type": "depository", "subtype": "checking"}],
    })
}

fn script_new_item(s: &Setup) {
    s.rig.plaid.script_exchange("item-2", "access-sandbox-new");
    s.rig.plaid.script_item(
        "access-sandbox-new",
        goldman::services::plaid::ItemInfo {
            item_id: "item-2".to_owned(),
            institution_id: Some("ins_2".to_owned()),
            error_code: None,
        },
    );
    s.rig.plaid.script_institution("Second Bank (looked up)");
    s.rig
        .plaid
        .set_accounts("access-sandbox-new", vec![account_info("a-1")]);
}

fn stored(s: &Setup, item_id: &str) -> Option<TokenEntry> {
    s.rig
        .linked
        .lock()
        .unwrap()
        .clone()
        .unwrap()
        .into_iter()
        .find(|e| e.item_id == item_id)
}

#[test]
fn exchanging_a_public_token_stores_the_item_with_what_plaid_knows() {
    let s = setup(false);
    script_new_item(&s);

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &[])
        .unwrap();

    assert_eq!(result.item_id, "item-2");
    assert_eq!(
        result.institution_name.as_deref(),
        Some("Second Bank (looked up)")
    );
    assert_eq!(result.accounts, ["Plaid Checking"]);
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    let entry = stored(&s, "item-2").unwrap();
    assert_eq!(entry.access_token.expose(), "access-sandbox-new");
    assert_eq!(entry.linked_at, Some(t0()));
}

#[test]
fn a_link_whose_details_cannot_be_looked_up_is_kept_with_a_warning() {
    let s = setup(false);
    s.rig.plaid.script_exchange("item-2", "access-sandbox-new");

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &[])
        .unwrap();

    assert_eq!(result.institution_name.as_deref(), Some("Second Bank"));
    assert_eq!(result.accounts, ["Checking"]);
    assert_eq!(result.warnings.len(), 1);
    assert!(stored(&s, "item-2").is_some());
}

#[test]
fn a_replaced_item_is_removed_at_plaid_and_from_the_store() {
    let s = setup(false);
    script_new_item(&s);

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &["item-1".to_owned()])
        .unwrap();

    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    assert_eq!(
        s.rig.plaid.called("remove_item"),
        [(FAKE_ACCESS_TOKEN.to_owned(), None)]
    );
    assert!(stored(&s, "item-1").is_none());
    assert_eq!(stored(&s, "item-2").unwrap().replaces, ["item-1"]);
}

#[test]
fn a_replaced_item_plaid_already_removed_is_still_dropped_from_the_store() {
    let s = setup(false);
    script_new_item(&s);
    s.rig.plaid.fail(
        "remove_item",
        PlaidError::new("gone").with_code("ITEM_NOT_FOUND"),
    );

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &["item-1".to_owned()])
        .unwrap();

    assert!(result.warnings.is_empty());
    assert!(stored(&s, "item-1").is_none());
}

#[test]
fn a_replaced_item_plaid_cannot_remove_stays_listed_with_a_warning() {
    let s = setup(false);
    script_new_item(&s);
    s.rig
        .plaid
        .fail("remove_item", PlaidError::new("down").with_code("INTERNAL"));

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &["item-1".to_owned()])
        .unwrap();

    assert_eq!(result.warnings.len(), 1);
    assert!(stored(&s, "item-1").is_some());
}

#[test]
fn replacing_an_unknown_item_is_refused_before_plaid_is_asked() {
    let s = setup(false);
    script_new_item(&s);

    let error = error_of(
        s.services
            .link_exchange("p", &link_metadata(), &["nope".to_owned()]),
    );

    assert!(matches!(error, Error::NotFound(_)));
    assert!(s.rig.plaid.called("exchange_public_token").is_empty());
}

#[test]
fn an_exchange_plaid_refuses_is_a_plaid_error() {
    let s = setup(false);

    assert!(matches!(
        error_of(s.services.link_exchange("bad", &link_metadata(), &[])),
        Error::Plaid(_)
    ));
}

#[test]
fn a_link_the_store_cannot_save_names_the_item_and_never_the_token() {
    let s = setup(false);
    script_new_item(&s);
    *s.rig.store_read_only.lock().unwrap() = true;

    let error = error_of(s.services.link_exchange("p", &link_metadata(), &[]));

    let Error::TokenStore(message) = error else {
        panic!("{error:?}");
    };
    assert!(message.contains("item-2"), "{message}");
    assert!(!message.contains("access-sandbox-new"), "{message}");
}

// --- Linking a removed bank again ------------------------------------------------

/// What a sync stored for `item_id` at Second Bank: one account with a $12 purchase on
/// each of `days`.
fn had_account(s: &Setup, item_id: &str, name: &str, mask: &str, days: &[(i16, i8, i8)]) {
    let account_id = format!("{item_id}-acct");
    let mut tx = s.db.begin().unwrap();
    tx.upsert_item(&goldman::domain::Item {
        institution_id: Some("ins_2".to_owned()),
        ..item(item_id)
    })
    .unwrap();
    tx.upsert_account(&goldman::domain::Account {
        name: name.to_owned(),
        mask: Some(mask.to_owned()),
        ..account(&account_id, item_id)
    })
    .unwrap();
    for (y, m, d) in days {
        tx.upsert_transaction(&goldman::domain::Transaction {
            account_id: account_id.clone(),
            ..txn(&format!("{item_id}-{m}-{d}"), "12.00", day(*y, *m, *d))
        })
        .unwrap();
    }
    tx.commit().unwrap();
}

fn taken(pairs: &[(&str, &str)]) -> Vec<Resume> {
    pairs
        .iter()
        .map(|(new, old)| Resume {
            account_id: (*new).to_owned(),
            takes_over: (*old).to_owned(),
        })
        .collect()
}

#[test]
fn linking_a_removed_bank_again_records_what_it_takes_over() {
    let s = setup(false);
    script_new_item(&s);
    had_account(&s, "gone", "Plaid Checking", "0000", &[]);

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &[])
        .unwrap();

    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    let entry = stored(&s, "item-2").unwrap();
    assert_eq!(entry.resumes, Some(taken(&[("a-1", "gone-acct")])));
}

#[test]
fn the_next_sync_after_linking_again_hides_what_is_downloaded_twice() {
    let s = setup(false);
    one_page(&s);
    script_new_item(&s);
    had_account(
        &s,
        "gone",
        "Plaid Checking",
        "0000",
        &[(2026, 10, 1), (2026, 11, 20)],
    );
    let mut again = page();
    again.accounts = vec![account_info("a-1")];
    again.added = vec![goldman::services::plaid::PlaidTransaction {
        account_id: "a-1".to_owned(),
        ..plaid_txn("again", "12.00")
    }];
    s.rig
        .plaid
        .script_pages("access-sandbox-new", [again], None);
    s.services
        .link_exchange("public-1", &link_metadata(), &[])
        .unwrap();

    s.services.run_job(Job::Sync);

    let tx = s.db.begin().unwrap();
    let removed = |id: &str| tx.transaction(id).unwrap().unwrap().removed_at.is_some();
    assert!(!removed("gone-10-1"));
    assert!(removed("gone-11-20"));
    assert!(!removed("again"));
}

#[test]
fn a_new_account_no_removed_one_matches_is_named_in_the_result() {
    let s = setup(false);
    script_new_item(&s);
    had_account(&s, "gone", "Plaid Saving", "1111", &[]);

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &[])
        .unwrap();

    assert_eq!(
        result.warnings,
        ["Not matched to a removed account, so nothing was hidden: Plaid Checking ··0000"]
    );
    assert_eq!(stored(&s, "item-2").unwrap().resumes, Some(taken(&[])));
}

#[test]
fn a_first_link_at_an_institution_takes_nothing_over() {
    let s = setup(false);
    script_new_item(&s);

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &[])
        .unwrap();

    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    assert_eq!(stored(&s, "item-2").unwrap().resumes, Some(taken(&[])));
}

#[test]
fn accounts_of_a_bank_that_is_still_linked_are_not_taken_over() {
    let s = setup(false);
    script_new_item(&s);
    had_account(&s, "item-1", "Plaid Checking", "0000", &[]);

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &[])
        .unwrap();

    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    assert_eq!(stored(&s, "item-2").unwrap().resumes, Some(taken(&[])));
}

#[test]
fn a_replaced_link_hands_its_accounts_over() {
    let s = setup(false);
    script_new_item(&s);
    had_account(&s, "item-1", "Plaid Checking", "0000", &[]);

    s.services
        .link_exchange("public-1", &link_metadata(), &["item-1".to_owned()])
        .unwrap();

    let entry = stored(&s, "item-2").unwrap();
    assert_eq!(entry.resumes, Some(taken(&[("a-1", "item-1-acct")])));
}

#[test]
fn what_a_link_takes_over_is_recorded_from_links_report_when_plaid_cannot_be_asked() {
    let s = setup(false);
    s.rig.plaid.script_exchange("item-2", "access-sandbox-new");
    had_account(&s, "gone", "Checking", "1111", &[]);

    let result = s
        .services
        .link_exchange("public-1", &link_metadata(), &[])
        .unwrap();

    assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
    let entry = stored(&s, "item-2").unwrap();
    assert_eq!(entry.resumes, Some(taken(&[("a-1", "gone-acct")])));
}

fn two_items(s: &Setup) {
    s.rig
        .linked
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .push(entry("item-2", &fake_token(2)));
}

#[test]
fn webhooks_for_every_item_go_to_the_configured_url() {
    let s = setup(false);
    two_items(&s);

    let outcome = s.services.set_webhooks(None).unwrap();

    assert_eq!(outcome.items.len(), 2);
    assert!(outcome.items.iter().all(|i| i.error.is_none()));
    assert_eq!(
        s.rig.plaid.called("update_webhook"),
        [
            (
                FAKE_ACCESS_TOKEN.to_owned(),
                Some("https://relay.example/webhook".to_owned())
            ),
            (
                fake_token(2),
                Some("https://relay.example/webhook".to_owned())
            ),
        ]
    );
}

#[test]
fn webhooks_for_named_items_touch_each_once() {
    let s = setup(false);
    two_items(&s);

    let outcome = s
        .services
        .set_webhooks(Some(&["item-2".to_owned(), "item-2".to_owned()]))
        .unwrap();

    assert_eq!(outcome.items.len(), 1);
    assert_eq!(s.rig.plaid.called("update_webhook").len(), 1);
}

#[test]
fn webhooks_for_an_unknown_item_change_nothing() {
    let s = setup(false);

    let error = error_of(s.services.set_webhooks(Some(&["nope".to_owned()])));

    assert!(matches!(error, Error::NotFound(_)));
    assert!(s.rig.plaid.called("update_webhook").is_empty());
}

#[test]
fn webhooks_without_a_configured_url_are_a_config_error() {
    let s = setup(false);
    let services = Services::new(
        Backed(s.rig.clone()),
        s.db.clone(),
        Arc::new(FixedClock::new(t0(), TimeZone::UTC)),
        Settings {
            webhook_url: String::new(),
            ..settings(false)
        },
        goldman::server::Bus::new(),
    );

    assert!(matches!(
        error_of(services.set_webhooks(None)),
        Error::Config(_)
    ));
}

#[test]
fn a_webhook_update_that_fails_for_one_item_is_listed_and_the_rest_go_on() {
    let s = setup(false);
    two_items(&s);
    s.rig
        .plaid
        .fail("update_webhook", PlaidError::new("nope").with_code("X"));

    let outcome = s.services.set_webhooks(None).unwrap();

    assert_eq!(outcome.items.len(), 2);
    assert_eq!(outcome.items[0].name, "First Platypus Bank (item-1)");
    assert!(outcome.items.iter().all(|i| i.error.is_some()));
}

#[test]
fn a_fired_webhook_names_the_item_and_code() {
    let s = setup(false);

    let message = s.services.fire_webhook("item-1", "DEFAULT_UPDATE").unwrap();

    assert_eq!(
        message,
        "Plaid fired TRANSACTIONS/DEFAULT_UPDATE for First Platypus Bank (item-1)"
    );
    assert_eq!(
        s.rig.plaid.called("sandbox_fire_webhook"),
        [(
            FAKE_ACCESS_TOKEN.to_owned(),
            Some("DEFAULT_UPDATE".to_owned())
        )]
    );
}

#[test]
fn a_webhook_code_plaid_does_not_know_is_refused() {
    let s = setup(false);

    assert!(matches!(
        error_of(s.services.fire_webhook("item-1", "BOGUS")),
        Error::Invalid(_)
    ));
    assert!(s.rig.plaid.called("sandbox_fire_webhook").is_empty());
}

#[test]
fn firing_a_webhook_outside_the_sandbox_is_refused() {
    let s = setup(false);
    let services = Services::new(
        Backed(s.rig.clone()),
        s.db.clone(),
        Arc::new(FixedClock::new(t0(), TimeZone::UTC)),
        Settings {
            environment: PlaidEnvironment::Production,
            ..settings(false)
        },
        goldman::server::Bus::new(),
    );

    assert!(matches!(
        error_of(services.fire_webhook("item-1", "DEFAULT_UPDATE")),
        Error::Invalid(_)
    ));
}

#[test]
fn firing_a_webhook_for_an_unknown_item_is_not_found() {
    let s = setup(false);

    assert_eq!(
        error_of(s.services.fire_webhook("nope", "DEFAULT_UPDATE")).to_string(),
        "No sandbox Item nope (see goldman link list)"
    );
}

fn netflix(inflow: bool) -> goldman::domain::recurring::RecurringStream {
    use goldman::domain::recurring::{Frequency, RecurringStream, StreamStatus};
    RecurringStream {
        stream_id: "s-1".to_owned(),
        account_id: "acct-1".to_owned(),
        description: "NETFLIX".to_owned(),
        merchant_name: Some("Netflix".to_owned()),
        frequency: Frequency::Monthly,
        average_amount: Money::parse("-15.49").unwrap(),
        last_amount: Money::parse("-15.49").unwrap(),
        first_date: day(2026, 1, 5),
        last_date: day(2026, 11, 5),
        predicted_next_date: Some(day(2026, 12, 5)),
        is_active: true,
        status: StreamStatus::Mature,
        inflow,
    }
}

fn seed(s: &Setup) {
    let mut tx = s.db.begin().unwrap();
    seed_account(&mut tx);
    tx.commit().unwrap();
}

#[test]
fn recurring_charges_are_listed_with_the_account_name_and_a_monthly_total() {
    let s = setup(false);
    seed(&s);
    s.rig
        .plaid
        .script_recurring(FAKE_ACCESS_TOKEN, vec![netflix(false), netflix(true)]);

    let report = s.services.recurring(false, false).unwrap();

    assert_eq!(report.streams.len(), 1);
    assert_eq!(report.streams[0].name, "Netflix");
    assert_eq!(report.streams[0].account, "Plaid Checking");
    assert_eq!(report.streams[0].monthly_amount.as_deref(), Some("-15.49"));
    assert_eq!(report.monthly_total, "-$15.49");
    assert!(report.errors.is_empty());
}

#[test]
fn recurring_deposits_are_the_inflows() {
    let s = setup(false);
    seed(&s);
    s.rig
        .plaid
        .script_recurring(FAKE_ACCESS_TOKEN, vec![netflix(false), netflix(true)]);

    let report = s.services.recurring(true, false).unwrap();

    assert_eq!(report.streams.len(), 1);
}

#[test]
fn an_item_plaid_cannot_answer_for_is_reported_and_the_others_still_run() {
    let s = setup(false);
    seed(&s);
    s.rig.plaid.fail(
        "recurring_transactions",
        PlaidError::new("not ready").with_code("PRODUCT_NOT_READY"),
    );

    let report = s.services.recurring(false, false).unwrap();

    assert!(report.streams.is_empty());
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].starts_with("First Platypus Bank (item-1): "));
}

#[test]
fn an_item_with_no_stored_accounts_is_not_asked_about() {
    let s = setup(false);

    let report = s.services.recurring(false, false).unwrap();

    assert!(report.streams.is_empty());
    assert!(s.rig.plaid.called("recurring_transactions").is_empty());
}

#[test]
fn the_doctor_passes_a_healthy_setup() {
    let s = setup(false);
    seed(&s);
    *s.rig.smtp.lock().unwrap() = Some(Ok("logged in".to_owned()));

    let checks = s.services.doctor();

    assert!(goldman::doctor::all_passed(&checks), "{checks:#?}");
    let names: Vec<&str> = checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "config",
            "plaid-client-id",
            "plaid-secret",
            "smtp-password",
            "typesafe-api-key",
            "gcp-home-key",
            "token store",
            "database",
            "items",
            "smtp",
            "pubsub"
        ]
    );
}

#[test]
fn the_doctor_fails_a_missing_plaid_secret_and_a_locked_token_store() {
    let s = setup(false);
    s.rig
        .secrets_missing
        .lock()
        .unwrap()
        .push(SecretName::PlaidSecret);
    *s.rig.linked.lock().unwrap() = Err("locked".to_owned());

    let checks = s.services.doctor();

    let failed: Vec<&str> = checks
        .iter()
        .filter(|c| c.status == goldman::doctor::Status::Fail)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(failed, ["plaid-secret", "token store"]);
}

#[test]
fn the_doctor_reports_a_mail_login_that_fails() {
    let s = setup(false);
    *s.rig.smtp.lock().unwrap() = Some(Err("bad password".to_owned()));

    let checks = s.services.doctor();

    let smtp = checks.iter().find(|c| c.name == "smtp").unwrap();
    assert_eq!(smtp.status, goldman::doctor::Status::Fail);
    assert_eq!(smtp.detail, "bad password");
}

mod linked_items {
    use super::*;
    use goldman::protocol::LinkedAccount;
    use goldman::server::services::ItemState;
    use goldman::services::plaid::ItemInfo;
    use goldman::services::tokens::TokenAccount;

    fn with_accounts(masks: &[Option<&str>]) -> TokenEntry {
        TokenEntry {
            accounts: masks
                .iter()
                .enumerate()
                .map(|(n, mask)| TokenAccount {
                    account_id: format!("acc-{n}"),
                    mask: mask.map(str::to_owned),
                    ..TokenAccount::default()
                })
                .collect(),
            ..entry("item-1", FAKE_ACCESS_TOKEN)
        }
    }

    fn stored(s: &Setup) -> Vec<TokenEntry> {
        s.rig.linked.lock().unwrap().clone().unwrap()
    }

    #[test]
    fn items_are_listed_without_their_tokens_and_dated_in_the_servers_zone() {
        let db = Arc::new(goldman::storage::MemoryDb::new());
        let rig = Rig::new(Arc::default(), Ok(vec![with_accounts(&[Some("1111")])]));
        rig.linked.lock().unwrap().as_mut().unwrap()[0].linked_at =
            Some("2026-11-21T03:00:00Z".parse().unwrap());
        let zone = TimeZone::fixed(jiff::tz::offset(-5));
        let services = Services::new(
            Backed(rig),
            db,
            Arc::new(FixedClock::new(t0(), zone)),
            settings(false),
            goldman::server::Bus::new(),
        );

        let linked = services.link_items().unwrap();

        assert_eq!(
            (linked.environment.as_str(), linked.location.as_str()),
            ("sandbox", "the fake store")
        );
        let item = &linked.items[0];
        assert_eq!(item.linked, Some(day(2026, 11, 20)));
        assert_eq!(
            item.accounts,
            [LinkedAccount {
                account_id: "acc-0".to_owned(),
                name: None,
                official_name: None,
                mask: Some("1111".to_owned()),
                subtype: None,
                kind: None,
            }]
        );
        assert!(
            !serde_json::to_string(&linked)
                .unwrap()
                .contains(FAKE_ACCESS_TOKEN)
        );
    }

    #[test]
    fn duplicates_share_the_institution_and_a_mask_or_lack_masks() {
        let s = setup(false);
        let metadata = |masks: serde_json::Value| serde_json::json!({"institution": {"institution_id": "ins_1"}, "accounts": masks});
        let found = |entry: TokenEntry, meta: &serde_json::Value| {
            *s.rig.linked.lock().unwrap() = Ok(vec![entry]);
            s.services.link_duplicates(meta).unwrap().len()
        };
        let mask = |m: &str| serde_json::json!([{"id": "x", "mask": m}]);

        assert_eq!(
            found(with_accounts(&[Some("1111")]), &metadata(mask("1111"))),
            1
        );
        assert_eq!(
            found(with_accounts(&[Some("1111")]), &metadata(mask("2222"))),
            0
        );
        assert_eq!(found(with_accounts(&[None]), &metadata(mask("2222"))), 1);
        assert_eq!(
            found(with_accounts(&[Some("")]), &metadata(mask("2222"))),
            1
        );
        assert_eq!(
            found(
                with_accounts(&[Some("1111")]),
                &metadata(serde_json::json!([]))
            ),
            1
        );
        assert_eq!(
            found(
                with_accounts(&[Some("1111")]),
                &serde_json::json!({"institution": {"institution_id": "ins_9"}, "accounts": mask("1111")})
            ),
            0
        );
        assert_eq!(found(with_accounts(&[]), &serde_json::json!({})), 0);
    }

    #[test]
    fn update_done_refreshes_the_accounts_and_the_time() {
        let s = setup(false);
        s.rig
            .plaid
            .set_accounts(FAKE_ACCESS_TOKEN, vec![account_info("acc-1")]);

        let warnings = s.services.link_update_done("item-1").unwrap();

        assert!(warnings.is_empty());
        let entry = &stored(&s)[0];
        assert_eq!(entry.accounts[0].account_id, "acc-1");
        assert_eq!(entry.updated_at, Some(t0()));
    }

    #[test]
    fn update_done_keeps_the_accounts_when_plaid_cannot_say() {
        let s = setup(false);
        *s.rig.linked.lock().unwrap() = Ok(vec![with_accounts(&[Some("1111")])]);

        let warnings = s.services.link_update_done("item-1").unwrap();

        assert_eq!(
            warnings,
            ["Could not refresh the account list: Plaid accounts/get failed (ITEM_NOT_FOUND)"]
        );
        let entry = &stored(&s)[0];
        assert_eq!(entry.accounts.len(), 1);
        assert_eq!(entry.updated_at, Some(t0()));
    }

    #[test]
    fn status_is_ok_the_items_error_or_the_lookups() {
        let s = setup(false);
        *s.rig.linked.lock().unwrap() = Ok(vec![
            entry("item-1", "token-1"),
            entry("item-2", "token-2"),
            entry("item-3", "token-3"),
        ]);
        let info = |code: Option<&str>| ItemInfo {
            item_id: String::new(),
            institution_id: None,
            error_code: code.map(str::to_owned),
        };
        s.rig.plaid.script_item("token-1", info(None));
        s.rig
            .plaid
            .script_item("token-2", info(Some("ITEM_LOGIN_REQUIRED")));

        let states = s.services.link_status().unwrap();

        let state = |id: &str, status: &str| ItemState {
            item_id: id.to_owned(),
            status: status.to_owned(),
        };
        assert_eq!(
            states,
            [
                state("item-1", "ok"),
                state("item-2", "ITEM_LOGIN_REQUIRED"),
                state("item-3", "ITEM_NOT_FOUND"),
            ]
        );
    }

    #[test]
    fn remove_deletes_at_plaid_and_from_the_store() {
        let s = setup(false);

        s.services.link_remove("item-1").unwrap();

        assert!(stored(&s).is_empty());
        assert_eq!(
            s.rig.plaid.called("remove_item"),
            [(FAKE_ACCESS_TOKEN.to_owned(), None)]
        );
    }

    #[test]
    fn remove_of_an_item_plaid_no_longer_knows_still_deletes_it() {
        let s = setup(false);
        s.rig.plaid.fail(
            "remove_item",
            PlaidError::new("Plaid item/remove failed (ITEM_NOT_FOUND)")
                .with_code("ITEM_NOT_FOUND"),
        );

        s.services.link_remove("item-1").unwrap();

        assert!(stored(&s).is_empty());
    }

    #[test]
    fn remove_that_plaid_refuses_keeps_the_item() {
        let s = setup(false);
        s.rig.plaid.fail(
            "remove_item",
            PlaidError::new("Plaid item/remove failed (INTERNAL_SERVER_ERROR)")
                .with_code("INTERNAL_SERVER_ERROR"),
        );

        assert!(matches!(
            error_of(s.services.link_remove("item-1")),
            Error::Plaid(_)
        ));
        assert_eq!(stored(&s).len(), 1);
    }

    #[test]
    fn remove_of_an_unknown_item_is_not_found() {
        let s = setup(false);

        assert_eq!(
            error_of(s.services.link_remove("nope")).to_string(),
            "No sandbox Item nope (see goldman link list)"
        );
    }

    #[test]
    fn reset_login_works_only_in_the_sandbox() {
        let s = setup(false);
        s.services.link_reset_login("item-1").unwrap();
        assert_eq!(s.rig.plaid.called("sandbox_reset_login").len(), 1);

        let rig = Rig::new(Arc::default(), Ok(vec![entry("item-1", FAKE_ACCESS_TOKEN)]));
        let production = Services::new(
            Backed(rig.clone()),
            Arc::new(goldman::storage::MemoryDb::new()),
            Arc::new(FixedClock::new(t0(), TimeZone::UTC)),
            Settings {
                environment: PlaidEnvironment::Production,
                ..settings(false)
            },
            goldman::server::Bus::new(),
        );
        assert_eq!(
            error_of(production.link_reset_login("item-1")).to_string(),
            "reset-login works only with plaid.environment = \"sandbox\""
        );
        assert!(rig.plaid.called("sandbox_reset_login").is_empty());
    }

    const DOCUMENT: &str = r#"{"items": {
        "item-1": {"access_token": "a-1", "environment": "sandbox"},
        "item-2": {"access_token": "a-2", "environment": "sandbox", "institution_name": "Two"},
        "item-3": {"access_token": "a-3", "environment": "production"}
    }}"#;

    #[test]
    fn an_import_dry_run_says_what_is_new_and_writes_nothing() {
        let s = setup(false);

        let preview = s.services.link_import(DOCUMENT, true).unwrap();

        assert_eq!(preview.skipped, 1);
        let new: Vec<&str> = preview.new.iter().map(|v| v.item_id.as_str()).collect();
        assert_eq!(new, ["item-2", "item-3"]);
        assert_eq!(preview.new[1].environment, "production");
        assert_eq!(stored(&s).len(), 1);
        assert!(s.rig.plaid.called("get_item").is_empty());
    }

    #[test]
    fn an_import_saves_the_new_items_and_looks_up_this_environments() {
        let s = setup(false);

        let done = s.services.link_import(DOCUMENT, false).unwrap();

        let ids: Vec<String> = stored(&s).into_iter().map(|e| e.item_id).collect();
        assert_eq!(ids, ["item-1", "item-2", "item-3"]);
        assert_eq!(s.rig.plaid.called("get_item"), [("a-2".to_owned(), None)]);
        assert_eq!(
            done.warnings,
            [
                "item-2: Could not look up account details (the link is saved): \
              Plaid item/get failed (ITEM_NOT_FOUND)"
            ]
        );
        assert_eq!(done.lookup_skipped, None);
    }

    #[test]
    fn an_import_whose_items_are_all_known_writes_nothing() {
        let s = setup(false);
        *s.rig.store_read_only.lock().unwrap() = true;

        let done = s
            .services
            .link_import(
                r#"{"items": {"item-1": {"access_token": "x", "environment": "sandbox"}}}"#,
                false,
            )
            .unwrap();

        assert_eq!((done.skipped, done.new.len()), (1, 0));
    }

    #[test]
    fn an_import_of_a_bad_document_is_invalid() {
        let s = setup(false);

        let error = error_of(s.services.link_import("[]", false));

        assert!(matches!(error, Error::Invalid(_)), "{error:?}");
        assert_eq!(error.to_string(), "The upload must hold a JSON object");
    }
}
