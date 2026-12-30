//! An `Operations` that answers from a script and records what it was asked, for the
//! CLI tests of the commands that need Plaid or mail.

use std::sync::Mutex;

use goldman::doctor::Check;
use goldman::domain::classify::{Method, Redo, RedoPreview};
use goldman::protocol::{LinkResult, LinkedView};
use goldman::server::schedule::ReportKind;
use goldman::server::services::{
    AlertReport, ItemState, LinkImport, LinkedItems, Operations, Reclassified, RecurringReport,
    RedoSource, RedoState, ReportOutcome, ReportSent, SyncReport, WebhookOutcome,
};
use jiff::civil::Date;
use serde_json::Value;

fn named(which: &Redo) -> String {
    match which {
        Redo::Between { since, until } => format!("{since:?}..{until:?}"),
        Redo::Ids(ids) => ids.join(","),
    }
}

/// Every answer starts as a quiet success; set a field to script another. `fail`
/// makes the next call fail.
pub struct ScriptedOps {
    pub calls: Mutex<Vec<String>>,
    pub fail: Mutex<Option<goldman::Error>>,
    pub sync: Mutex<SyncReport>,
    pub alerts: Mutex<AlertReport>,
    pub report: Mutex<ReportSent>,
    pub reclassified: Mutex<Reclassified>,
    pub redo_preview: Mutex<RedoPreview>,
    pub webhooks: Mutex<WebhookOutcome>,
    pub recurring: Mutex<RecurringReport>,
    pub to: Vec<String>,
}

impl Default for ScriptedOps {
    fn default() -> Self {
        Self {
            calls: Mutex::default(),
            fail: Mutex::default(),
            sync: Mutex::new(SyncReport {
                environment: "sandbox".to_owned(),
                ok: true,
                ..SyncReport::default()
            }),
            alerts: Mutex::default(),
            report: Mutex::new(ReportSent {
                outcome: ReportOutcome::Sent,
                period: "2026-10".to_owned(),
            }),
            redo_preview: Mutex::new(RedoPreview {
                examined: 6,
                rule_changes: 2,
                rule_same: 1,
                classifier: 3,
                ..RedoPreview::default()
            }),
            reclassified: Mutex::new(Reclassified {
                summary: "Categorized 0: 0 rule, 0 decision model, 0 need a category".to_owned(),
                alerts: Some(AlertReport::default()),
                examined: 0,
                changed: 0,
                waiting: 0,
                failed: 0,
                moves: Vec::new(),
            }),
            webhooks: Mutex::new(WebhookOutcome {
                url: "https://relay.example/webhook".to_owned(),
                environment: "sandbox".to_owned(),
                items: Vec::new(),
            }),
            recurring: Mutex::new(RecurringReport {
                streams: Vec::new(),
                monthly_total: "$0.00".to_owned(),
                errors: Vec::new(),
            }),
            to: vec!["me@example.com".to_owned(), "you@example.com".to_owned()],
        }
    }
}

impl ScriptedOps {
    fn note(&self, call: String) -> goldman::Result<()> {
        self.calls.lock().unwrap().push(call);
        self.fail.lock().unwrap().take().map_or(Ok(()), Err)
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Operations for ScriptedOps {
    fn sync_now(&self, item_id: Option<&str>, refresh: bool) -> goldman::Result<SyncReport> {
        self.note(format!("sync {item_id:?} {refresh}"))?;
        Ok(self.sync.lock().unwrap().clone())
    }

    fn email_test(&self) -> goldman::Result<Vec<String>> {
        self.note("email_test".to_owned())?;
        Ok(self.to.clone())
    }

    fn send_report(
        &self,
        kind: ReportKind,
        period_of: Option<Date>,
        force: bool,
    ) -> goldman::Result<ReportSent> {
        self.note(format!("report {} {period_of:?} {force}", kind.as_str()))?;
        Ok(self.report.lock().unwrap().clone())
    }

    fn check_alerts(&self, dry_run: bool) -> goldman::Result<AlertReport> {
        self.note(format!("alerts {dry_run}"))?;
        Ok(self.alerts.lock().unwrap().clone())
    }

    fn alerts_test(&self) -> goldman::Result<Vec<String>> {
        self.note("alerts_test".to_owned())?;
        Ok(self.to.clone())
    }

    fn reclassify(
        &self,
        which: Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> goldman::Result<Reclassified> {
        self.note(format!(
            "reclassify {} {source:?} {method:?}",
            named(&which)
        ))?;
        Ok(self.reclassified.lock().unwrap().clone())
    }

    fn reclassify_progress(&self) -> RedoState {
        RedoState::default()
    }

    fn preview_reclassify(
        &self,
        which: Redo,
        source: Option<RedoSource>,
        method: Method,
    ) -> goldman::Result<RedoPreview> {
        self.note(format!("preview {} {source:?} {method:?}", named(&which)))?;
        Ok(self.redo_preview.lock().unwrap().clone())
    }

    fn link_token(&self, item_id: Option<&str>) -> goldman::Result<String> {
        self.note(format!("link_token {item_id:?}"))?;
        Ok("link-token".to_owned())
    }

    fn link_exchange(&self, token: &str, _: &Value, _: &[String]) -> goldman::Result<LinkResult> {
        self.note(format!("exchange {token}"))?;
        unimplemented!("no CLI command exchanges yet")
    }

    fn set_webhooks(&self, item_ids: Option<&[String]>) -> goldman::Result<WebhookOutcome> {
        self.note(format!("webhooks {item_ids:?}"))?;
        Ok(self.webhooks.lock().unwrap().clone())
    }

    fn fire_webhook(&self, item_id: &str, code: &str) -> goldman::Result<String> {
        self.note(format!("fire {item_id} {code}"))?;
        Ok(format!(
            "Plaid fired TRANSACTIONS/{code} for First Platypus Bank ({item_id})"
        ))
    }

    fn recurring(&self, inflows: bool, include_ended: bool) -> goldman::Result<RecurringReport> {
        self.note(format!("recurring {inflows} {include_ended}"))?;
        Ok(self.recurring.lock().unwrap().clone())
    }

    fn doctor(&self) -> Vec<Check> {
        unimplemented!("the doctor tests run over Services")
    }

    fn link_items(&self) -> goldman::Result<LinkedItems> {
        unimplemented!("the link tests run over Services")
    }

    fn link_duplicates(&self, _: &Value) -> goldman::Result<Vec<LinkedView>> {
        unimplemented!("the link tests run over Services")
    }

    fn link_update_done(&self, _: &str) -> goldman::Result<Vec<String>> {
        unimplemented!("the link tests run over Services")
    }

    fn link_status(&self) -> goldman::Result<Vec<ItemState>> {
        unimplemented!("the link tests run over Services")
    }

    fn link_remove(&self, _: &str) -> goldman::Result<()> {
        unimplemented!("the link tests run over Services")
    }

    fn link_reset_login(&self, _: &str) -> goldman::Result<()> {
        unimplemented!("the link tests run over Services")
    }

    fn link_import(&self, _: &str, _: bool) -> goldman::Result<LinkImport> {
        unimplemented!("the link tests run over Services")
    }
}
