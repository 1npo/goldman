//! The server's jobs and webhook handler, against a fake Plaid and a fake mailer.

#[path = "support/fake_plaid.rs"]
mod fake_plaid;
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fake_plaid::*;
use goldman::config::PlaidEnvironment;
use goldman::domain::alerts::AlertSettings;
use goldman::domain::classify::Classifier;
use goldman::domain::notify::{Notification, Notifier, NotifierError};
use goldman::domain::webhooks::{Action, Webhook};
use goldman::domain::{FixedClock, ItemStatus, Money};
use goldman::error::{Error, Result};
use goldman::secrets::Secret;
use goldman::server::listener::{ListenHandler, SyncAttempt};
use goldman::server::schedule::{Job, JobResult, ReportKind};
use goldman::server::services::{Backend, Operations, Services, Settings};
use goldman::services::plaid::PlaidError;
use goldman::storage::{Database, SqliteDb, Tx};
use goldman::sync::LinkedItem;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use support::*;

struct Rig {
    plaid: FakePlaid,
    sent: Arc<support::FakeNotifier>,
    linked: Mutex<std::result::Result<Vec<LinkedItem>, String>>,
    plaid_locked: Mutex<bool>,
    mail_off: Mutex<bool>,
    pauses: Mutex<Vec<Duration>>,
}

struct Backed(Arc<Rig>);

struct Mailer(Arc<support::FakeNotifier>);

impl Notifier for Mailer {
    fn send(&self, n: &Notification) -> std::result::Result<(), NotifierError> {
        self.0.send(n)
    }
}

impl Backend for Backed {
    type Plaid = Shared;

    fn plaid(&self) -> Result<Shared> {
        if *self.0.plaid_locked.lock().unwrap() {
            return Err(Error::Secret(
                "plaid-secret: the store is locked".to_owned(),
            ));
        }
        Ok(Shared(self.0.clone()))
    }

    fn linked(&self) -> Result<Vec<LinkedItem>> {
        self.0
            .linked
            .lock()
            .unwrap()
            .clone()
            .map_err(Error::TokenStore)
    }

    fn classifier(&self) -> Option<Box<dyn Classifier>> {
        None
    }

    fn notifier(&self) -> std::result::Result<Box<dyn Notifier>, String> {
        if *self.0.mail_off.lock().unwrap() {
            return Err("Email is not configured".to_owned());
        }
        Ok(Box::new(Mailer(self.0.sent.clone())))
    }

    fn pause(&self, how_long: Duration) {
        self.0.pauses.lock().unwrap().push(how_long);
    }
}

/// Lets the backend hand out the rig's one fake as a value.
struct Shared(Arc<Rig>);

macro_rules! delegate {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(fn $name(&self, $($arg: $ty),*) -> $ret { self.0.plaid.$name($($arg),*) })*
    };
}

impl goldman::services::plaid::Plaid for Shared {
    delegate! {
        create_link_token(user_id: &str, access_token: Option<&Secret>) -> goldman::services::plaid::PlaidResult<String>;
        exchange_public_token(public_token: &str) -> goldman::services::plaid::PlaidResult<(String, Secret)>;
        get_item(access_token: &Secret) -> goldman::services::plaid::PlaidResult<goldman::services::plaid::ItemInfo>;
        get_accounts(access_token: &Secret) -> goldman::services::plaid::PlaidResult<Vec<goldman::services::plaid::AccountInfo>>;
        institution_name(institution_id: &str) -> goldman::services::plaid::PlaidResult<Option<String>>;
        remove_item(access_token: &Secret) -> goldman::services::plaid::PlaidResult<()>;
        update_webhook(access_token: &Secret, url: &str) -> goldman::services::plaid::PlaidResult<()>;
        sync_transactions(access_token: &Secret, cursor: Option<&str>) -> goldman::services::plaid::PlaidResult<goldman::services::plaid::SyncPage>;
        refresh_transactions(access_token: &Secret) -> goldman::services::plaid::PlaidResult<()>;
        recurring_transactions(access_token: &Secret, account_ids: &[String]) -> goldman::services::plaid::PlaidResult<Vec<goldman::domain::recurring::RecurringStream>>;
        sandbox_reset_login(access_token: &Secret) -> goldman::services::plaid::PlaidResult<()>;
        sandbox_fire_webhook(access_token: &Secret, webhook_code: &str) -> goldman::services::plaid::PlaidResult<()>;
    }
}

