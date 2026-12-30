//! What the server's jobs and webhook loop do: sync, classify, alert, report, back
//! up, and record Item status.
//!
//! Secrets are resolved when a job runs, not at start: a locked password store makes
//! the job retry (see [`schedule`](super::schedule)) instead of keeping the server
//! from starting. Everything outside the database comes through a [`Backend`], so
//! tests supply fakes.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::api::{Bus, Event};
use super::link::{USER_ID, metadata_accounts, metadata_institution, takeovers, token_accounts};
use super::listener::{ListenHandler, SyncAttempt};
use super::schedule::{Job, JobResult, JobRunner, ReportKind};
use crate::config::{Config, Env, Paths, PlaidEnvironment};
use crate::doctor::{self, Check};
use crate::domain::alerts::{Alert, ThresholdAlert};
use crate::domain::alerts::{AlertSettings, evaluate_alerts, unsent};
use crate::domain::classify::Classifier;
use crate::domain::classify::{Method, Moved, Redo, RedoPreview, RedoProgress, RedoStage};
use crate::domain::notify::{Notification, force_send};
use crate::domain::notify::{Notifier, SendOutcome, send_once};
use crate::domain::recurring::{RecurringStream, monthly_amount, monthly_total, select};
use crate::domain::reports::{build_report, due_report};
use crate::domain::webhooks::{Action, Webhook};
use crate::domain::{
    Account, Budget, Category, ClassificationSource, Clock, Currency, Item, ItemSource, ItemStatus,
    Money, Period, PeriodKind,
};
use crate::error::{Error, Result};
use crate::secrets::{GpgPass, SecretName, Secrets};
use crate::services::email::{SmtpNotifier, render_alert, render_item_status, render_report};
use crate::services::jev::JevClient;
use crate::services::plaid::{Plaid, PlaidClient, PlaidError, PlaidSettings};
use crate::services::pubsub::{InboundMessage, MessageSource, PubSubClient, SourceError};
use crate::services::tokens::{TokenAccount, TokenEntry, TokenStore};
use crate::storage::{Database, Tx as _};
use crate::sync::{AlertCheck, LinkedItem, SyncResult, check_alerts, classify_synced, sync_item};

/// How long a refresh job waits for Plaid before it syncs.
const REFRESH_WAIT: Duration = Duration::from_mins(2);
/// Copies of the database a backup keeps.
const BACKUPS_KEPT: usize = 14;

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

/// What the API asks of the server beyond the database. Each call resolves its own
/// secrets, so a locked password store is an error for that request only.
pub trait Operations: Send + Sync {
    /// The Plaid environment this server runs in (`sandbox` or `production`), if it
    /// knows; `GET /status` reports it.
    fn environment(&self) -> Option<String> {
        None
    }
    /// Syncs every Item, or only `item_id`, then classifies and checks alerts;
    /// `refresh` asks Plaid to fetch new data first.
    fn sync_now(&self, item_id: Option<&str>, refresh: bool) -> Result<SyncReport>;
    /// Sends a one-line test email; answers who it went to.
    fn email_test(&self) -> Result<Vec<String>>;
    fn send_report(
        &self,
        kind: ReportKind,
        period_of: Option<Date>,
        force: bool,
    ) -> Result<ReportSent>;
    fn check_alerts(&self, dry_run: bool) -> Result<AlertReport>;
    /// Sends a sample budget alert, to see how alerts look. Not logged. Answers who
    /// it went to.
    fn alerts_test(&self) -> Result<Vec<String>>;
    /// Runs the rules, the classifier, or both again (`method`) over automatic
    /// classifications, then sends the alerts that came due.
    fn reclassify(
        &self,
        which: Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> Result<Reclassified>;
    /// The `reclassify` running now, and the last one that finished.
    fn reclassify_progress(&self) -> RedoState;
    /// What `reclassify` would do, without asking the classifier or changing anything.
    fn preview_reclassify(
        &self,
        which: Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> Result<RedoPreview>;
    /// The classifier, or `None` to classify by rules only.
    fn classifier(&self) -> Option<Box<dyn Classifier>> {
        None
    }
    /// A Link token for a new Item, or for update mode when `item_id` is given.
    fn link_token(&self, item_id: Option<&str>) -> Result<String>;
    /// Stores the Item a finished Link produced; `replaces` are Items it supersedes.
    fn link_exchange(
        &self,
        public_token: &str,
        metadata: &Value,
        replaces: &[String],
    ) -> Result<LinkResult>;
    /// Points Items' webhooks at `plaid.webhook_url`: the given Items, or all.
    fn set_webhooks(&self, item_ids: Option<&[String]>) -> Result<WebhookOutcome>;
    /// Sandbox only: makes Plaid send the Item a `TRANSACTIONS` webhook.
    fn fire_webhook(&self, item_id: &str, code: &str) -> Result<String>;
    /// The repeating charges (or deposits) Plaid finds. Nothing is stored.
    fn recurring(&self, inflows: bool, include_ended: bool) -> Result<RecurringReport>;
    /// Checks the config, secrets, token store, database, Items, mail, and Pub/Sub.
    fn doctor(&self) -> Vec<Check>;
    /// The Items linked in the active environment, without their access tokens.
    fn link_items(&self) -> Result<LinkedItems>;
    /// Linked Items at the institution Link reports that may hold the same accounts:
    /// one sharing an account mask, or either side without masks.
    fn link_duplicates(&self, metadata: &Value) -> Result<Vec<LinkedView>>;
    /// Records that Link's update mode fixed an Item: refreshes its account list.
    /// Answers warnings about what could not be done.
    fn link_update_done(&self, item_id: &str) -> Result<Vec<String>>;
    /// Each Item's state at Plaid: `ok`, or its error code.
    fn link_status(&self) -> Result<Vec<ItemState>>;
    /// Removes an Item at Plaid (one Plaid no longer knows is fine) and from the
    /// token store.
    fn link_remove(&self, item_id: &str) -> Result<()>;
    /// Sandbox only: makes an Item need a new login, to try Link's update mode.
    fn link_reset_login(&self, item_id: &str) -> Result<()>;
    /// Imports the Items of a token document (goldman's or the Plaid Quickstart's)
    /// that the token store doesn't hold yet. `dry_run` says what would be imported.
    fn link_import(&self, document: &str, dry_run: bool) -> Result<LinkImport>;
}

/// The Items linked in the active environment.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LinkedItems {
    pub environment: String,
    /// Where the token store is, for messages.
    pub location: String,
    pub items: Vec<LinkedView>,
}

/// A linked Item as clients see it: everything but the access token.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LinkedView {
    pub item_id: String,
    pub environment: String,
    pub institution_id: Option<String>,
    pub institution_name: Option<String>,
    pub accounts: Vec<LinkedAccount>,
    /// The day it was linked, in the server's time zone.
    pub linked: Option<Date>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LinkedAccount {
    pub account_id: String,
    pub name: Option<String>,
    pub official_name: Option<String>,
    pub mask: Option<String>,
    /// Plaid's account `subtype` (`checking`) and `type` (`depository`), as Link
    /// reported them. Absent in answers from servers before they were sent.
    #[serde(default)]
    pub subtype: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

/// An Item's state at Plaid.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ItemState {
    pub item_id: String,
    /// `ok`, or the Item's (or the lookup's) error code.
    pub status: String,
}

/// What importing a token document did, or would do.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct LinkImport {
    /// Where the token store is, for messages.
    pub location: String,
    /// Items in the document that the store already holds, left alone.
    pub skipped: usize,
    /// The Items imported (or, in a dry run, to import), in document order.
    pub new: Vec<LinkedView>,
    /// Why account details were not looked up for the imported Items, if they weren't.
    pub lookup_skipped: Option<String>,
    /// `item_id: problem`, one per problem looking up or saving account details.
    pub warnings: Vec<String>,
}

