//! What the server's jobs and webhook loop do: sync, classify, alert, report, back
//! up, and record Item status.
//!
//! Secrets are resolved when a job runs, not at start: a locked password store makes
//! the job retry (see [`schedule`](super::schedule)) instead of keeping the server
//! from starting. Everything outside the database comes through a [`Backend`], so
//! tests supply fakes.

mod jobs;
mod linking;
mod mail;
mod operations;
mod reclassify;
mod syncing;
mod system;
mod types;

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;

use self::mail::MailRetry;
use self::reclassify::RedoRuns;
use super::api::Bus;
use crate::config::{Config, PlaidEnvironment};
use crate::domain::Clock;
use crate::domain::alerts::AlertSettings;
use crate::domain::classify::Classifier;
use crate::domain::notify::Notifier;
use crate::error::Result;
use crate::secrets::SecretName;
use crate::services::plaid::Plaid;
use crate::services::tokens::TokenEntry;
use crate::storage::Database;
use crate::sync::LinkedItem;

pub use mail::MAIL_ATTEMPTS;
pub use operations::Operations;
pub use system::{LazyPubSub, SystemBackend};
pub use types::{
    AlertReport, ItemState, LinkImport, LinkedItems, REFRESH_REFUSED, Reclassified,
    RecurringReport, RecurringView, RedoSource, RedoState, ReportOutcome, ReportSent, SyncReport,
    WebhookItem, WebhookOutcome,
};

/// The outside world: what needs secrets, the network, or the password store.
pub trait Backend: Send + Sync {
    type Plaid: Plaid;

    /// A Plaid client. Fails with [`Error::Secret`] while the store is locked.
    fn plaid(&self) -> Result<Self::Plaid>;
    /// The Items linked in the active Plaid environment, as the token store holds them.
    fn entries(&self) -> Result<Vec<TokenEntry>>;
    /// Every Item in the token store, whatever its environment.
    fn all_entries(&self) -> Result<Vec<TokenEntry>>;
    /// Adds or replaces an entry in the token store.
    fn save_entry(&self, entry: TokenEntry) -> Result<()>;
    /// Removes an entry from the token store (none is fine).
    fn remove_entry(&self, item_id: &str) -> Result<()>;
    /// The Items to sync.
    fn linked(&self) -> Result<Vec<LinkedItem>> {
        Ok(self.entries()?.into_iter().map(LinkedItem::from).collect())
    }
    /// Whether the secret can be found, without reading it into the answer.
    fn secret_set(&self, name: SecretName) -> bool;
    /// Where the token store lives, for messages.
    fn token_location(&self) -> String;
    /// Logs in to the mail server: `None` when email is not set up.
    fn check_smtp(&self) -> Option<std::result::Result<String, String>>;
    /// Looks for the webhook subscription: `None` when Pub/Sub is not set up.
    fn check_pubsub(&self) -> Option<std::result::Result<String, String>>;
    /// The classifier, or `None` to classify by rules only.
    fn classifier(&self) -> Option<Box<dyn Classifier>>;
    /// The mailer, or why there is none.
    fn notifier(&self) -> std::result::Result<Box<dyn Notifier>, String>;
    /// Copies the database into `backups/` beside it as `<stamp>`, keeping the newest
    /// `keep` copies; says what it did.
    fn backup_database(&self, stamp: &str, keep: usize) -> Result<String>;
    /// Waits (a refresh job waits for Plaid).
    fn pause(&self, how_long: Duration);
}

/// The settings the jobs read from `config.toml`.
#[derive(Clone)]
pub struct Settings {
    pub environment: PlaidEnvironment,
    pub refresh_enabled: bool,
    pub alerts: AlertSettings,
    pub week_start: jiff::civil::Weekday,
    /// Where Plaid sends webhooks (empty when not set).
    pub webhook_url: String,
    pub config_file: String,
    pub config_found: bool,
    pub database: String,
    /// Where mail goes (`[email] to`).
    pub email_to: Vec<String>,
}

impl Settings {
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        Self {
            environment: config.plaid.environment,
            refresh_enabled: config.plaid.refresh_enabled,
            alerts: AlertSettings {
                thresholds: config.alerts.thresholds.clone(),
                single_charge_over: config.alerts.single_charge_over,
                category_limits: config.alerts.category_limits.clone(),
                week_start: config.week_start,
            },
            week_start: config.week_start,
            webhook_url: config.plaid.webhook_url.clone(),
            config_file: config.file.display().to_string(),
            config_found: config.file_found,
            database: config.active_database().display().to_string(),
            email_to: config.email.to.clone(),
        }
    }
}

pub struct Services<B, D> {
    backend: B,
    db: D,
    clock: Arc<dyn Clock>,
    settings: Settings,
    events: Bus,
    /// Item status emails that failed, waiting to be sent again.
    mail_retries: std::sync::Mutex<Vec<MailRetry>>,
    /// What the sync job did, per Item, until the scheduler takes it for the run history.
    last_sync_detail: std::sync::Mutex<Option<Vec<crate::sync::ItemResult>>>,
    redo: std::sync::Mutex<RedoRuns>,
}

impl<B: Backend, D: Database> Services<B, D> {
    pub fn new(backend: B, db: D, clock: Arc<dyn Clock>, settings: Settings, events: Bus) -> Self {
        Self {
            backend,
            db,
            clock,
            settings,
            events,
            mail_retries: std::sync::Mutex::new(Vec::new()),
            last_sync_detail: std::sync::Mutex::new(None),
            redo: std::sync::Mutex::default(),
        }
    }

    fn now(&self) -> Timestamp {
        self.clock.now().timestamp()
    }
}