struct Setup {
    rig: Arc<Rig>,
    services: Services<Backed>,
    db: SqliteDb,
    _dir: tempfile::TempDir,
}

fn setup(refresh_enabled: bool) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteDb::open(&dir.path().join("goldman.db")).unwrap();
    let linked = LinkedItem {
        item_id: "item-1".to_owned(),
        access_token: Secret::new(FAKE_ACCESS_TOKEN.to_owned()),
        institution_id: Some("ins_1".to_owned()),
        institution_name: Some("First Platypus Bank".to_owned()),
        replaces: Vec::new(),
    };
    let rig = Arc::new(Rig {
        plaid: FakePlaid::default(),
        sent: Arc::default(),
        linked: Mutex::new(Ok(vec![linked])),
        plaid_locked: Mutex::new(false),
        mail_off: Mutex::new(false),
        pauses: Mutex::default(),
    });
    let settings = Settings {
        environment: PlaidEnvironment::Sandbox,
        refresh_enabled,
        alerts: AlertSettings {
            thresholds: vec![0.8, 1.0],
            single_charge_over: Money::parse("500").unwrap(),
            category_limits: std::collections::BTreeMap::default(),
            week_start: Weekday::Monday,
        },
        week_start: Weekday::Monday,
    };
    let clock = Arc::new(FixedClock::new(t0(), TimeZone::UTC));
    let services = Services::new(
        Backed(rig.clone()),
        db.clone(),
        clock,
        settings,
        goldman::server::Bus::new(),
    );
    Setup {
        rig,
        services,
        db,
        _dir: dir,
    }
}

fn one_page(s: &Setup) {
    let mut first = page();
    first.added = vec![plaid_txn("t1", "12.00")];
    s.rig.plaid.script_pages(FAKE_ACCESS_TOKEN, [first], None);
}

fn webhook(status_code: &str) -> Webhook {
    Webhook {
        webhook_type: "ITEM".to_owned(),
        webhook_code: status_code.to_owned(),
        item_id: Some("item-1".to_owned()),
        environment: Some("sandbox".to_owned()),
        error_code: None,
    }
}

fn set(status: ItemStatus, code: Option<&str>) -> Action {
    Action::SetItemStatus {
        status,
        error_code: code.map(str::to_owned),
    }
}

fn stored_status(s: &Setup) -> Option<(ItemStatus, Option<String>)> {
    s.db.begin()
        .unwrap()
        .item("item-1")
        .unwrap()
        .map(|i| (i.status, i.error_code))
}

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

