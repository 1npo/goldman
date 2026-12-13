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
use goldman::secrets::{Secret, SecretName};
use goldman::server::listener::{ListenHandler, SyncAttempt};
use goldman::server::schedule::{Job, JobResult, ReportKind};
use goldman::server::services::{Backend, Operations, Services, Settings};
use goldman::services::plaid::PlaidError;
use goldman::services::tokens::TokenEntry;
use goldman::storage::{Database, MemoryDb, Tx};
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use support::*;

struct Rig {
    plaid: FakePlaid,
    sent: Arc<support::FakeNotifier>,
    /// The token store: its entries, or why it can't be read.
    linked: Mutex<std::result::Result<Vec<TokenEntry>, String>>,
    plaid_locked: Mutex<bool>,
    mail_off: Mutex<bool>,
    pauses: Mutex<Vec<Duration>>,
    /// Writing to the token store fails.
    store_read_only: Mutex<bool>,
    /// Secrets that can't be found.
    secrets_missing: Mutex<Vec<SecretName>>,
    smtp: Mutex<Option<std::result::Result<String, String>>>,
    pubsub: Mutex<Option<std::result::Result<String, String>>>,
    /// `(stamp, keep)` of each database backup asked for.
    backups: Mutex<Vec<(String, usize)>>,
}

impl Rig {
    fn new(
        sent: Arc<support::FakeNotifier>,
        linked: std::result::Result<Vec<TokenEntry>, String>,
    ) -> Arc<Self> {
        Arc::new(Self {
            plaid: FakePlaid::default(),
            sent,
            linked: Mutex::new(linked),
            plaid_locked: Mutex::new(false),
            mail_off: Mutex::new(false),
            pauses: Mutex::default(),
            store_read_only: Mutex::new(false),
            secrets_missing: Mutex::default(),
            smtp: Mutex::new(None),
            pubsub: Mutex::new(None),
            backups: Mutex::default(),
        })
    }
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

    fn entries(&self) -> Result<Vec<TokenEntry>> {
        self.0
            .linked
            .lock()
            .unwrap()
            .clone()
            .map_err(Error::TokenStore)
    }

    fn save_entry(&self, entry: TokenEntry) -> Result<()> {
        if *self.0.store_read_only.lock().unwrap() {
            return Err(Error::TokenStore("the store is read-only".to_owned()));
        }
        let mut linked = self.0.linked.lock().unwrap();
        let entries = linked.as_mut().map_err(|e| Error::TokenStore(e.clone()))?;
        entries.retain(|e| e.item_id != entry.item_id);
        entries.push(entry);
        Ok(())
    }

    fn remove_entry(&self, item_id: &str) -> Result<()> {
        let mut linked = self.0.linked.lock().unwrap();
        let entries = linked.as_mut().map_err(|e| Error::TokenStore(e.clone()))?;
        entries.retain(|e| e.item_id != item_id);
        Ok(())
    }

    fn secret_set(&self, name: SecretName) -> bool {
        !self.0.secrets_missing.lock().unwrap().contains(&name)
    }

    fn token_location(&self) -> String {
        "the fake store".to_owned()
    }

    fn check_smtp(&self) -> Option<std::result::Result<String, String>> {
        self.0.smtp.lock().unwrap().clone()
    }

    fn check_pubsub(&self) -> Option<std::result::Result<String, String>> {
        self.0.pubsub.lock().unwrap().clone()
    }

    fn backup_database(&self, stamp: &str, keep: usize) -> Result<String> {
        self.0
            .backups
            .lock()
            .unwrap()
            .push((stamp.to_owned(), keep));
        Ok(format!("Backed up as {stamp}"))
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
    services: Services<Backed, Arc<MemoryDb>>,
    db: Arc<MemoryDb>,
}

fn entry(item_id: &str, token: &str) -> TokenEntry {
    TokenEntry {
        institution_id: Some("ins_1".to_owned()),
        institution_name: Some("First Platypus Bank".to_owned()),
        ..TokenEntry::new(
            item_id,
            Secret::new(token.to_owned()),
            PlaidEnvironment::Sandbox,
        )
    }
}

fn settings(refresh_enabled: bool) -> Settings {
    Settings {
        environment: PlaidEnvironment::Sandbox,
        refresh_enabled,
        alerts: AlertSettings {
            thresholds: vec![0.8, 1.0],
            single_charge_over: Money::parse("500").unwrap(),
            category_limits: std::collections::BTreeMap::default(),
            week_start: Weekday::Monday,
        },
        week_start: Weekday::Monday,
        webhook_url: "https://relay.example/webhook".to_owned(),
        config_file: "/fake/config.toml".to_owned(),
        config_found: true,
        database: "/fake/goldman.db".to_owned(),
    }
}

fn setup(refresh_enabled: bool) -> Setup {
    let db = Arc::new(MemoryDb::new());
    let rig = Rig::new(Arc::default(), Ok(vec![entry("item-1", FAKE_ACCESS_TOKEN)]));
    let clock = Arc::new(FixedClock::new(t0(), TimeZone::UTC));
    let services = Services::new(
        Backed(rig.clone()),
        db.clone(),
        clock,
        settings(refresh_enabled),
        goldman::server::Bus::new(),
    );
    Setup { rig, services, db }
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
    let rig = Rig::new(failing, s.rig.linked.lock().unwrap().clone());
    let services = Services::new(
        Backed(rig),
        s.db.clone(),
        Arc::new(FixedClock::new(t0(), TimeZone::UTC)),
        settings(false),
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
        settings(false),
        events.clone(),
    ));
    let dir = tempfile::tempdir().unwrap();
    let server = goldman::server::RunningServer::start(&goldman::server::ServerOptions {
        data_dir: dir.path().to_path_buf(),
        bind: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        port: 0,
        database: dir.path().join("goldman.db"),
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

// --- The remaining operations ----------------------------------------------------------

fn error_of<T: std::fmt::Debug>(result: Result<T>) -> Error {
    result.unwrap_err()
}

#[test]
fn a_sample_alert_is_sent_with_a_test_tag() {
    let s = setup(false);

    let message = s.services.alerts_test().unwrap();

    assert_eq!(message, "Sent a sample alert");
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

    let message = s.services.reclassify(None, None).unwrap();

    assert_eq!(message, "Classified 0: 0 rule, 0 jev, 0 queued for review");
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

    assert_eq!(outcome.updated, 2);
    assert!(outcome.failed.is_empty());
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

    assert_eq!(outcome.updated, 1);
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

    assert_eq!(outcome.updated, 0);
    assert_eq!(outcome.failed.len(), 2);
    assert!(outcome.failed[0].starts_with("First Platypus Bank (item-1): "));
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

    assert!(matches!(
        error_of(s.services.fire_webhook("nope", "DEFAULT_UPDATE")),
        Error::NotFound(_)
    ));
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