/// How the runs of `reclassify` stand.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize)]
pub struct RedoState {
    /// The one running now.
    pub progress: Option<RedoProgress>,
    /// The final counts of the last one that finished; `None` since another started.
    pub last: Option<RedoProgress>,
}

/// Which automatic classifications `reclassify` may replace.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedoSource {
    Rule,
    Jev,
}

/// The sources `reclassify` may replace.
fn redo_sources(source: Option<RedoSource>) -> &'static [ClassificationSource] {
    match source {
        Some(RedoSource::Rule) => &[ClassificationSource::Rule],
        Some(RedoSource::Jev) => &[ClassificationSource::Jev],
        None => &[ClassificationSource::Rule, ClassificationSource::Jev],
    }
}

/// What linking an Item did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LinkResult {
    pub item_id: String,
    pub institution_name: Option<String>,
    pub accounts: Vec<String>,
    /// Things that went wrong after the link was saved.
    pub warnings: Vec<String>,
}

/// What pointing webhooks at the relay did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WebhookOutcome {
    pub url: String,
    /// The Plaid environment the Items are in.
    pub environment: String,
    /// One entry per Item, in order; none when no Item is linked.
    pub items: Vec<WebhookItem>,
}

/// One Item's webhook update: its name, and why it failed if it did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WebhookItem {
    /// `Institution (item id)`.
    pub name: String,
    pub error: Option<String>,
}

/// What checking alerts did. A check with nothing due has no subjects and no problem.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct AlertReport {
    /// Nothing was sent: `subjects` are what would have been.
    pub dry_run: bool,
    /// The subjects of the alerts sent.
    pub subjects: Vec<String>,
    /// Alerts due but left for a later run.
    pub not_sent: usize,
    /// Why nothing could be sent: email isn't set up.
    pub not_configured: Option<String>,
    /// Why sending stopped part way.
    pub error: Option<String>,
}

impl AlertReport {
    /// Everything due was sent (or listed).
    #[must_use]
    pub fn ok(&self) -> bool {
        self.not_configured.is_none() && self.error.is_none()
    }
}

/// What a requested sync did, for the CLI to print.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct SyncReport {
    pub environment: String,
    /// One line per Item synced (see [`ItemOutcome::summary`](crate::sync::ItemOutcome::summary));
    /// none when no Item is linked.
    pub items: Vec<String>,
    /// One line per Item whose refresh failed.
    pub refresh_errors: Vec<String>,
    /// The same Items as numbers, for a table.
    #[serde(default)]
    pub item_results: Vec<crate::sync::ItemResult>,
    /// What classifying did, when it classified anything.
    pub classified: Option<String>,
    /// What checking alerts did; `None` when it was not reached.
    pub alerts: Option<AlertReport>,
    /// Why the run stopped after syncing (classifying or checking alerts failed).
    pub error: Option<String>,
    /// Every Item synced, every refresh worked, and nothing failed after.
    pub ok: bool,
}

/// How sending a report went.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ReportSent {
    pub outcome: ReportOutcome,
    /// The period's label (`2026-11`, `2026-W47`, ...).
    pub period: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportOutcome {
    Sent,
    AlreadySent,
    InProgress,
}

/// What `reclassify` did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Reclassified {
    /// The classification summary.
    pub summary: String,
    /// The alerts it caused; `None` when checking them failed (logged).
    pub alerts: Option<AlertReport>,
    #[serde(default)]
    pub examined: usize,
    #[serde(default)]
    pub changed: usize,
    /// Of those examined, how many still have no category.
    #[serde(default)]
    pub waiting: usize,
    /// How many the classifier failed on.
    #[serde(default)]
    pub failed: usize,
    /// The first changes, by category name.
    #[serde(default)]
    pub moves: Vec<Moved>,
}

/// Why `sync --refresh` is refused while refreshing is off.
pub const REFRESH_REFUSED: &str = "--refresh calls Plaid /transactions/refresh, a separately \
     billed add-on. Set plaid.refresh_enabled = true in config.toml to allow it.";

/// One repeating stream, as the API shows it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct RecurringView {
    pub name: String,
    pub account: String,
    pub frequency: String,
    pub average_amount: String,
    pub monthly_amount: Option<String>,
    pub last_amount: String,
    pub first_date: Date,
    pub last_date: Date,
    pub next_date: Option<Date>,
    pub active: bool,
    pub status: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct RecurringReport {
    pub streams: Vec<RecurringView>,
    /// What the streams cost (or pay) a month, as people read money.
    pub monthly_total: String,
    /// One line per Item Plaid could not answer for.
    pub errors: Vec<String>,
}

/// The codes `fire_webhook` accepts.
const FIRE_CODES: [&str; 2] = ["SYNC_UPDATES_AVAILABLE", "DEFAULT_UPDATE"];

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

/// The re-categorize running now, and what the last one ended with.
#[derive(Default)]
struct RedoRuns {
    /// With when it started.
    running: Option<(Timestamp, RedoProgress)>,
    last: Option<RedoProgress>,
}

/// Clears the running re-categorize however it ends.
struct RedoRunning<'a>(&'a std::sync::Mutex<RedoRuns>);

impl Drop for RedoRunning<'_> {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .running = None;
    }
}

/// An email to send again: what it says, and when to try next.
struct MailRetry {
    notification: Notification,
    /// For the log: "that First Platypus Bank is `login_required`".
    what: String,
    /// Sends tried so far, the first included.
    attempts: u32,
    next_at: Timestamp,
}