#[test]
fn an_unreadable_token_store_makes_a_job_retry() {
    let s = setup(false);
    *s.rig.linked.lock().unwrap() = Err("Cannot read the token store".to_owned());

    assert!(matches!(s.services.run_job(Job::Sync), JobResult::Retry(_)));
}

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
fn the_backup_job_copies_the_database_into_backups() {
    let s = setup(false);

    let result = s.services.run_job(Job::Backup);

    assert!(matches!(result, JobResult::Done(_)), "{result:?}");
    let copies = std::fs::read_dir(s.db.path().parent().unwrap().join("backups"))
        .unwrap()
        .count();
    assert_eq!(copies, 1);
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

#[test]
fn a_repeated_status_is_not_emailed_again() {
    let s = setup(false);
    let action = set(ItemStatus::LoginRequired, Some("ITEM_LOGIN_REQUIRED"));
    s.services.set_item_status(&webhook("ERROR"), &action);

    assert!(s.services.set_item_status(&webhook("ERROR"), &action));

    assert_eq!(s.rig.sent.sent().len(), 1);
}

#[test]
fn a_failed_status_email_leaves_the_webhook_to_be_delivered_again() {
    let s = setup(false);
    let failing = Arc::new(support::FakeNotifier::failing("smtp down"));
    // Swap the rig's mailer for one that fails.
    let rig = Arc::new(Rig {
        plaid: FakePlaid::default(),
        sent: failing,
        linked: Mutex::new(s.rig.linked.lock().unwrap().clone()),
        plaid_locked: Mutex::new(false),
        mail_off: Mutex::new(false),
        pauses: Mutex::default(),
    });
    let services = Services::new(
        Backed(rig),
        s.db.clone(),
        Arc::new(FixedClock::new(t0(), TimeZone::UTC)),
        Settings {
            environment: PlaidEnvironment::Sandbox,
            refresh_enabled: false,
            alerts: AlertSettings {
                thresholds: vec![],
                single_charge_over: Money::parse("500").unwrap(),
                category_limits: std::collections::BTreeMap::default(),
                week_start: Weekday::Monday,
            },
            week_start: Weekday::Monday,
        },
        goldman::server::Bus::new(),
    );

    let done = services.set_item_status(
        &webhook("PENDING_DISCONNECT"),
        &set(ItemStatus::PendingDisconnect, Some("PENDING_DISCONNECT")),
    );

    assert!(!done);
    assert_eq!(stored_status(&s), None);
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

// --- Through the server --------------------------------------------------------------

/// Serves queued messages at once; when none are queued it waits a moment and says so.
#[derive(Default)]
struct QueueSource {
    queue: Mutex<Vec<goldman::services::pubsub::InboundMessage>>,
    acked: Mutex<Vec<String>>,
}

impl goldman::services::pubsub::MessageSource for QueueSource {
    fn describe(&self) -> &'static str {
        "fake"
    }

    fn check(&self) -> std::result::Result<(), goldman::services::pubsub::SourceError> {
        Ok(())
    }

    fn pull(
        &self,
        _max: u32,
        _timeout: Duration,
    ) -> std::result::Result<
        Vec<goldman::services::pubsub::InboundMessage>,
        goldman::services::pubsub::SourceError,
    > {
        let batch = std::mem::take(&mut *self.queue.lock().unwrap());
        if batch.is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(batch)
    }

    fn ack(&self, ids: &[&str]) -> std::result::Result<(), goldman::services::pubsub::SourceError> {
        self.acked
            .lock()
            .unwrap()
            .extend(ids.iter().map(|s| (*s).to_owned()));
        Ok(())
    }

    fn extend(
        &self,
        _ids: &[&str],
        _seconds: u32,
    ) -> std::result::Result<(), goldman::services::pubsub::SourceError> {
        Ok(())
    }
}

#[test]
fn a_fake_webhook_produces_a_sync_and_an_event() {
    use std::io::BufRead as _;
    let s = setup(false);
    one_page(&s);
    let source = Arc::new(QueueSource::default());
    let events = goldman::server::Bus::new();
    let clock: Arc<dyn goldman::domain::Clock> =
        Arc::new(goldman::domain::SystemClock::new(TimeZone::UTC));
    let services = Arc::new(Services::new(
        Backed(s.rig.clone()),
        s.db.clone(),
        clock.clone(),
        Settings {
            environment: PlaidEnvironment::Sandbox,
            refresh_enabled: false,
            alerts: AlertSettings {
                thresholds: vec![],
                single_charge_over: Money::parse("500").unwrap(),
                category_limits: std::collections::BTreeMap::default(),
                week_start: Weekday::Monday,
            },
            week_start: Weekday::Monday,
        },
        events.clone(),
    ));
    let dir = tempfile::tempdir().unwrap();
    let server = goldman::server::RunningServer::start(&goldman::server::ServerOptions {
        data_dir: dir.path().to_path_buf(),
        bind: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        port: 0,
        database: s.db.path().to_path_buf(),
        clock,
        week_start: Weekday::Monday,
        schedule: goldman::server::schedule::Schedule::default(),
        jobs: None,
        ops: None,
        poll: Duration::from_secs(5),
        events,
        listen: Some(goldman::server::Listen {
            source: source.clone(),
            handler: services,
            environment: "sandbox".to_owned(),
            timing: goldman::server::listener::Timing::new(0, 0),
        }),
    })
    .unwrap();
    let token = goldman::server::DeviceStore::new(dir.path())
        .add("test")
        .unwrap();
    let pem = std::fs::read(dir.path().join("server-cert.pem")).unwrap();
    let client = reqwest::blocking::Client::builder()
        .tls_certs_only([reqwest::Certificate::from_pem(&pem).unwrap()])
        .build()
        .unwrap();
    let response = client
        .get(format!("https://{}/api/v1/events", server.addr()))
        .bearer_auth(&token)
        .timeout(Duration::from_secs(20))
        .send()
        .unwrap();
    let mut lines = std::io::BufReader::new(response).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "event: hello");

    source.queue.lock().unwrap().push(goldman::services::pubsub::InboundMessage {
        ack_id: "ack-1".to_owned(),
        data: br#"{"webhook_type":"TRANSACTIONS","webhook_code":"SYNC_UPDATES_AVAILABLE","item_id":"item-1","environment":"sandbox"}"#.to_vec(),
        attributes: std::collections::BTreeMap::default(),
        message_id: None,
        delivery_attempt: None,
    });

    let event = lines
        .map(Result::unwrap)
        .find(|l| l.starts_with("event:") && !l.contains("hello"))
        .unwrap();
    assert_eq!(event, "event: job_finished");
    assert_eq!(s.rig.plaid.called("sync_transactions").len(), 1);
    assert_eq!(*source.acked.lock().unwrap(), ["ack-1"]);
    server.stop();
}

