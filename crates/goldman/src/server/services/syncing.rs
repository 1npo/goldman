//! Syncing when a job, a client, or a webhook asks; Item status; and pointing
//! webhooks at the relay.

use super::linking::item_label;
use super::{Backend, REFRESH_REFUSED, Services, SyncReport, WebhookItem, WebhookOutcome};
use crate::config::PlaidEnvironment;
use crate::domain::webhooks::{Action, Webhook};
use crate::domain::{Item, ItemSource, ItemStatus};
use crate::error::{Error, Result};
use crate::server::api::Event;
use crate::server::listener::{ListenHandler, SyncAttempt};
use crate::server::schedule::JobResult;
use crate::services::plaid::Plaid;
use crate::services::tokens::TokenEntry;
use crate::storage::{Database, Tx as _};
use crate::sync::{SyncResult, classify_synced, sync_item};

/// The codes `fire_webhook` accepts.
const FIRE_CODES: [&str; 2] = ["SYNC_UPDATES_AVAILABLE", "DEFAULT_UPDATE"];

impl<B: Backend, D: Database> Services<B, D> {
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
}

impl<B: Backend, D: Database + Send + Sync> Services<B, D> {
    /// What `POST /sync` does; [`Operations::sync_now`] logs how it went.
    pub(super) fn sync_as_asked(&self, item_id: Option<&str>, refresh: bool) -> Result<SyncReport> {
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

    pub(super) fn set_webhooks(&self, item_ids: Option<&[String]>) -> Result<WebhookOutcome> {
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

    pub(super) fn fire_webhook(&self, item_id: &str, code: &str) -> Result<String> {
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
