//! What the API asks of the server: [`Operations`], and `Services` as it.
//!
//! A method with a long body lives with its concern (linking, syncing, mail,
//! reclassifying) as an inherent method of the same name. Inherent methods take
//! precedence, so `self.x()` in `x` here calls that one; if it went missing, the
//! `unconditional_recursion` lint would fail the build.

use jiff::civil::Date;
use serde_json::Value;

use super::linking::item_label;
use super::{
    AlertReport, Backend, ItemState, LinkImport, LinkedItems, Reclassified, RecurringReport,
    RecurringView, RedoSource, RedoState, ReportSent, Services, SyncReport, WebhookOutcome,
};
use crate::doctor::{self, Check};
use crate::domain::Currency;
use crate::domain::classify::{Classifier, Method, Redo, RedoPreview};
use crate::domain::recurring::{RecurringStream, monthly_amount, monthly_total, select};
use crate::error::Result;
use crate::protocol::{LinkResult, LinkedView};
use crate::server::schedule::ReportKind;
use crate::services::plaid::Plaid;
use crate::storage::{Database, Tx as _};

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
        self.email_test()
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
        self.alerts_test()
    }

    fn reclassify(
        &self,
        which: Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> Result<Reclassified> {
        self.reclassify(&which, source, method)
    }

    fn reclassify_progress(&self) -> RedoState {
        self.reclassify_progress()
    }

    fn preview_reclassify(
        &self,
        which: Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> Result<RedoPreview> {
        self.preview_reclassify(&which, source, method)
    }

    fn classifier(&self) -> Option<Box<dyn Classifier>> {
        self.backend.classifier()
    }

    fn link_token(&self, item_id: Option<&str>) -> Result<String> {
        self.link_token(item_id)
    }

    fn link_exchange(
        &self,
        public_token: &str,
        metadata: &Value,
        replaces: &[String],
    ) -> Result<LinkResult> {
        self.link_exchange(public_token, metadata, replaces)
    }

    fn set_webhooks(&self, item_ids: Option<&[String]>) -> Result<WebhookOutcome> {
        self.set_webhooks(item_ids)
    }

    fn fire_webhook(&self, item_id: &str, code: &str) -> Result<String> {
        self.fire_webhook(item_id, code)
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
        self.link_items()
    }

    fn link_duplicates(&self, metadata: &Value) -> Result<Vec<LinkedView>> {
        self.link_duplicates(metadata)
    }

    fn link_update_done(&self, item_id: &str) -> Result<Vec<String>> {
        self.link_update_done(item_id)
    }

    fn link_status(&self) -> Result<Vec<ItemState>> {
        self.link_status()
    }

    fn link_remove(&self, item_id: &str) -> Result<()> {
        self.link_remove(item_id)
    }

    fn link_reset_login(&self, item_id: &str) -> Result<()> {
        self.link_reset_login(item_id)
    }

    fn link_import(&self, document: &str, dry_run: bool) -> Result<LinkImport> {
        self.link_import(document, dry_run)
    }
}