// --- Operations the API asks for -------------------------------------------------------

#[test]
fn a_requested_sync_reports_how_it_went() {
    let s = setup(false);
    one_page(&s);

    let outcome = s.services.sync_now(false).unwrap();

    assert!(outcome.ok);
    assert_eq!(outcome.message, "First Platypus Bank: +1 ~0 -0");
}

#[test]
fn a_requested_sync_with_a_failing_item_is_not_ok() {
    let s = setup(false);
    s.rig
        .plaid
        .fail("sync_transactions", PlaidError::new("bad request"));

    assert!(!s.services.sync_now(false).unwrap().ok);
}

#[test]
fn a_requested_refresh_needs_refresh_to_be_on() {
    let s = setup(false);

    let error = s.services.sync_now(true).unwrap_err();

    assert!(matches!(error, Error::Config(m) if m.contains("refresh_enabled")));
}

#[test]
fn a_locked_store_is_an_error_for_a_requested_sync() {
    let s = setup(false);
    *s.rig.plaid_locked.lock().unwrap() = true;

    assert!(matches!(s.services.sync_now(false), Err(Error::Secret(_))));
}

#[test]
fn the_test_email_is_sent_and_needs_email_set_up() {
    let s = setup(false);
    s.services.email_test().unwrap();
    assert_eq!(s.rig.sent.sent()[0].subject, "Goldman test email");

    *s.rig.mail_off.lock().unwrap() = true;
    assert!(matches!(s.services.email_test(), Err(Error::Config(_))));
}

#[test]
fn a_report_can_be_forced_and_asked_for_by_date() {
    let s = setup(false);
    let day = jiff::civil::date(2026, 10, 15);

    s.services
        .send_report(ReportKind::Monthly, Some(day), false)
        .unwrap();
    let again = s
        .services
        .send_report(ReportKind::Monthly, Some(day), false)
        .unwrap();
    s.services
        .send_report(ReportKind::Monthly, Some(day), true)
        .unwrap();

    assert!(again.starts_with("Already sent"), "{again}");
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

    assert_eq!(s.services.check_alerts(false).unwrap(), "No new alerts");
    assert_eq!(s.services.check_alerts(true).unwrap(), "No new alerts");
}
