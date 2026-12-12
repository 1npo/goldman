//! What the server's jobs and webhook loop do: sync, classify, alert, report, back
//! up, and record Item status.
//!
//! Secrets are resolved when a job runs, not at start: a locked password store makes
//! the job retry (see [`schedule`](super::schedule)) instead of keeping the server
//! from starting. Everything outside the database comes through a [`Backend`], so
//! tests supply fakes.

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;

use super::api::{Bus, Event};
use super::listener::{ListenHandler, SyncAttempt};
use super::schedule::{Job, JobResult, JobRunner, ReportKind};
use crate::config::{Config, Env, Paths, PlaidEnvironment};
use crate::domain::alerts::{AlertSettings, evaluate_alerts, send_alerts, unsent};
use crate::domain::classify::Classifier;
use crate::domain::notify::{Notification, force_send};
use crate::domain::notify::{Notifier, SendOutcome, send_once};
use crate::domain::reports::{build_report, due_report};
use crate::domain::webhooks::{Action, Webhook};
use crate::domain::{Clock, Item, ItemSource, ItemStatus, Period, PeriodKind};
use crate::error::{Error, Result};
use crate::secrets::{GpgPass, SecretName, Secrets};
use crate::services::email::{SmtpNotifier, render_alert, render_item_status, render_report};
use crate::services::jev::JevClient;
use crate::services::plaid::{Plaid, PlaidClient, PlaidSettings};
use crate::services::pubsub::{InboundMessage, MessageSource, PubSubClient, SourceError};
use crate::services::tokens::TokenStore;
use crate::storage::{Database as _, SqliteDb, Tx as _};
use crate::sync::{AlertCheck, LinkedItem, SyncResult, check_alerts, classify_synced, sync_item};

/// How long a refresh job waits for Plaid before it syncs.
const REFRESH_WAIT: Duration = Duration::from_secs(120);
/// Copies of the database a backup keeps.
const BACKUPS_KEPT: usize = 14;

/// The outside world: what needs secrets, the network, or the password store.
pub trait Backend: Send + Sync {
    type Plaid: Plaid;

    /// A Plaid client. Fails with [`Error::Secret`] while the store is locked.
    fn plaid(&self) -> Result<Self::Plaid>;
    /// The Items linked in the active Plaid environment.
    fn linked(&self) -> Result<Vec<LinkedItem>>;
    /// The classifier, or `None` to classify by rules only.
    fn classifier(&self) -> Option<Box<dyn Classifier>>;
    /// The mailer, or why there is none.
    fn notifier(&self) -> std::result::Result<Box<dyn Notifier>, String>;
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
}

impl Settings {
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        Self {
            environment: config.plaid.environment,
            refresh_enabled: config.plaid.refresh_enabled,
            alerts: AlertSettings {
                thresholds: config.alerts.thresholds.clone(),
                single_charge_over: config.alerts.single_charge_over.clone(),
                category_limits: config.alerts.category_limits.clone(),
                week_start: config.week_start,
            },
            week_start: config.week_start,
        }
    }
}

/// What the API asks of the server beyond the database. Each call resolves its own
/// secrets, so a locked password store is an error for that request only.
pub trait Operations: Send + Sync {
    /// Syncs every Item; `refresh` asks Plaid to fetch new data first.
    fn sync_now(&self, refresh: bool) -> Result<SyncOutcome>;
    fn email_test(&self) -> Result<String>;
    fn send_report(&self, kind: ReportKind, period_of: Option<Date>, force: bool)
    -> Result<String>;
    fn check_alerts(&self, dry_run: bool) -> Result<String>;
}

/// How a requested sync went: `ok` is false when an Item failed for another reason
/// than needing a new login.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SyncOutcome {
    pub ok: bool,
    pub message: String,
}

pub struct Services<B> {
    backend: B,
    db: SqliteDb,
    clock: Arc<dyn Clock>,
    settings: Settings,
    events: Bus,
}

impl<B: Backend> Services<B> {
    pub fn new(
        backend: B,
        db: SqliteDb,
        clock: Arc<dyn Clock>,
        settings: Settings,
        events: Bus,
    ) -> Self {
        Self {
            backend,
            db,
            clock,
            settings,
            events,
        }
    }