/// How many times an Item status email is sent before goldman gives up: the first
/// try, then retries after 1, 2, 4, 8, 16, and 32 minutes (about an hour in all).
pub const MAIL_ATTEMPTS: u32 = 7;
const MAIL_RETRY_FIRST: jiff::SignedDuration = jiff::SignedDuration::from_mins(1);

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

    /// Sends again the Item status emails whose time has come. Each failure doubles
    /// the wait; after [`MAIL_ATTEMPTS`] sends in all, the email is dropped, logged.
    pub fn retry_mail(&self) {
        let now = self.now();
        let due: Vec<MailRetry> = {
            let mut queue = self
                .mail_retries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (due, later) = queue.drain(..).partition(|r| r.next_at <= now);
            *queue = later;
            due
        };
        for mut retry in due {
            let sent = self.backend.notifier().and_then(|n| {
                force_send(&self.db, &*n, &retry.notification, &*self.clock)
                    .map_err(|e| e.to_string())
            });
            retry.attempts += 1;
            match sent {
                Ok(()) => tracing::info!(
                    "Emailed {} (try {} of {MAIL_ATTEMPTS})",
                    retry.what,
                    retry.attempts
                ),
                Err(e) if retry.attempts >= MAIL_ATTEMPTS => tracing::error!(
                    "Giving up emailing {} after {MAIL_ATTEMPTS} tries: {e}",
                    retry.what
                ),
                Err(e) => {
                    let wait = MAIL_RETRY_FIRST * (1 << (retry.attempts - 1));
                    tracing::warn!(
                        "Emailing {} failed again (try {} of {MAIL_ATTEMPTS}): {e}; trying \
                         again in {} min",
                        retry.what,
                        retry.attempts,
                        wait.as_mins()
                    );
                    retry.next_at = self.now() + wait;
                    self.queue_mail(retry);
                }
            }
        }
    }

    fn queue_mail(&self, retry: MailRetry) {
        self.mail_retries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(retry);
    }

    /// How many emails wait to be sent again.
    #[must_use]
    pub fn mail_waiting(&self) -> usize {
        self.mail_retries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    fn now(&self) -> Timestamp {
        self.clock.now().timestamp()
    }

    fn redo_state(&self) -> std::sync::MutexGuard<'_, RedoRuns> {
        self.redo
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Records that a re-categorize started; refused while another runs.
    fn start_redo(&self) -> Result<RedoRunning<'_>> {
        let mut state = self.redo_state();
        if state.running.is_some() {
            return Err(Error::Invalid(
                "A re-categorize is already running".to_owned(),
            ));
        }
        *state = RedoRuns {
            running: Some((self.now(), RedoProgress::default())),
            last: None,
        };
        Ok(RedoRunning(&self.redo))
    }

    /// The running re-categorize as of now.
    fn running_redo(&self, (started, progress): &(Timestamp, RedoProgress)) -> RedoProgress {
        RedoProgress {
            elapsed: self.now().duration_since(*started).unsigned_abs().as_secs(),
            ..progress.clone()
        }
    }

    // --- Sync ---------------------------------------------------------------------

    /// Syncs every linked Item, then classifies and checks alerts.
    pub fn sync_all(&self) -> Result<JobResult> {
        let plaid = self.backend.plaid()?;
        let items = self.backend.linked()?;
        if items.is_empty() {
            return Ok(JobResult::Done("No Items are linked".to_owned()));
        }
        let sleep = |d| self.backend.pause(d);
        let outcomes = crate::sync::sync_items(&self.db, &plaid, &items, &*self.clock, &sleep)?;
        let results: Vec<&SyncResult> = outcomes
            .iter()
            .filter_map(|o| o.result.as_ref().ok())
            .collect();
        let lines: Vec<String> = outcomes
            .iter()
            .map(crate::sync::ItemOutcome::summary)
            .collect();
        self.after_sync(&results);
        let failure = outcomes
            .iter()
            .filter_map(|o| o.result.as_ref().err())
            .find(|e| !e.is_login_required());
        let message = lines.join("; ");
        *self
            .last_sync_detail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(
            outcomes
                .iter()
                .map(crate::sync::ItemOutcome::detail)
                .collect(),
        );
        Ok(match failure {
            Some(e) if e.transient => JobResult::Retry(message),
            Some(_) => JobResult::Failed(message),
            None => JobResult::Done(message),
        })
    }

    fn after_sync(&self, results: &[&SyncResult]) {
        let classifier = self.backend.classifier();
        match classify_synced(
            &self.db,
            results.iter().copied(),
            classifier.as_deref(),
            &*self.clock,
        ) {
            Ok(Some(summary)) if summary.total() > 0 => tracing::info!("{summary}"),
            Ok(_) => {}
            Err(e) => tracing::error!("Classifying failed: {e}"),
        }
        self.alerts_after();
    }

    /// Sends the alerts that came due, logging what happens.
    fn alerts_after(&self) {
        let notifier = self.backend.notifier();
        let sent = check_alerts(
            &self.db,
            &self.settings.alerts,
            || notifier.as_deref().map_err(Clone::clone),
            render_alert,
            &*self.clock,
        );
        match sent {
            Ok(AlertCheck::Quiet) => {}
            Ok(AlertCheck::NotSent { due, why }) => {
                tracing::warn!("{} alert(s) are due but not sent: {why}", due.len());
            }
            Ok(AlertCheck::Sent(run)) => {
                tracing::info!("Sent {} alert(s)", run.sent.len());
                if let Some(e) = run.error {
                    tracing::error!("Sending alerts stopped: {e}");
                }
            }
            Err(e) => tracing::error!("Checking alerts failed: {e}"),
        }
    }

    // --- Linking and Items --------------------------------------------------------

    fn entry_for(&self, item_id: &str) -> Result<TokenEntry> {
        self.backend
            .entries()?
            .into_iter()
            .find(|e| e.item_id == item_id)
            .ok_or_else(|| self.no_item(item_id))
    }

    fn no_item(&self, ids: &str) -> Error {
        Error::NotFound(format!(
            "No {} Item {ids} (see goldman link list)",
            self.settings.environment
        ))
    }

    /// Evaluates alerts and sends the due ones (or, `dry_run`, lists them).
    fn alert_report(&self, dry_run: bool) -> Result<AlertReport> {
        let subjects = |alerts: &[Alert]| -> Vec<String> {
            alerts.iter().map(|a| render_alert(a).subject).collect()
        };
        if dry_run {
            let alerts = evaluate_alerts(&self.db, self.clock.today(), &self.settings.alerts)?;
            let due = unsent(&self.db, alerts, self.now())?;
            return Ok(AlertReport {
                dry_run: true,
                subjects: subjects(&due),
                ..AlertReport::default()
            });
        }
        let notifier = self.backend.notifier();
        let check = check_alerts(
            &self.db,
            &self.settings.alerts,
            || notifier.as_deref().map_err(Clone::clone),
            render_alert,
            &*self.clock,
        )?;
        Ok(match check {
            AlertCheck::Quiet => AlertReport::default(),
            AlertCheck::NotSent { due, why } => AlertReport {
                not_sent: due.len(),
                not_configured: Some(why),
                ..AlertReport::default()
            },
            AlertCheck::Sent(run) => AlertReport {
                subjects: subjects(&run.sent),
                not_sent: run.not_sent,
                error: run.error.map(|e| e.to_string()),
                ..AlertReport::default()
            },
        })
    }

    /// The alerts a change caused, logging a failure instead of returning it: the
    /// change itself has been made.
    pub fn alerts_after_change(&self) -> Option<AlertReport> {
        self.alert_report(false)
            .inspect_err(|e| tracing::error!("Checking alerts failed: {e}"))
            .ok()
    }

    /// Fills in the institution and accounts from Plaid and saves them. Best effort:
    /// a failure is a warning, and the link stays.
    fn enrich(
        &self,
        plaid: &B::Plaid,
        entry: TokenEntry,
        warnings: &mut Vec<String>,
    ) -> TokenEntry {
        let looked_up = (|| {
            let item = plaid.get_item(&entry.access_token)?;
            let institution_id = item.institution_id.or_else(|| entry.institution_id.clone());
            let name = match &institution_id {
                Some(id) => plaid
                    .institution_name(id)?
                    .or_else(|| entry.institution_name.clone()),
                None => entry.institution_name.clone(),
            };
            let accounts: Vec<TokenAccount> =
                token_accounts(&plaid.get_accounts(&entry.access_token)?);
            Ok::<_, PlaidError>((institution_id, name, accounts))
        })();
        let (institution_id, institution_name, accounts) = match looked_up {
            Ok(found) => found,
            Err(e) => {
                tracing::warn!("Item {} details lookup failed: {e}", entry.item_id);
                warnings.push(format!(
                    "Could not look up account details (the link is saved): {e}"
                ));
                return entry;
            }
        };
        let enriched = TokenEntry {
            institution_id,
            institution_name,
            accounts: if accounts.is_empty() {
                entry.accounts.clone()
            } else {
                accounts
            },
            ..entry.clone()
        };
        match self.backend.save_entry(enriched.clone()) {
            Ok(()) => enriched,
            Err(e) => {
                tracing::warn!("Could not save details for Item {}: {e}", entry.item_id);
                warnings.push(format!("Could not save account details: {e}"));
                entry
            }
        }
    }

    /// The accounts a link being made may carry on from, each with its institution's
    /// id: those of the Items it replaces and of Items no longer in the token store.
    fn gone_accounts(&self, replaces: &[String]) -> Result<Vec<(Option<String>, Account)>> {
        let held: HashSet<String> = self
            .backend
            .all_entries()?
            .into_iter()
            .map(|e| e.item_id)
            .filter(|id| !replaces.contains(id))
            .collect();
        let tx = self.db.begin()?;
        let mut gone = Vec::new();
        for item in tx.items()? {
            if item.source != ItemSource::Plaid || held.contains(&item.item_id) {
                continue;
            }
            for account in tx.accounts(Some(&item.item_id), true)? {
                gone.push((item.institution_id.clone(), account));
            }
        }
        Ok(gone)
    }

    /// Removes an Item at Plaid (one Plaid no longer knows is fine), then from the
    /// token store.
    fn remove_linked(&self, plaid: &B::Plaid, entry: &TokenEntry) -> Result<()> {
        match plaid.remove_item(&entry.access_token) {
            Err(e) if e.code.as_deref() != Some("ITEM_NOT_FOUND") => return Err(e.into()),
            Err(_) => tracing::info!("Item {} was already removed at Plaid", entry.item_id),
            Ok(()) => {}
        }
        self.backend.remove_entry(&entry.item_id)?;
        tracing::info!("Removed Item {}", entry.item_id);
        Ok(())
    }

    fn view(&self, entry: &TokenEntry) -> LinkedView {
        LinkedView::of(entry, self.clock.now().time_zone())
    }

    fn remove_replaced(&self, plaid: &B::Plaid, old: &TokenEntry, warnings: &mut Vec<String>) {
        if let Err(e) = self.remove_linked(plaid, old) {
            tracing::warn!("Could not remove replaced Item {}: {e}", old.item_id);
            warnings.push(format!(
                "The old link ({}) could not be removed and is still listed: {e}",
                old.item_id
            ));
        }
    }

    fn sample_alert(&self) -> Alert {
        let today = self.clock.today();
        let period = Period::containing(PeriodKind::Month, today, self.settings.week_start);
        Alert::Threshold(ThresholdAlert {
            category: Category {
                id: 0,
                name: "groceries (sample)".to_owned(),
                counts_toward_spend: true,
                is_contribution: false,
                archived_at: None,
            },
            budget: Budget {
                id: 0,
                category_id: 0,
                period_kind: PeriodKind::Month,
                cap: Some(Money::new(60_000, Currency::USD)),
                effective_from: period.start(),
                thresholds: None,
            },
            period,
            spent: Money::new(49_200, Currency::USD),
            crossed: vec![0.5, 0.8],
            transaction: None,
        })
    }

    fn refresh(&self) -> Result<JobResult> {
        if !self.settings.refresh_enabled {
            return Ok(JobResult::Done(
                "Refresh is off ([plaid] refresh_enabled)".to_owned(),
            ));
        }
        let plaid = self.backend.plaid()?;
        let items = self.backend.linked()?;
        for item in &items {
            if let Err(e) = plaid.refresh_transactions(&item.access_token) {
                tracing::warn!("Refreshing {} failed: {e}", item.label());
            }
        }
        self.backend.pause(REFRESH_WAIT);
        self.sync_all()
    }

    // --- Reports and backup -------------------------------------------------------

    fn report(&self, kind: ReportKind) -> Result<JobResult> {
        self.send_report_for(kind, None, false).map(JobResult::Done)
    }

    fn send_report_for(
        &self,
        kind: ReportKind,
        period_of: Option<Date>,
        force: bool,
    ) -> Result<String> {
        let (outcome, subject, _) = self.deliver_report(kind, period_of, force)?;
        Ok(match outcome {
            ReportOutcome::Sent => format!("Sent: {subject}"),
            ReportOutcome::AlreadySent => format!("Already sent: {subject}"),
            ReportOutcome::InProgress => format!("Being sent: {subject}"),
        })
    }

    /// Sends a report once per period (`force`: again); its outcome, subject, and
    /// period label.
    fn deliver_report(
        &self,
        kind: ReportKind,
        period_of: Option<Date>,
        force: bool,
    ) -> Result<(ReportOutcome, String, String)> {
        let kind = match kind {
            ReportKind::Daily => PeriodKind::Day,
            ReportKind::Weekly => PeriodKind::Week,
            ReportKind::Monthly => PeriodKind::Month,
            ReportKind::Quarterly => PeriodKind::Quarter,
            ReportKind::Annual => PeriodKind::Year,
        };
        let week_start = self.settings.week_start;
        let period = match period_of {
            Some(day) => Period::containing(kind, day, week_start),
            None => due_report(kind, self.clock.today(), week_start),
        };
        let notification = render_report(&build_report(&self.db.begin()?, period)?);
        let notifier = self.backend.notifier().map_err(Error::Config)?;
        let outcome = if force {
            force_send(&self.db, &*notifier, &notification, &*self.clock)?;
            ReportOutcome::Sent
        } else {
            match send_once(&self.db, &*notifier, &notification, &*self.clock)? {
                SendOutcome::Sent => ReportOutcome::Sent,
                SendOutcome::AlreadySent => ReportOutcome::AlreadySent,
                SendOutcome::InProgress => ReportOutcome::InProgress,
            }
        };
        Ok((outcome, notification.subject, period.label()))
    }

    fn backup(&self) -> Result<JobResult> {
        let stamp = self.clock.now().strftime("%Y%m%d-%H%M%S").to_string();
        Ok(JobResult::Done(
            self.backend.backup_database(&stamp, BACKUPS_KEPT)?,
        ))
    }

    /// Runs `job`. A locked password store or token store is a retry; any other
    /// error is a failure.
    pub fn run_job(&self, job: Job) -> JobResult {
        let result = match job {
            Job::Sync => self.sync_all(),
            Job::Refresh => self.refresh(),
            Job::Report(kind) => self.report(kind),
            Job::Backup => self.backup(),
        };
        result.unwrap_or_else(|e| match e {
            Error::Secret(_) | Error::TokenStore(_) => JobResult::Retry(e.to_string()),
            e => JobResult::Failed(e.to_string()),
        })
    }

    // --- Item status --------------------------------------------------------------

    fn record_status(
        &self,
        item_id: &str,
        label: &str,
        known: Option<(Option<String>, Option<String>)>,
        status: ItemStatus,
        error_code: Option<&str>,
    ) -> Result<bool> {
        let stored = self.db.begin()?.item(item_id)?;
        if stored
            .as_ref()
            .is_some_and(|s| s.status == ItemStatus::Removed)
        {
            tracing::info!("{label} was replaced by a newer link; ignoring");
            return Ok(true);
        }
        if stored
            .as_ref()
            .is_some_and(|s| s.status == status && s.error_code.as_deref() == error_code)
        {
            tracing::info!("{label} is already {status}");
            return Ok(true);
        }
        if status != ItemStatus::Ok && !self.email_status(item_id, label, status, error_code) {
            return Ok(false);
        }
        let now = self.now();
        let mut tx = self.db.begin()?;
        if tx.item(item_id)?.is_none() {
            let (institution_id, institution_name) = known.unwrap_or_default();
            tx.upsert_item(&Item {
                item_id: item_id.to_owned(),
                institution_id,
                institution_name,
                status,
                error_code: error_code.map(str::to_owned),
                updated_at: now,
                source: ItemSource::Plaid,
            })?;
        } else {
            tx.set_item_status(item_id, status, error_code, now)?;
        }
        tx.commit()?;
        tracing::info!("{label} is now {status}");
        Ok(true)
    }

    /// Emails a status change. A failed send is queued to be sent again (see
    /// [`Self::retry_mail`]), so the status is still recorded; `false` never happens
    /// now, but callers keep honouring it.
    fn email_status(
        &self,
        item_id: &str,
        label: &str,
        status: ItemStatus,
        error_code: Option<&str>,
    ) -> bool {
        let Some(notification) =
            render_item_status(label, item_id, status, error_code, self.clock.today())
        else {
            return true;
        };
        let notifier = match self.backend.notifier() {
            Ok(n) => n,
            Err(why) => {
                tracing::warn!("Not emailing that {label} is {status}: {why}");
                return true;
            }
        };
        match send_once(&self.db, &*notifier, &notification, &*self.clock) {
            Ok(_) => true,
            Err(e) => {
                let wait = MAIL_RETRY_FIRST;
                tracing::error!(
                    "Emailing that {label} is {status} failed (try 1 of {MAIL_ATTEMPTS}): {e}; \
                     trying again in {} min",
                    wait.as_mins()
                );
                self.queue_mail(MailRetry {
                    notification,
                    what: format!("that {label} is {status}"),
                    attempts: 1,
                    next_at: self.now() + wait,
                });
                true
            }
        }
    }
}

