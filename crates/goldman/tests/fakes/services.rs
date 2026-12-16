//! The fakes behind the server's jobs and webhook handler: a fake Plaid, token store, and
//! mailer wired into `Services`, and a source that serves queued webhook messages. Shared
//! by the unit tests of `Services` and the integration test that runs it in a server.

#![allow(dead_code, unused_imports)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::plaid::*;
use crate::support::*;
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

pub struct Rig {
    pub plaid: FakePlaid,
    pub sent: Arc<crate::support::FakeNotifier>,
    /// The token store: its entries, or why it can't be read.
    pub linked: Mutex<std::result::Result<Vec<TokenEntry>, String>>,
    pub plaid_locked: Mutex<bool>,
    pub mail_off: Mutex<bool>,
    pub pauses: Mutex<Vec<Duration>>,
    /// Writing to the token store fails.
    pub store_read_only: Mutex<bool>,
    /// Secrets that can't be found.
    pub secrets_missing: Mutex<Vec<SecretName>>,
    pub smtp: Mutex<Option<std::result::Result<String, String>>>,
    pub pubsub: Mutex<Option<std::result::Result<String, String>>>,
    /// `(stamp, keep)` of each database backup asked for.
    pub backups: Mutex<Vec<(String, usize)>>,
}

impl Rig {
    pub fn new(
        sent: Arc<crate::support::FakeNotifier>,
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

pub struct Backed(pub Arc<Rig>);

pub struct Mailer(pub Arc<crate::support::FakeNotifier>);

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
        let mut entries = self.all_entries()?;
        entries.retain(|e| e.environment == PlaidEnvironment::Sandbox);
        Ok(entries)
    }

    fn all_entries(&self) -> Result<Vec<TokenEntry>> {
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
pub struct Shared(pub Arc<Rig>);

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

pub struct Setup {
    pub rig: Arc<Rig>,
    pub services: Services<Backed, Arc<MemoryDb>>,
    pub db: Arc<MemoryDb>,
}

pub fn entry(item_id: &str, token: &str) -> TokenEntry {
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

pub fn settings(refresh_enabled: bool) -> Settings {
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
        email_to: vec!["me@example.com".to_owned()],
    }
}

pub fn setup(refresh_enabled: bool) -> Setup {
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

pub fn one_page(s: &Setup) {
    let mut first = page();
    first.added = vec![plaid_txn("t1", "12.00")];
    s.rig.plaid.script_pages(FAKE_ACCESS_TOKEN, [first], None);
}

pub fn webhook(status_code: &str) -> Webhook {
    Webhook {
        webhook_type: "ITEM".to_owned(),
        webhook_code: status_code.to_owned(),
        item_id: Some("item-1".to_owned()),
        environment: Some("sandbox".to_owned()),
        error_code: None,
    }
}

pub fn set(status: ItemStatus, code: Option<&str>) -> Action {
    Action::SetItemStatus {
        status,
        error_code: code.map(str::to_owned),
    }
}

pub fn stored_status(s: &Setup) -> Option<(ItemStatus, Option<String>)> {
    s.db.begin()
        .unwrap()
        .item("item-1")
        .unwrap()
        .map(|i| (i.status, i.error_code))
}

/// Serves queued messages at once; when none are queued it waits a moment and says so.
#[derive(Default)]
pub struct QueueSource {
    pub queue: Mutex<Vec<goldman::services::pubsub::InboundMessage>>,
    pub acked: Mutex<Vec<String>>,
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