    fn now(&self) -> Timestamp {
        self.clock.now().timestamp()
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
        if force {
            force_send(&self.db, &*notifier, &notification, &*self.clock)?;
            return Ok(format!("Sent: {}", notification.subject));
        }
        let outcome = send_once(&self.db, &*notifier, &notification, &*self.clock)?;
        Ok(match outcome {
            SendOutcome::Sent => format!("Sent: {}", notification.subject),
            SendOutcome::AlreadySent => format!("Already sent: {}", notification.subject),
            SendOutcome::InProgress => format!("Being sent: {}", notification.subject),
        })
    }

    fn backup(&self) -> Result<JobResult> {
        let folder = self
            .db
            .path()
            .parent()
            .map_or_else(|| "backups".into(), |p| p.join("backups"));
        std::fs::create_dir_all(&folder)
            .map_err(|e| Error::Storage(format!("Cannot create {}: {e}", folder.display())))?;
        let stamp = self.clock.now().strftime("%Y%m%d-%H%M%S").to_string();
        let (copy, deleted) =
            crate::storage::backup_into(self.db.path(), &folder, &stamp, BACKUPS_KEPT)?;
        Ok(JobResult::Done(format!(
            "Backed up to {}; deleted {} old cop{}",
            copy.display(),
            deleted.len(),
            if deleted.len() == 1 { "y" } else { "ies" }
        )))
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

    /// `false` when the email failed, so the webhook is delivered again.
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
                tracing::error!("Emailing that {label} is {status} failed: {e}");
                false
            }
        }
    }
}

impl<B: Backend> Operations for Services<B> {
    fn sync_now(&self, refresh: bool) -> Result<SyncOutcome> {
        if refresh && !self.settings.refresh_enabled {
            return Err(Error::Config(
                "Refreshing is off: set refresh_enabled = true under [plaid] \
                 (Plaid bills it as an add-on)"
                    .to_owned(),
            ));
        }
        let result = if refresh {
            self.refresh()?
        } else {
            self.sync_all()?
        };
        let (ok, message) = match result {
            JobResult::Done(m) => (true, m),
            JobResult::Failed(m) | JobResult::Retry(m) => (false, m),
        };
        self.events.send(Event::JobFinished);
        Ok(SyncOutcome { ok, message })
    }

    fn email_test(&self) -> Result<String> {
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
        Ok("Sent a test email".to_owned())
    }

    fn send_report(
        &self,
        kind: ReportKind,
        period_of: Option<Date>,
        force: bool,
    ) -> Result<String> {
        self.send_report_for(kind, period_of, force)
    }

    fn check_alerts(&self, dry_run: bool) -> Result<String> {
        let alerts = evaluate_alerts(&self.db, self.clock.today(), &self.settings.alerts)?;
        let due = unsent(&self.db, alerts, self.now())?;
        if due.is_empty() {
            return Ok("No new alerts".to_owned());
        }
        let subjects = |alerts: &[crate::domain::alerts::Alert]| {
            alerts
                .iter()
                .map(|a| format!("  {}", render_alert(a).subject))
                .collect::<Vec<_>>()
                .join("\n")
        };
        if dry_run {
            return Ok(format!("Would send {}:\n{}", due.len(), subjects(&due)));
        }
        let notifier = self.backend.notifier().map_err(Error::Config)?;
        let run = send_alerts(&self.db, &*notifier, &due, render_alert, &*self.clock)?;
        if let Some(e) = run.error {
            return Err(e.into());
        }
        Ok(format!("Sent {}:\n{}", run.sent.len(), subjects(&run.sent)))
    }
}

impl<B: Backend> JobRunner for Services<B> {
    fn run(&self, job: Job) -> JobResult {
        self.run_job(job)
    }
}

impl<B: Backend> ListenHandler for Services<B> {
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

    fn linked(&self) -> Result<Vec<LinkedItem>> {
        let store = TokenStore::open(&self.paths, &self.env);
        Ok(store
            .items(self.config.plaid.environment)?
            .into_iter()
            .map(LinkedItem::from)
            .collect())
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