impl<B: Backend, D: Database + Send + Sync> Services<B, D> {
    /// What `POST /sync` does; [`Operations::sync_now`] logs how it went.
    fn sync_as_asked(&self, item_id: Option<&str>, refresh: bool) -> Result<SyncReport> {
        if refresh && !self.settings.refresh_enabled {
            return Err(Error::Config(REFRESH_REFUSED.to_owned()));
        }
        let environment = self.settings.environment.to_string();
        let mut items = self.backend.linked()?;
        if let Some(id) = item_id {
            items.retain(|i| i.item_id == id);
            if items.is_empty() {
                return Err(Error::NotFound(format!(
                    "No linked Item {id} in the {environment} environment"
                )));
            }
        }
        let mut report = SyncReport {
            environment,
            ok: true,
            ..SyncReport::default()
        };
        if items.is_empty() {
            return Ok(report);
        }
        let plaid = self.backend.plaid()?;
        if refresh {
            for item in &items {
                if let Err(e) = plaid.refresh_transactions(&item.access_token) {
                    report
                        .refresh_errors
                        .push(format!("{}: refresh failed: {e}", item.label()));
                }
            }
        }
        let sleep = |d| self.backend.pause(d);
        let outcomes = crate::sync::sync_items(&self.db, &plaid, &items, &*self.clock, &sleep)?;
        report.items = outcomes
            .iter()
            .map(crate::sync::ItemOutcome::summary)
            .collect();
        report.item_results = outcomes
            .iter()
            .map(crate::sync::ItemOutcome::detail)
            .collect();
        report.ok = report.refresh_errors.is_empty() && outcomes.iter().all(|o| o.result.is_ok());
        self.events.send(Event::JobFinished);
        let results = outcomes.iter().filter_map(|o| o.result.as_ref().ok());
        let classifier = self.backend.classifier();
        match classify_synced(&self.db, results, classifier.as_deref(), &*self.clock) {
            Ok(Some(summary)) if summary.total() > 0 => {
                report.classified = Some(summary.to_string());
            }
            Ok(_) => {}
            Err(e) => {
                report.error = Some(format!("classifying failed: {e}"));
                report.ok = false;
                return Ok(report);
            }
        }
        match self.alert_report(false) {
            Ok(alerts) => {
                report.ok &= alerts.error.is_none();
                report.alerts = Some(alerts);
            }
            Err(e) => {
                report.error = Some(format!("checking alerts failed: {e}"));
                report.ok = false;
            }
        }
        Ok(report)
    }
}

impl<B: Backend, D: Database + Send + Sync> Operations for Services<B, D> {
    fn environment(&self) -> Option<String> {
        Some(self.settings.environment.to_string())
    }

    fn sync_now(&self, item_id: Option<&str>, refresh: bool) -> Result<SyncReport> {
        tracing::info!("Sync started, as a client asked");
        let report = self.sync_as_asked(item_id, refresh);
        match &report {
            Err(e) => tracing::error!("Sync failed: {e}"),
            Ok(r) => {
                for e in r.refresh_errors.iter().chain(&r.error) {
                    tracing::error!("{e}");
                }
                if let Some(classified) = &r.classified {
                    tracing::info!("{classified}");
                }
                let items = if r.items.is_empty() {
                    "nothing is linked".to_owned()
                } else {
                    r.items.join("; ")
                };
                tracing::info!("Sync finished: {items}");
            }
        }
        report
    }

    fn email_test(&self) -> Result<Vec<String>> {
        let notifier = self.backend.notifier().map_err(Error::Config)?;
        let text = "This is a test email from goldman. Email is working.";
        notifier.send(&Notification {
            subject: "Goldman test email".to_owned(),
            text: text.to_owned(),
            html: format!("<p>{text}</p>"),
            key: crate::domain::SentLogKey {
                period_start: Some(self.clock.today()),
                ..crate::domain::SentLogKey::new("email-test")
            },
            covers: Vec::new(),
        })?;
        Ok(self.settings.email_to.clone())
    }

    fn send_report(
        &self,
        kind: ReportKind,
        period_of: Option<Date>,
        force: bool,
    ) -> Result<ReportSent> {
        let (outcome, _, period) = self.deliver_report(kind, period_of, force)?;
        Ok(ReportSent { outcome, period })
    }

    fn check_alerts(&self, dry_run: bool) -> Result<AlertReport> {
        self.alert_report(dry_run)
    }

    fn alerts_test(&self) -> Result<Vec<String>> {
        let notifier = self.backend.notifier().map_err(Error::Config)?;
        let mut mail = render_alert(&self.sample_alert());
        mail.subject = format!("{} [test]", mail.subject);
        mail.key = crate::domain::SentLogKey {
            period_start: Some(self.clock.today()),
            ..crate::domain::SentLogKey::new("alert-test")
        };
        mail.covers = Vec::new();
        notifier.send(&mail)?;
        Ok(self.settings.email_to.clone())
    }

    fn reclassify(
        &self,
        which: Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> Result<Reclassified> {
        let _running = self.start_redo()?;
        let watch = |progress: &RedoProgress| {
            if let Some((_, now)) = self.redo_state().running.as_mut() {
                now.clone_from(progress);
            }
        };
        let classifier = self.backend.classifier();
        let done = crate::domain::classify::redo_transactions(
            &self.db,
            &which,
            classifier.as_deref(),
            &*self.clock,
            redo_sources(source),
            method,
            &watch,
        )?;
        self.events.send(Event::Categorized);
        let failed = self.redo_state().running.as_mut().map_or(0, |(_, now)| {
            now.stage = RedoStage::Alerts;
            now.failed
        });
        let alerts = self.alerts_after_change();
        // Kept before the run stops showing, so that whoever sees it gone finds this.
        let mut state = self.redo_state();
        state.last = state.running.as_ref().map(|run| self.running_redo(run));
        drop(state);
        Ok(Reclassified {
            summary: done.summary.to_string(),
            alerts,
            examined: done.examined,
            changed: done.changed,
            waiting: done.waiting,
            failed,
            moves: done.moves,
        })
    }

    fn reclassify_progress(&self) -> RedoState {
        let state = self.redo_state();
        RedoState {
            progress: state.running.as_ref().map(|run| self.running_redo(run)),
            last: state.last.clone(),
        }
    }

    fn preview_reclassify(
        &self,
        which: Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> Result<RedoPreview> {
        let has_classifier = self.backend.classifier().is_some();
        crate::domain::classify::preview_redo(
            &self.db.begin()?,
            &which,
            redo_sources(source),
            method,
            has_classifier,
            self.now(),
        )
    }

    fn classifier(&self) -> Option<Box<dyn Classifier>> {
        self.backend.classifier()
    }

    fn link_token(&self, item_id: Option<&str>) -> Result<String> {
        let access = item_id
            .map(|id| self.entry_for(id))
            .transpose()?
            .map(|e| e.access_token);
        let plaid = self.backend.plaid()?;
        Ok(plaid.create_link_token(USER_ID, access.as_ref())?)
    }

    fn link_exchange(
        &self,
        public_token: &str,
        metadata: &Value,
        replaces: &[String],
    ) -> Result<LinkResult> {
        let plaid = self.backend.plaid()?;
        let old = replaces
            .iter()
            .map(|id| self.entry_for(id))
            .collect::<Result<Vec<_>>>()?;
        // Read before Plaid is asked, so that a failure here leaves nothing half done.
        let gone = self.gone_accounts(replaces)?;
        let (item_id, access_token) = plaid.exchange_public_token(public_token)?;
        let (institution_id, institution_name) = metadata_institution(metadata);
        let now = self.now();
        let mut entry = TokenEntry {
            institution_id,
            institution_name,
            accounts: metadata_accounts(metadata),
            linked_at: Some(now),
            updated_at: Some(now),
            replaces: old.iter().map(|e| e.item_id.clone()).collect(),
            ..TokenEntry::new(&item_id, access_token, self.settings.environment)
        };
        // From what Link reported, so that the first save already says what to hide.
        take_over(&mut entry, &gone);
        if let Err(e) = self.backend.save_entry(entry.clone()) {
            tracing::error!("Item {item_id} was linked but could not be saved: {e}");
            return Err(Error::TokenStore(format!(
                "The account was linked at Plaid (Item {item_id}) but the token store could \
                 not be written: {e}. Remove the Item at Plaid and link again."
            )));
        }
        tracing::info!("Linked Item {item_id}");
        let mut warnings = Vec::new();
        let mut entry = self.enrich(&plaid, entry, &mut warnings);
        // Again from Plaid's own account list, which is what a sync stores.
        let recorded = entry.resumes.clone();
        let unmatched = take_over(&mut entry, &gone);
        if entry.resumes != recorded
            && let Err(e) = self.backend.save_entry(entry.clone())
        {
            tracing::warn!("Could not save what Item {item_id} takes over: {e}");
            warnings.push(format!(
                "Could not save which accounts this link carries on: {e}"
            ));
        }
        if !unmatched.is_empty() {
            warnings.push(format!(
                "Not matched to a removed account, so nothing was hidden: {}",
                unmatched.join(", ")
            ));
        }
        for o in &old {
            self.remove_replaced(&plaid, o, &mut warnings);
        }
        self.events.send(Event::LinkChanged);
        Ok(LinkResult {
            item_id,
            institution_name: entry.institution_name,
            accounts: entry.accounts.into_iter().filter_map(|a| a.name).collect(),
            warnings,
        })
    }

    fn set_webhooks(&self, item_ids: Option<&[String]>) -> Result<WebhookOutcome> {
        let url = self.settings.webhook_url.clone();
        if url.is_empty() {
            return Err(Error::Config(
                "plaid.webhook_url is not set in the config file".to_owned(),
            ));
        }
        let all = self.backend.entries()?;
        let chosen: Vec<TokenEntry> = match item_ids {
            None => all,
            Some(ids) => {
                let unknown: Vec<&str> = ids
                    .iter()
                    .map(String::as_str)
                    .filter(|id| all.iter().all(|e| e.item_id != *id))
                    .collect();
                if !unknown.is_empty() {
                    return Err(self.no_item(&unknown.join(", ")));
                }
                let mut seen = std::collections::BTreeSet::new();
                ids.iter()
                    .filter(|id| seen.insert(id.as_str()))
                    .filter_map(|id| all.iter().find(|e| e.item_id == *id).cloned())
                    .collect()
            }
        };
        let mut outcome = WebhookOutcome {
            url: url.clone(),
            environment: self.settings.environment.to_string(),
            items: Vec::new(),
        };
        if chosen.is_empty() {
            return Ok(outcome);
        }
        let plaid = self.backend.plaid()?;
        for entry in &chosen {
            outcome.items.push(WebhookItem {
                name: item_label(entry),
                error: plaid
                    .update_webhook(&entry.access_token, &url)
                    .err()
                    .map(|e| e.to_string()),
            });
        }
        Ok(outcome)
    }

    fn fire_webhook(&self, item_id: &str, code: &str) -> Result<String> {
        if self.settings.environment != PlaidEnvironment::Sandbox {
            return Err(Error::Invalid(
                "fire-webhook works only with plaid.environment = \"sandbox\"".to_owned(),
            ));
        }
        if !FIRE_CODES.contains(&code) {
            return Err(Error::Invalid(format!(
                "code must be one of {}",
                FIRE_CODES.join(", ")
            )));
        }
        let entry = self.entry_for(item_id)?;
        self.backend
            .plaid()?
            .sandbox_fire_webhook(&entry.access_token, code)?;
        Ok(format!(
            "Plaid fired TRANSACTIONS/{code} for {}",
            item_label(&entry)
        ))
    }

    fn recurring(&self, inflows: bool, include_ended: bool) -> Result<RecurringReport> {
        let plaid = self.backend.plaid()?;
        let entries = self.backend.entries()?;
        let accounts = self.db.begin()?.accounts(None, false)?;
        let mut streams: Vec<RecurringStream> = Vec::new();
        let mut errors = Vec::new();
        for entry in &entries {
            let ids: Vec<String> = accounts
                .iter()
                .filter(|a| a.item_id == entry.item_id)
                .map(|a| a.account_id.clone())
                .collect();
            if ids.is_empty() {
                continue;
            }
            match plaid.recurring_transactions(&entry.access_token, &ids) {
                Ok(found) => streams.extend(found),
                Err(e) => errors.push(format!("{}: {e}", item_label(entry))),
            }
        }
        let chosen: Vec<RecurringStream> = select(&streams, inflows, include_ended)
            .into_iter()
            .cloned()
            .collect();
        let currency = chosen
            .first()
            .map_or(Currency::USD, |s| s.average_amount.currency());
        let view = |s: &RecurringStream| RecurringView {
            name: s.name().to_owned(),
            account: accounts
                .iter()
                .find(|a| a.account_id == s.account_id)
                .map_or_else(|| s.account_id.clone(), |a| a.name.clone()),
            frequency: s.frequency.to_string(),
            average_amount: s.average_amount.decimal(),
            monthly_amount: monthly_amount(s).map(|m| m.decimal()),
            last_amount: s.last_amount.decimal(),
            first_date: s.first_date,
            last_date: s.last_date,
            next_date: s.predicted_next_date,
            active: s.is_active,
            status: s.status.to_string(),
        };
        Ok(RecurringReport {
            streams: chosen.iter().map(view).collect(),
            monthly_total: monthly_total(&chosen, currency).to_string(),
            errors,
        })
    }

    fn doctor(&self) -> Vec<Check> {
        let settings = &self.settings;
        let mut checks = vec![doctor::check_config(
            &settings.config_file,
            settings.config_found,
        )];
        checks.extend(doctor::check_secrets(|name| self.backend.secret_set(name)));
        let environment = settings.environment.to_string();
        checks.push(doctor::check_tokens(
            self.backend
                .entries()
                .map(|e| e.len())
                .map_err(|e| e.to_string()),
            &self.backend.token_location(),
            &environment,
        ));
        let items = self.db.begin().and_then(|tx| tx.items());
        checks.push(doctor::check_database(
            items.as_ref().map(|_| ()).map_err(ToString::to_string),
            &settings.database,
        ));
        if let Ok(items) = &items {
            checks.push(doctor::check_items(items));
        }
        checks.push(doctor::check_service(
            "smtp",
            self.backend.check_smtp(),
            "no [email] host in config.toml",
        ));
        checks.push(doctor::check_service(
            "pubsub",
            self.backend.check_pubsub(),
            "GCP_HOME_KEY is not set (only the webhook listener needs it)",
        ));
        checks
    }

    fn link_items(&self) -> Result<LinkedItems> {
        Ok(LinkedItems {
            environment: self.settings.environment.to_string(),
            location: self.backend.token_location(),
            items: self
                .backend
                .entries()?
                .iter()
                .map(|e| self.view(e))
                .collect(),
        })
    }

    fn link_duplicates(&self, metadata: &Value) -> Result<Vec<LinkedView>> {
        let entries = self.backend.entries()?;
        Ok(super::link::duplicates(&entries, metadata)
            .into_iter()
            .map(|e| self.view(e))
            .collect())
    }

    fn link_update_done(&self, item_id: &str) -> Result<Vec<String>> {
        let entry = self.entry_for(item_id)?;
        let mut warnings = Vec::new();
        let accounts = match self.backend.plaid()?.get_accounts(&entry.access_token) {
            Ok(found) => token_accounts(&found),
            Err(e) => {
                tracing::warn!("Item {item_id} account refresh failed: {e}");
                warnings.push(format!("Could not refresh the account list: {e}"));
                Vec::new()
            }
        };
        let updated = TokenEntry {
            accounts: if accounts.is_empty() {
                entry.accounts.clone()
            } else {
                accounts
            },
            updated_at: Some(self.now()),
            ..entry
        };
        self.backend.save_entry(updated)?;
        self.events.send(Event::LinkChanged);
        Ok(warnings)
    }

    fn link_status(&self) -> Result<Vec<ItemState>> {
        let entries = self.backend.entries()?;
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let plaid = self.backend.plaid()?;
        Ok(entries
            .iter()
            .map(|e| ItemState {
                item_id: e.item_id.clone(),
                status: match plaid.get_item(&e.access_token) {
                    Ok(item) => item.error_code.unwrap_or_else(|| "ok".to_owned()),
                    Err(error) => error.code.unwrap_or_else(|| "UNKNOWN".to_owned()),
                },
            })
            .collect())
    }

    fn link_remove(&self, item_id: &str) -> Result<()> {
        let entry = self.entry_for(item_id)?;
        self.remove_linked(&self.backend.plaid()?, &entry)?;
        self.events.send(Event::LinkChanged);
        Ok(())
    }

    fn link_reset_login(&self, item_id: &str) -> Result<()> {
        if self.settings.environment != PlaidEnvironment::Sandbox {
            return Err(Error::Invalid(
                "reset-login works only with plaid.environment = \"sandbox\"".to_owned(),
            ));
        }
        let entry = self.entry_for(item_id)?;
        self.backend
            .plaid()?
            .sandbox_reset_login(&entry.access_token)?;
        Ok(())
    }

    fn link_import(&self, document: &str, dry_run: bool) -> Result<LinkImport> {
        let location = self.backend.token_location();
        let incoming = crate::services::tokens::parse_document(document, "The upload")
            .map_err(|e| Error::Invalid(e.to_string()))?;
        let existing = self.backend.all_entries()?;
        let (new, held): (Vec<TokenEntry>, Vec<TokenEntry>) = incoming
            .into_iter()
            .partition(|e| existing.iter().all(|x| x.item_id != e.item_id));
        let mut report = LinkImport {
            location,
            skipped: held.len(),
            new: new.iter().map(|e| self.view(e)).collect(),
            ..LinkImport::default()
        };
        if dry_run || new.is_empty() {
            return Ok(report);
        }
        for entry in &new {
            self.backend.save_entry(entry.clone())?;
        }
        tracing::info!("Imported {} Item(s)", new.len());
        self.events.send(Event::LinkChanged);
        let current: Vec<&TokenEntry> = new
            .iter()
            .filter(|e| e.environment == self.settings.environment)
            .collect();
        if current.is_empty() {
            return Ok(report);
        }
        let plaid = match self.backend.plaid() {
            Ok(plaid) => plaid,
            Err(e) => {
                report.lookup_skipped = Some(e.to_string());
                return Ok(report);
            }
        };
        for entry in current {
            let mut warnings = Vec::new();
            self.enrich(&plaid, entry.clone(), &mut warnings);
            report.warnings.extend(
                warnings
                    .into_iter()
                    .map(|w| format!("{}: {w}", entry.item_id)),
            );
        }
        Ok(report)
    }
}

impl LinkedView {
    fn of(entry: &TokenEntry, zone: &jiff::tz::TimeZone) -> Self {
        Self {
            item_id: entry.item_id.clone(),
            environment: entry.environment.to_string(),
            institution_id: entry.institution_id.clone(),
            institution_name: entry.institution_name.clone(),
            accounts: entry
                .accounts
                .iter()
                .map(|a| LinkedAccount {
                    account_id: a.account_id.clone(),
                    name: a.name.clone(),
                    official_name: a.official_name.clone(),
                    mask: a.mask.clone(),
                    subtype: a.subtype.clone(),
                    kind: a.kind.clone(),
                })
                .collect(),
            linked: entry
                .linked_at
                .map(|at| at.to_zoned_datetime(zone.clone()).date()),
        }
    }
}

/// Records on `entry` the accounts it takes over of `gone` (see [`takeovers`]), and
/// returns what to call those of its accounts that no single one matches.
fn take_over(entry: &mut TokenEntry, gone: &[(Option<String>, Account)]) -> Vec<String> {
    let here: Vec<Account> = gone
        .iter()
        .filter(|(institution, _)| institution.is_some() && *institution == entry.institution_id)
        .map(|(_, account)| account.clone())
        .collect();
    let (resumes, unmatched) = takeovers(&entry.accounts, &here);
    let unmatched = unmatched
        .into_iter()
        .map(|a| {
            let name = a.name.as_deref().unwrap_or(&a.account_id);
            match &a.mask {
                Some(mask) => format!("{name} ··{mask}"),
                None => name.to_owned(),
            }
        })
        .collect();
    entry.resumes = Some(resumes);
    unmatched
}

/// How messages name an Item: the institution, else the id.
fn item_label(entry: &TokenEntry) -> String {
    format!(
        "{} ({})",
        entry.institution_name.as_deref().unwrap_or("Item"),
        entry.item_id
    )
}

impl<B: Backend, D: Database + Send + Sync> JobRunner for Services<B, D> {
    fn run(&self, job: Job) -> JobResult {
        if matches!(job, Job::Sync | Job::Refresh) {
            *self
                .last_sync_detail
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        self.run_job(job)
    }

    fn detail(&self, job: Job) -> Option<Vec<crate::sync::ItemResult>> {
        // A refresh ends in a sync, so it has the same numbers.
        if !matches!(job, Job::Sync | Job::Refresh) {
            return None;
        }
        self.last_sync_detail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    fn poll(&self) {
        self.retry_mail();
    }
}

impl<B: Backend, D: Database + Send + Sync> ListenHandler for Services<B, D> {
    fn sync(&self, item_id: &str) -> SyncAttempt {
        let items = match self.backend.linked() {
            Ok(items) => items,
            Err(e) => {
                tracing::error!("Cannot read the linked Items: {e}");
                return SyncAttempt::Failed;
            }
        };
        let Some(item) = items.into_iter().find(|i| i.item_id == item_id) else {
            tracing::warn!(
                "Item {item_id} is not linked in the {} environment; ignoring its webhook",
                self.settings.environment
            );
            return SyncAttempt::Skipped;
        };
        let plaid = match self.backend.plaid() {
            Ok(p) => p,
            Err(e) => {
                tracing::error!("Sync of {} failed: {e}", item.label());
                return SyncAttempt::Failed;
            }
        };
        let sleep = |d| self.backend.pause(d);
        match sync_item(&self.db, &plaid, &item, &*self.clock, &sleep) {
            Ok(result) => {
                tracing::info!(
                    "synced {} +{} ~{} -{}",
                    item.label(),
                    result.added,
                    result.modified,
                    result.removed
                );
                SyncAttempt::Synced(result)
            }
            Err(Error::Plaid(e)) if e.is_login_required() => {
                tracing::warn!("{} needs a new login: {e}", item.label());
                let code = e.code.clone();
                if let Err(e) = self.record_status(
                    &item.item_id,
                    item.label(),
                    Some((item.institution_id.clone(), item.institution_name.clone())),
                    ItemStatus::LoginRequired,
                    code.as_deref(),
                ) {
                    tracing::error!("Cannot record the status of {}: {e}", item.label());
                }
                SyncAttempt::Skipped
            }
            Err(e) => {
                tracing::error!("Sync of {} failed: {e}", item.label());
                SyncAttempt::Failed
            }
        }
    }

    fn after_sync(&self, results: &[SyncResult]) {
        self.after_sync(&results.iter().collect::<Vec<_>>());
        self.events.send(Event::JobFinished);
    }

    fn set_item_status(&self, webhook: &Webhook, action: &Action) -> bool {
        let (Some(item_id), Action::SetItemStatus { status, error_code }) =
            (webhook.item_id.as_deref(), action)
        else {
            return true;
        };
        let stored = match self.db.begin().and_then(|tx| tx.item(item_id)) {
            Ok(stored) => stored,
            Err(e) => {
                tracing::error!("Cannot read Item {item_id}: {e}");
                return false;
            }
        };
        let (label, known) = if let Some(item) = stored {
            let label = item
                .institution_name
                .clone()
                .unwrap_or_else(|| item.item_id.clone());
            (label, Some((item.institution_id, item.institution_name)))
        } else {
            match self.backend.linked() {
                Err(e) => {
                    tracing::error!("Cannot read the linked Items: {e}");
                    return false;
                }
                Ok(items) => match items.into_iter().find(|i| i.item_id == item_id) {
                    None => {
                        tracing::warn!(
                            "Item {item_id} is not linked in the {} environment; ignoring its webhook",
                            self.settings.environment
                        );
                        return true;
                    }
                    Some(i) => (
                        i.label().to_owned(),
                        Some((i.institution_id.clone(), i.institution_name.clone())),
                    ),
                },
            }
        };
        match self.record_status(item_id, &label, known, *status, error_code.as_deref()) {
            Ok(done) => done,
            Err(e) => {
                tracing::error!("Cannot record the status of {label}: {e}");
                false
            }
        }
    }

    fn linked_items(&self) -> Option<Vec<String>> {
        match self.backend.linked() {
            Ok(items) => Some(items.into_iter().map(|i| i.item_id).collect()),
            Err(e) => {
                tracing::error!("Cannot read the linked Items: {e}");
                None
            }
        }
    }
}

// --- The real backend ------------------------------------------------------------

/// Resolves secrets from the environment and the password store each time it is asked.
pub struct SystemBackend {
    config: Config,
    env: Env,
    paths: Paths,
}

impl SystemBackend {
    #[must_use]
    pub fn new(config: Config, env: Env) -> Self {
        let paths = Paths::from_env(&env);
        Self { config, env, paths }
    }

    fn secret(&self, name: SecretName) -> Result<crate::secrets::Secret> {
        let store = GpgPass::new(self.paths.password_store.clone(), &self.env);
        Secrets::new(&self.env, &self.config.secrets, &store).resolve(name)
    }
}

impl Backend for SystemBackend {
    type Plaid = PlaidClient;

    fn plaid(&self) -> Result<PlaidClient> {
        Ok(PlaidClient::new(
            PlaidSettings::from(&self.config.plaid),
            self.secret(SecretName::PlaidClientId)?,
            self.secret(SecretName::PlaidSecret)?,
        ))
    }

    fn entries(&self) -> Result<Vec<TokenEntry>> {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env)
            .items(self.config.plaid.environment)
    }

    fn all_entries(&self) -> Result<Vec<TokenEntry>> {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env).load()
    }

    fn save_entry(&self, entry: TokenEntry) -> Result<()> {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env).upsert(entry)
    }

    fn remove_entry(&self, item_id: &str) -> Result<()> {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env)
            .remove(item_id)
            .map(|_| ())
    }

    fn secret_set(&self, name: SecretName) -> bool {
        self.secret(name).is_ok()
    }

    fn token_location(&self) -> String {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env).location()
    }

    fn check_smtp(&self) -> Option<std::result::Result<String, String>> {
        let host = self.config.email.host.clone()?;
        let tried = self
            .secret(SecretName::SmtpPassword)
            .map_err(|e| e.to_string())
            .and_then(|password| {
                SmtpNotifier::new(&self.config.email, password).map_err(|e| e.to_string())
            })
            .and_then(|n| n.check().map_err(|e| e.to_string()))
            .map(|()| format!("logged in to {host}:{}", self.config.email.port));
        Some(tried)
    }

    fn check_pubsub(&self) -> Option<std::result::Result<String, String>> {
        self.secret(SecretName::GcpHomeKey).ok()?;
        let source = LazyPubSub::new(self.config.clone(), self.env.clone());
        Some(
            source
                .check()
                .map(|()| format!("{} exists and can be pulled", source.describe()))
                .map_err(|e| e.to_string()),
        )
    }

    fn classifier(&self) -> Option<Box<dyn Classifier>> {
        match self.secret(SecretName::TypesafeApiKey) {
            Ok(key) => Some(Box::new(JevClient::new(key))),
            Err(e) => {
                tracing::warn!("Classifying by rules only: {e}");
                None
            }
        }
    }

    fn notifier(&self) -> std::result::Result<Box<dyn Notifier>, String> {
        let password = self
            .secret(SecretName::SmtpPassword)
            .map_err(|e| e.to_string())?;
        SmtpNotifier::new(&self.config.email, password)
            .map(|n| Box::new(n) as Box<dyn Notifier>)
            .map_err(|e| e.to_string())
    }

    fn backup_database(&self, stamp: &str, keep: usize) -> Result<String> {
        let database = self.config.active_database();
        let folder = database
            .parent()
            .map_or_else(|| "backups".into(), |p| p.join("backups"));
        let (copy, deleted) = crate::storage::backup_into(&database, &folder, stamp, keep)?;
        Ok(format!(
            "Backed up to {}; deleted {} old cop{}",
            copy.display(),
            deleted.len(),
            if deleted.len() == 1 { "y" } else { "ies" }
        ))
    }

    fn pause(&self, how_long: Duration) {
        std::thread::sleep(how_long);
    }
}

/// Pub/Sub, connected on first use: the credentials may sit in a locked password store
/// when the server starts, and a failure to connect is one the loop retries.
pub struct LazyPubSub {
    config: Config,
    env: Env,
    paths: Paths,
    client: std::sync::Mutex<Option<Arc<PubSubClient>>>,
}

impl LazyPubSub {
    #[must_use]
    pub fn new(config: Config, env: Env) -> Self {
        let paths = Paths::from_env(&env);
        Self {
            config,
            env,
            paths,
            client: std::sync::Mutex::new(None),
        }
    }

    fn client(&self) -> std::result::Result<Arc<PubSubClient>, SourceError> {
        let mut slot = self
            .client
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(client) = &*slot {
            return Ok(Arc::clone(client));
        }
        let transient = |e: Error| SourceError {
            message: e.to_string(),
            transient: true,
        };
        let store = GpgPass::new(self.paths.password_store.clone(), &self.env);
        let secrets = Secrets::new(&self.env, &self.config.secrets, &store);
        // Without GCP_HOME_KEY the client uses Application Default Credentials.
        let key = match secrets.resolve(SecretName::GcpHomeKey) {
            Ok(key) => Some(key),
            Err(Error::Secret(m)) if m.contains("is not set") => None,
            Err(e) => return Err(transient(e)),
        };
        let client = Arc::new(
            PubSubClient::new(&self.config.pubsub.subscription, key.as_ref(), &self.env)
                .map_err(transient)?,
        );
        *slot = Some(Arc::clone(&client));
        Ok(client)
    }
}

impl MessageSource for LazyPubSub {
    fn describe(&self) -> &str {
        &self.config.pubsub.subscription
    }

    fn check(&self) -> std::result::Result<(), SourceError> {
        self.client()?.check()
    }

    fn pull(
        &self,
        max: u32,
        timeout: Duration,
    ) -> std::result::Result<Vec<InboundMessage>, SourceError> {
        self.client()?.pull(max, timeout)
    }

    fn ack(&self, ack_ids: &[&str]) -> std::result::Result<(), SourceError> {
        self.client()?.ack(ack_ids)
    }

    fn extend(&self, ack_ids: &[&str], seconds: u32) -> std::result::Result<(), SourceError> {
        self.client()?.extend(ack_ids, seconds)
    }
}
