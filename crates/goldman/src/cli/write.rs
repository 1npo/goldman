//! The commands that change something: they ask the server to make the change and
//! print what the Python build printed.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Cursor;
use std::path::Path;

use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::Ctx;
use super::args::{BudgetPeriod, MethodArg, RedoSourceArg};
use super::conditions::{describe, text_op};
use super::read::query;
use crate::client::Client;
use crate::domain::classify::RedoPreview;
use crate::domain::{
    Budget, Category, Conditions, Money, Rule, SimpleConditions, TransactionCategory,
};
use crate::error::{Error, Result, quote};
use crate::server::schedule::ReportKind;
use crate::server::services::{
    AlertReport, Reclassified, ReportOutcome, ReportSent, SyncReport, WebhookOutcome,
};
use crate::server::{BackedUp, Migrated};
use crate::services::amazon::read_export_from;

/// `count noun`, with an `s` unless the count is one.
fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("{count} {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// `text` made safe to use as one path segment.
pub(super) fn segment(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

impl Ctx<'_, '_> {
    pub(super) fn eprint(&mut self, text: &str) {
        let _ = self.console.stderr.write_all(text.as_bytes());
    }

    /// Runs `work` against the server this machine is connected to.
    pub(super) fn call<T>(&mut self, work: impl FnOnce(&Client) -> Result<T>) -> Result<T> {
        let config = self.config()?;
        self.with_client(&config, |_, client| work(client))
    }

    /// Prints what checking alerts did, as the Python build's `check_alerts` did.
    /// `quiet` leaves out "No new alerts". False when something due was not sent.
    pub(super) fn print_alerts(&mut self, report: &AlertReport, quiet: bool) -> bool {
        let list = |subjects: &[String]| -> String {
            subjects.iter().fold(String::new(), |mut out, s| {
                let _ = writeln!(out, "  {s}");
                out
            })
        };
        if let Some(why) = &report.not_configured {
            self.eprint(&format!(
                "warning: {} not sent: {why}\n",
                plural(report.not_sent, "alert")
            ));
            return false;
        }
        if report.subjects.is_empty() && report.error.is_none() {
            if !quiet {
                self.print("No new alerts\n");
            }
            return true;
        }
        if !report.subjects.is_empty() {
            let verb = if report.dry_run { "Would send" } else { "Sent" };
            self.print(&format!(
                "{verb} {}:\n{}",
                plural(report.subjects.len(), "alert"),
                list(&report.subjects)
            ));
        }
        if let Some(error) = &report.error {
            self.eprint(&format!(
                "error: {} not sent: {error}; the next sync or goldman alerts check retries\n",
                plural(report.not_sent, "alert")
            ));
            return false;
        }
        true
    }

    /// Asks a yes/no question on the terminal; no unless the answer starts with y.
    pub(super) fn confirm(&mut self, question: &str) -> bool {
        self.print(&format!("{question} [y/N]: "));
        let _ = self.console.stdout.flush();
        let mut answer = String::new();
        if self.console.stdin.read_line(&mut answer).is_err() {
            return false;
        }
        matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
    }
}

// --- budget categories and budgets ---------------------------------------------------

pub(super) fn budget_init(ctx: &mut Ctx<'_, '_>, with_txn_categories: bool) -> Result<()> {
    let created: Vec<Category> = ctx.call(|c| {
        c.post(
            "/categories/init",
            &json!({"with_transaction_categories": with_txn_categories}),
        )
    })?;
    ctx.print(&match created.len() {
        0 => "Categories already exist\n".to_owned(),
        1 => "Created 1 category\n".to_owned(),
        n => format!("Created {n} categories\n"),
    });
    Ok(())
}

pub(super) fn category_add(
    ctx: &mut Ctx<'_, '_>,
    name: &str,
    no_spend: bool,
    with_txn_category: bool,
) -> Result<()> {
    let _: Value = ctx.call(|c| {
        c.post(
            "/categories",
            &json!({
                "name": name,
                "counts_toward_spend": !no_spend,
                "with_transaction_category": with_txn_category,
            }),
        )
    })?;
    ctx.print(&format!("Added category {}\n", name.trim()));
    Ok(())
}

pub(super) fn category_rename(ctx: &mut Ctx<'_, '_>, old: &str, new: &str) -> Result<()> {
    let _: Value = ctx.call(|c| c.post("/categories/rename", &json!({"old": old, "new": new})))?;
    ctx.print(&format!("Renamed {} to {}\n", old.trim(), new.trim()));
    Ok(())
}

pub(super) fn category_archive(ctx: &mut Ctx<'_, '_>, name: &str, force: bool) -> Result<()> {
    let _: Value = ctx.call(|c| {
        c.post(
            "/categories/archive",
            &json!({"name": name, "force": force}),
        )
    })?;
    ctx.print(&format!("Archived {}\n", name.trim()));
    Ok(())
}

pub(super) fn category_restore(ctx: &mut Ctx<'_, '_>, name: &str) -> Result<()> {
    let restored: Category = ctx.call(|c| c.post("/categories/restore", &json!({"name": name})))?;
    ctx.print(&format!("Restored {}\n", restored.name));
    Ok(())
}

pub(super) fn category_contribution(
    ctx: &mut Ctx<'_, '_>,
    name: &str,
    contribution: bool,
) -> Result<()> {
    let category: Category = ctx.call(|c| {
        c.post(
            "/categories/contribution",
            &json!({"name": name, "contribution": contribution}),
        )
    })?;
    ctx.print(&format!(
        "The {} budget is a {}\n",
        category.name,
        if contribution {
            "target to reach"
        } else {
            "limit"
        }
    ));
    Ok(())
}

/// When a new budget starts: the next period (the default), now, or a day.
pub(super) enum Starting {
    Next,
    Now,
    On(Date),
}

pub(super) struct NewBudget<'a> {
    pub category: &'a str,
    pub cap: Money,
    pub period: BudgetPeriod,
    pub starting: Starting,
    pub thresholds: Option<Vec<f64>>,
}

pub(super) fn budget_set(ctx: &mut Ctx<'_, '_>, new: &NewBudget<'_>) -> Result<()> {
    let kind = new.period.kind();
    let effective = match new.starting {
        Starting::Next => Value::Null,
        Starting::Now => json!("now"),
        Starting::On(day) => json!(day.to_string()),
    };
    let budget: Budget = ctx.call(|c| {
        c.put(
            "/budgets",
            &json!({
                "category": new.category,
                "kind": kind,
                "cap": new.cap.decimal(),
                "effective": effective,
                "thresholds": new.thresholds,
            }),
        )
    })?;
    ctx.print(&format!(
        "{}: {} per {kind}, from {}\n",
        new.category.trim(),
        new.cap,
        budget.effective_from
    ));
    Ok(())
}

pub(super) fn budget_end(
    ctx: &mut Ctx<'_, '_>,
    category: &str,
    effective: Option<Date>,
) -> Result<()> {
    let budget: Budget = ctx.call(|c| {
        c.post(
            "/budgets/end",
            &json!({"category": category, "effective": effective.map(|d| d.to_string())}),
        )
    })?;
    ctx.print(&format!(
        "{}: budget ends {}\n",
        category.trim(),
        budget.effective_from
    ));
    Ok(())
}

// --- transaction categories ------------------------------------------------------------

pub(super) fn txn_category_add(
    ctx: &mut Ctx<'_, '_>,
    name: &str,
    budget: &str,
    description: Option<&str>,
) -> Result<()> {
    let _: Value = ctx.call(|c| {
        c.post(
            "/transaction-categories",
            &json!({"name": name, "budget_category": budget, "hint": description}),
        )
    })?;
    ctx.print(&format!(
        "Added transaction category {} under {}\n",
        name.trim(),
        budget.trim()
    ));
    Ok(())
}

pub(super) fn txn_category_rename(ctx: &mut Ctx<'_, '_>, old: &str, new: &str) -> Result<()> {
    let _: Value = ctx.call(|c| {
        c.post(
            "/transaction-categories/rename",
            &json!({"old": old, "new": new}),
        )
    })?;
    ctx.print(&format!("Renamed {} to {}\n", old.trim(), new.trim()));
    Ok(())
}

#[derive(Deserialize)]
struct Assigned {
    alerts: Option<AlertReport>,
}

pub(super) fn txn_category_assign(ctx: &mut Ctx<'_, '_>, name: &str, budget: &str) -> Result<()> {
    let assigned: Assigned = ctx.call(|c| {
        c.post(
            "/transaction-categories/assign",
            &json!({"name": name, "budget_category": budget}),
        )
    })?;
    if let Some(alerts) = &assigned.alerts {
        ctx.print_alerts(alerts, true);
    }
    ctx.print(&format!(
        "{} now counts toward {}\n",
        name.trim(),
        budget.trim()
    ));
    Ok(())
}

pub(super) fn txn_category_describe(
    ctx: &mut Ctx<'_, '_>,
    name: &str,
    description: &str,
) -> Result<()> {
    let _: Value = ctx.call(|c| {
        c.post(
            "/transaction-categories/describe",
            &json!({"name": name, "hint": description}),
        )
    })?;
    ctx.print(&format!("Updated {}\n", name.trim()));
    Ok(())
}

pub(super) fn txn_category_archive(ctx: &mut Ctx<'_, '_>, name: &str) -> Result<()> {
    let _: Value =
        ctx.call(|c| c.post("/transaction-categories/archive", &json!({"name": name})))?;
    ctx.print(&format!("Archived {}\n", name.trim()));
    Ok(())
}

pub(super) fn txn_category_restore(ctx: &mut Ctx<'_, '_>, name: &str) -> Result<()> {
    let restored: TransactionCategory =
        ctx.call(|c| c.post("/transaction-categories/restore", &json!({"name": name})))?;
    ctx.print(&format!("Restored {}\n", restored.name));
    Ok(())
}

// --- rules, categorize, and reclassify -----------------------------------------------------

#[derive(Deserialize)]
struct Seeded {
    created: Vec<Rule>,
    missing: Vec<String>,
}

pub(super) fn rules_init(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let seeded: Seeded = ctx.call(|c| c.post("/rules/init", &json!({})))?;
    if seeded.created.is_empty() {
        ctx.print("Rules from Plaid categories already exist\n");
    } else {
        ctx.print(&format!(
            "Created {} rules from Plaid categories\n",
            seeded.created.len()
        ));
    }
    if !seeded.missing.is_empty() {
        ctx.print(&format!(
            "Skipped transaction categories that do not exist: {} (run goldman budget init)\n",
            seeded.missing.join(", ")
        ));
    }
    Ok(())
}

pub(super) fn rules_add(
    ctx: &mut Ctx<'_, '_>,
    when: &Conditions,
    category: &str,
    priority: i64,
) -> Result<()> {
    let (rule, categories) = ctx.call(|c| {
        let rule: Rule = c.post(
            "/rules",
            &json!({"when": when, "category": category, "priority": priority}),
        )?;
        let categories: Vec<TransactionCategory> = c.get("/transaction-categories")?;
        Ok((rule, categories))
    })?;
    let target = categories
        .iter()
        .find(|t| t.id == rule.transaction_category_id)
        .map_or_else(|| category.trim().to_owned(), |t| t.name.clone());
    ctx.print(&format!(
        "Added rule {}: {} -> {target}\n",
        rule.id,
        describe(&rule.when)
    ));
    Ok(())
}

pub(super) fn rules_enable(ctx: &mut Ctx<'_, '_>, id: i64, enabled: bool) -> Result<()> {
    let action = if enabled { "enable" } else { "disable" };
    let _: Value = ctx.call(|c| c.post(&format!("/rules/{id}/{action}"), &json!({})))?;
    ctx.print(&format!("Rule {id} {action}d\n"));
    Ok(())
}

/// A spend bound as `goldman rules edit` changes it.
#[derive(Clone, Copy)]
pub(super) enum BoundEdit {
    Keep,
    Set(Money),
    Clear,
}

impl BoundEdit {
    fn apply(self, was: Option<Money>) -> Option<Money> {
        match self {
            Self::Keep => was,
            Self::Set(m) => Some(m),
            Self::Clear => None,
        }
    }
}

/// What `goldman rules edit` changes; `None` keeps the rule's setting.
pub(super) struct RuleEdit<'a> {
    /// Replaces every condition. Then the ones below up to `pattern`, `min` and `max`
    /// are not given.
    pub when: Option<Conditions>,
    pub field: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub pattern: Option<&'a str>,
    pub category: Option<&'a str>,
    pub priority: Option<i64>,
    pub min: BoundEdit,
    pub max: BoundEdit,
}

fn find_rule(c: &Client, id: i64) -> Result<Rule> {
    let rules: Vec<Rule> = c.get("/rules?include_disabled=true")?;
    rules
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| Error::NotFound(format!("No rule {id}")))
}

impl RuleEdit<'_> {
    /// `stored`'s conditions as this edits them.
    fn conditions(&self, stored: &Rule) -> Result<Conditions> {
        if let Some(when) = &self.when {
            return Ok(when.clone());
        }
        let keeps = |bound: BoundEdit| matches!(bound, BoundEdit::Keep);
        if self.field.is_none()
            && self.kind.is_none()
            && self.pattern.is_none()
            && keeps(self.min)
            && keeps(self.max)
        {
            return Ok(stored.when.clone());
        }
        let was = stored.when.simple().ok_or_else(|| {
            Error::Invalid(format!(
                "Rule {} is {}: change its conditions with --when, --and and --or",
                stored.id,
                describe(&stored.when)
            ))
        })?;
        Ok(SimpleConditions {
            field: self.field.map_or(Ok(was.field), str::parse)?,
            op: self
                .kind
                .map_or(Ok(was.op), text_op)
                .map_err(Error::Invalid)?,
            value: self.pattern.unwrap_or(was.value),
            min: self.min.apply(was.min),
            max: self.max.apply(was.max),
        }
        .into())
    }
}

pub(super) fn rules_edit(ctx: &mut Ctx<'_, '_>, id: i64, edit: &RuleEdit<'_>) -> Result<()> {
    let (rule, categories) = ctx.call(|c| {
        let stored = find_rule(c, id)?;
        let mut body = json!({
            "when": edit.conditions(&stored)?,
            "priority": edit.priority.unwrap_or(stored.priority),
        });
        match edit.category {
            Some(name) => body["category"] = json!(name),
            None => body["category_id"] = json!(stored.transaction_category_id),
        }
        let rule: Rule = c.put(&format!("/rules/{id}"), &body)?;
        let categories: Vec<TransactionCategory> = c.get("/transaction-categories")?;
        Ok((rule, categories))
    })?;
    let target = categories
        .iter()
        .find(|t| t.id == rule.transaction_category_id)
        .map_or_else(
            || rule.transaction_category_id.to_string(),
            |t| t.name.clone(),
        );
    ctx.print(&format!(
        "Changed rule {id}: {} -> {target}\n",
        describe(&rule.when)
    ));
    Ok(())
}

pub(super) fn rules_delete(ctx: &mut Ctx<'_, '_>, id: i64) -> Result<()> {
    let _: Value = ctx.call(|c| c.delete(&format!("/rules/{id}")))?;
    ctx.print(&format!(
        "Deleted rule {id}. Transactions it categorized keep their category.\n"
    ));
    Ok(())
}

#[derive(Deserialize)]
struct AppliedRule {
    changed: Vec<crate::domain::classify::Applied>,
    alerts: Option<AlertReport>,
}

pub(super) fn rules_apply(ctx: &mut Ctx<'_, '_>, id: i64) -> Result<()> {
    let (done, rule, categories) = ctx.call(|c| {
        let done: AppliedRule = c.post(&format!("/rules/{id}/apply"), &json!({}))?;
        let rule = find_rule(c, id)?;
        let categories: Vec<TransactionCategory> =
            c.get("/transaction-categories?include_archived=true")?;
        Ok((done, rule, categories))
    })?;
    if done.changed.is_empty() {
        ctx.print(&format!("Rule {id} moved nothing\n"));
        return Ok(());
    }
    let name = |id: i64| {
        categories
            .iter()
            .find(|t| t.id == id)
            .map_or_else(|| id.to_string(), |t| t.name.clone())
    };
    let mut out = format!(
        "Rule {id} moved {} to {}:\n",
        plural(done.changed.len(), "transaction"),
        name(rule.transaction_category_id)
    );
    for moved in &done.changed {
        let from = moved
            .from
            .map_or_else(|| "none before".to_owned(), |f| format!("was {}", name(f)));
        let _ = writeln!(out, "  {}  {}  ({from})", moved.date, moved.name);
    }
    if let Some(alerts) = &done.alerts {
        ctx.print_alerts(alerts, true);
    }
    ctx.print(&out);
    Ok(())
}

#[derive(Deserialize)]
struct Categorized {
    category: TransactionCategory,
    rule: Option<Rule>,
    alerts: Option<AlertReport>,
}

pub(super) fn categorize(
    ctx: &mut Ctx<'_, '_>,
    transaction_id: &str,
    category: &str,
    rule: bool,
) -> Result<()> {
    let done: Categorized = ctx.call(|c| {
        c.put(
            &format!("/transactions/{}/category", segment(transaction_id)),
            &json!({"category": category, "suggested_rule": rule}),
        )
    })?;
    let name = &done.category.name;
    ctx.print(&format!("{transaction_id} -> {name}\n"));
    if let Some((id, made)) = done
        .rule
        .as_ref()
        .and_then(|r| Some((r.id, r.when.simple()?)))
    {
        ctx.print(&format!(
            "Added rule {id}: {} {} -> {name}\n",
            made.field,
            quote(made.value)
        ));
    }
    if let Some(alerts) = &done.alerts {
        ctx.print_alerts(alerts, true);
    }
    Ok(())
}

#[derive(Deserialize)]
struct CategorizedMany {
    category: TransactionCategory,
    changed: Vec<Value>,
    skipped: Vec<String>,
    alerts: Option<AlertReport>,
}

pub(super) fn categorize_many(
    ctx: &mut Ctx<'_, '_>,
    transaction_ids: &[String],
    category: &str,
) -> Result<()> {
    let done: CategorizedMany = ctx.call(|c| {
        c.put(
            "/transactions/category",
            &json!({"ids": transaction_ids, "category": category}),
        )
    })?;
    let name = &done.category.name;
    let n = done.changed.len();
    let noun = if n == 1 {
        "transaction"
    } else {
        "transactions"
    };
    ctx.print(&format!("{n} {noun} -> {name}\n"));
    if !done.skipped.is_empty() {
        ctx.print(&format!("Already {name}: {}\n", done.skipped.join(", ")));
    }
    if let Some(alerts) = &done.alerts {
        ctx.print_alerts(alerts, true);
    }
    Ok(())
}

pub(super) fn reclassify(
    ctx: &mut Ctx<'_, '_>,
    (since, until): (Option<Date>, Option<Date>),
    method: MethodArg,
    source: Option<RedoSourceArg>,
    dry_run: bool,
) -> Result<()> {
    let source = source.map(|s| match s {
        RedoSourceArg::Rule => "rule",
        RedoSourceArg::Jev => "jev",
    });
    let method = match method {
        MethodArg::Both => "both",
        MethodArg::Model => "model",
        MethodArg::Rules => "rules",
    };
    let body = json!({
        "since": since.map(|d| d.to_string()),
        "until": until.map(|d| d.to_string()),
        "source": source,
        "method": method,
    });
    if dry_run {
        let p: RedoPreview = ctx.call(|c| c.post("/classify/preview", &body))?;
        ctx.print(&format!(
            "Would examine {}: {} moved by a rule, {} unchanged by a rule, {} to ask the decision model, \
             {} left alone\n",
            p.examined, p.rule_changes, p.rule_same, p.classifier, p.left
        ));
        if p.by_hand + p.inherited > 0 {
            ctx.print(&format!(
                "Would not change: {} chosen by hand, {} inherited\n",
                p.by_hand, p.inherited
            ));
        }
        return Ok(());
    }
    let done: Reclassified = ctx.call(|c| c.post("/classify", &body))?;
    ctx.print(&format!("{}\n", done.summary));
    if let Some(alerts) = &done.alerts {
        ctx.print_alerts(alerts, true);
    }
    Ok(())
}

// --- sync, alerts, mail, and reports ---------------------------------------------------------

pub(super) fn sync(ctx: &mut Ctx<'_, '_>, item: Option<&str>, refresh: bool) -> Result<()> {
    let report: SyncReport =
        ctx.call(|c| c.post("/sync", &json!({"item_id": item, "refresh": refresh})))?;
    if report.items.is_empty() && report.refresh_errors.is_empty() {
        ctx.print(&format!(
            "No linked Items for the {} environment; run goldman link to add one.\n",
            report.environment
        ));
        return Ok(());
    }
    for line in &report.refresh_errors {
        ctx.eprint(&format!("error: {line}\n"));
    }
    for line in &report.items {
        ctx.print(&format!("{line}\n"));
    }
    if let Some(summary) = &report.classified {
        ctx.print(&format!("{summary}\n"));
    }
    if let Some(error) = &report.error {
        return Err(Error::Client(error.clone()));
    }
    if let Some(alerts) = &report.alerts {
        ctx.print_alerts(alerts, true);
    }
    ctx.failed = !report.ok;
    Ok(())
}

pub(super) fn alerts_check(ctx: &mut Ctx<'_, '_>, dry_run: bool) -> Result<()> {
    let report: AlertReport =
        ctx.call(|c| c.post("/alerts/check", &json!({"dry_run": dry_run})))?;
    ctx.failed = !ctx.print_alerts(&report, false);
    Ok(())
}

#[derive(Deserialize)]
struct Delivered {
    to: Vec<String>,
}

pub(super) fn alerts_test(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let sent: Delivered = ctx.call(|c| c.post("/alerts/test", &json!({})))?;
    ctx.print(&format!("Sent a sample alert to {}\n", sent.to.join(", ")));
    Ok(())
}

pub(super) fn email_test(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let sent: Delivered = ctx.call(|c| c.post("/email/test", &json!({})))?;
    ctx.print(&format!("Sent a test email to {}\n", sent.to.join(", ")));
    Ok(())
}

#[derive(Deserialize)]
struct ReportPeriod {
    period: crate::domain::Period,
}

/// `report KIND`: sends the report once per period (`force`: again, after asking on a
/// terminal).
pub(super) fn report_send(
    ctx: &mut Ctx<'_, '_>,
    name: &str,
    period_kind: crate::domain::PeriodKind,
    period_of: Option<Date>,
    force: bool,
) -> Result<()> {
    let kind: ReportKind = serde_json::from_value(json!(name))
        .map_err(|_| Error::Invalid(format!("Unknown report \"{name}\"")))?;
    let config = ctx.config()?;
    let sent: Option<ReportSent> = ctx.with_client(&config, |ctx, c| {
        if force && ctx.console.interactive {
            let found: ReportPeriod = c.get(&query(
                "/reports",
                &[
                    ("kind", Some(period_kind.to_string())),
                    ("date", period_of.map(|d| d.to_string())),
                ],
            ))?;
            let question = format!("Send the {name} report for {} again?", found.period.label());
            if !ctx.confirm(&question) {
                return Ok(None);
            }
        }
        c.post(
            "/reports/send",
            &json!({"kind": kind, "period_of": period_of.map(|d| d.to_string()), "force": force}),
        )
        .map(Some)
    })?;
    let Some(sent) = sent else {
        ctx.eprint("Aborted!\n");
        ctx.failed = true;
        return Ok(());
    };
    let mut label = name.to_owned();
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let period = &sent.period;
    ctx.print(&match sent.outcome {
        ReportOutcome::Sent => format!("Sent {name} report for {period}\n"),
        ReportOutcome::AlreadySent => {
            format!("{label} report for {period} already sent; skipping\n")
        }
        ReportOutcome::InProgress => {
            format!("{label} report for {period} is already being sent; skipping\n")
        }
    });
    Ok(())
}

// --- Items ----------------------------------------------------------------------------------

/// The webhook codes `items fire-webhook` takes.
const FIRE_CODES: [&str; 2] = ["SYNC_UPDATES_AVAILABLE", "DEFAULT_UPDATE"];

pub(super) fn set_webhooks(ctx: &mut Ctx<'_, '_>, items: &[String], all: bool) -> Result<()> {
    if items.is_empty() != all {
        return Err(Error::Invalid(
            "Give --item ID (one or more) or --all".to_owned(),
        ));
    }
    let ids = (!all).then_some(items);
    let outcome: WebhookOutcome =
        ctx.call(|c| c.post("/items/webhook", &json!({"item_ids": ids})))?;
    if outcome.items.is_empty() {
        ctx.print(&format!(
            "No {} Items are linked. Run goldman link.\n",
            outcome.environment
        ));
        return Ok(());
    }
    let mut updated = 0;
    for item in &outcome.items {
        if let Some(e) = &item.error {
            ctx.eprint(&format!("error: {}: {e}\n", item.name));
        } else {
            updated += 1;
            ctx.print(&format!("{}: webhook set\n", item.name));
        }
    }
    let noun = if updated == 1 { "Item" } else { "Items" };
    ctx.print(&format!(
        "Updated webhook for {updated} {noun} to {}\n",
        outcome.url
    ));
    ctx.failed = updated < outcome.items.len();
    Ok(())
}

#[derive(Deserialize)]
struct Fired {
    message: String,
}

pub(super) fn fire_webhook(ctx: &mut Ctx<'_, '_>, item_id: &str, code: &str) -> Result<()> {
    if !FIRE_CODES.contains(&code) {
        return Err(Error::Invalid(format!(
            "--code must be one of {}",
            FIRE_CODES.join(", ")
        )));
    }
    let fired: Fired = ctx.call(|c| {
        c.post(
            &format!("/items/{}/fire-webhook", segment(item_id)),
            &json!({"code": code}),
        )
    })?;
    ctx.print(&format!("{}\n", fired.message));
    Ok(())
}

// --- reconcile and import ----------------------------------------------------------------------

/// The parts of a reconcile run the CLI prints.
#[derive(Deserialize)]
struct Reconciled {
    linked: Vec<Linked>,
    ambiguous: Vec<Ambiguous>,
    unmatched_claims: Vec<Claim>,
    unmatched_charges: Vec<Charge>,
    dropped_stale: usize,
    stale_manual: Vec<String>,
}

#[derive(Deserialize)]
struct Claim {
    source: String,
    key: String,
    total: Money,
    on: Date,
}

#[derive(Deserialize)]
struct Linked {
    claim: Claim,
}

#[derive(Deserialize)]
struct Ambiguous {
    claim: Claim,
    candidate_ids: Vec<String>,
}

#[derive(Deserialize)]
struct Charge {
    transaction_id: String,
    amount: Money,
    on: Date,
    source: String,
}

const AMAZON: &str = "amazon";

/// What a reconcile run did: one summary line, then one for PayPal payments that
/// nothing funds.
fn describe_reconcile(r: &Reconciled) -> String {
    let dollars = |claims: &mut dyn Iterator<Item = &Claim>| {
        Money::usd(claims.map(|c| c.total.cents().abs()).sum())
    };
    let orders = r
        .unmatched_claims
        .iter()
        .filter(|c| c.source == AMAZON)
        .count();
    let amazon_charges = r
        .unmatched_charges
        .iter()
        .filter(|u| u.source == AMAZON)
        .count();
    let mut line = format!(
        "Reconciled: {} linked ({}), {} ambiguous, {} without a charge, {} without an order",
        plural(r.linked.len(), "purchase"),
        dollars(&mut r.linked.iter().map(|l| &l.claim)),
        r.ambiguous.len(),
        plural(orders, "order shipment"),
        plural(amazon_charges, "Amazon-looking charge"),
    );
    if r.dropped_stale > 0 {
        let _ = write!(line, "; {} stale links dropped", r.dropped_stale);
    }
    let paypal: Vec<&Claim> = r
        .unmatched_claims
        .iter()
        .filter(|c| c.source != AMAZON)
        .collect();
    if !paypal.is_empty() {
        let _ = write!(
            line,
            "\n{} ({}) have no charge on a card or bank account; they are the only record \
             of that spend and stay counted",
            plural(paypal.len(), "PayPal payment"),
            dollars(&mut paypal.iter().copied()),
        );
    }
    line.push('\n');
    line
}

/// The ambiguous and unmatched rows, for `--verbose`.
fn verbose_reconcile(r: &Reconciled) -> String {
    let mut out = String::new();
    for a in &r.ambiguous {
        let _ = writeln!(
            out,
            "ambiguous  {}  {}  {}  candidates: {}",
            a.claim.on,
            a.claim.total,
            a.claim.key,
            a.candidate_ids.join(", ")
        );
    }
    for c in r.unmatched_claims.iter().filter(|c| c.source == AMAZON) {
        let _ = writeln!(out, "no charge  {}  {}  {}", c.on, c.total, c.key);
    }
    for u in &r.unmatched_charges {
        let what = if u.source == AMAZON {
            "no order  "
        } else {
            "no PayPal "
        };
        let _ = writeln!(out, "{what} {}  {}  {}", u.on, u.amount, u.transaction_id);
    }
    for settlement in &r.stale_manual {
        let _ = writeln!(out, "manual link no longer adds up: {settlement}");
    }
    out
}

pub(super) fn reconcile(
    ctx: &mut Ctx<'_, '_>,
    dry_run: bool,
    since: Option<Date>,
    verbose: bool,
) -> Result<()> {
    let result: Reconciled = ctx.call(|c| {
        c.post(
            "/reconcile",
            &json!({"since": since.map(|d| d.to_string()), "dry_run": dry_run}),
        )
    })?;
    let mut text = describe_reconcile(&result);
    if verbose {
        text.push_str(&verbose_reconcile(&result));
    }
    if dry_run {
        text.push_str("Dry run: nothing was written.\n");
    }
    ctx.print(&text);
    Ok(())
}

pub(super) fn reconcile_link(ctx: &mut Ctx<'_, '_>, detail: &str, settlement: &str) -> Result<()> {
    let _: Value = ctx.call(|c| {
        c.put(
            &format!("/transactions/{}/link", segment(detail)),
            &json!({"settlement_id": settlement}),
        )
    })?;
    ctx.print(&format!("Linked {detail} to {settlement}\n"));
    Ok(())
}

#[derive(Deserialize)]
struct Removed {
    removed: usize,
}

pub(super) fn reconcile_unlink(ctx: &mut Ctx<'_, '_>, detail: &str) -> Result<()> {
    let done: Removed =
        ctx.call(|c| c.delete(&format!("/transactions/{}/link", segment(detail))))?;
    if done.removed == 0 {
        return Err(Error::Invalid(format!("{detail} has no link")));
    }
    ctx.print(&format!("Unlinked {detail}\n"));
    Ok(())
}

#[derive(Deserialize)]
struct Imported {
    rows_read: usize,
    skipped: BTreeMap<String, usize>,
    since: Option<Date>,
    applied: Applied,
    reconciled: Option<Reconciled>,
    waiting: Option<usize>,
}

#[derive(Deserialize)]
struct Applied {
    lines: Tally,
    refunds: Tally,
}

#[derive(Deserialize)]
struct Tally {
    added: usize,
    updated: usize,
    unchanged: usize,
}

pub(super) fn import_amazon(
    ctx: &mut Ctx<'_, '_>,
    export: &Path,
    since: Option<Date>,
    all: bool,
    dry_run: bool,
) -> Result<()> {
    if all && since.is_some() {
        return Err(Error::Invalid("Give --since or --all, not both".to_owned()));
    }
    let bytes = ctx
        .system
        .fs
        .read(export)
        .map_err(|e| Error::ExportFormat(format!("Cannot read {}: {e}", export.display())))?;
    let orders = read_export_from(Cursor::new(bytes), &export.display().to_string())?;
    let path = query(
        "/import/amazon",
        &[
            ("since", since.map(|d| d.to_string())),
            ("all", all.then(|| "true".to_owned())),
            ("dry_run", dry_run.then(|| "true".to_owned())),
        ],
    );
    let r: Imported = ctx.call(|c| c.post(&path, &orders))?;
    let mut text = format!("Read {} rows", r.rows_read);
    if let Some(day) = r.since {
        let _ = write!(text, " (importing orders from {day} on)");
    }
    let (lines, refunds) = (&r.applied.lines, &r.applied.refunds);
    let _ = write!(
        text,
        "\nOrder lines: {} added, {} updated, {} unchanged\n\
         Refunds: {} added, {} updated, {} unchanged\n",
        lines.added,
        lines.updated,
        lines.unchanged,
        refunds.added,
        refunds.updated,
        refunds.unchanged
    );
    if !r.skipped.is_empty() {
        let detail: Vec<String> = r
            .skipped
            .iter()
            .map(|(why, n)| format!("{n} {why}"))
            .collect();
        let _ = writeln!(
            text,
            "Skipped {}: {}",
            r.skipped.values().sum::<usize>(),
            detail.join(", ")
        );
    }
    if let Some(waiting) = r.waiting {
        let _ = writeln!(
            text,
            "{} waiting for classification",
            plural(waiting, "transaction")
        );
    }
    if let Some(reconciled) = &r.reconciled {
        text.push_str(&describe_reconcile(reconciled));
    }
    if dry_run {
        text.push_str("Dry run: nothing was written.\n");
    }
    ctx.print(&text);
    Ok(())
}

// --- the database --------------------------------------------------------------------------------

#[derive(Deserialize)]
struct MigrateAnswer {
    databases: Vec<Migrated>,
}

pub(super) fn db_migrate(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let answer: MigrateAnswer = ctx.call(|c| c.post("/db/migrate", &json!({})))?;
    for m in &answer.databases {
        let path = m.path.display();
        ctx.print(&if m.before == m.after {
            format!(
                "{path} is up to date (version {}, {})\n",
                m.after, m.environment
            )
        } else {
            format!(
                "Migrated {path} to version {} ({})\n",
                m.after, m.environment
            )
        });
    }
    Ok(())
}

#[derive(Deserialize)]
struct BackupAnswer {
    backups: Vec<BackedUp>,
}

/// `db backup`: the server copies its databases; with `download`, a copy of the
/// active one also comes to this machine.
pub(super) fn db_backup(
    ctx: &mut Ctx<'_, '_>,
    to: Option<&Path>,
    keep: u32,
    download: Option<&Path>,
) -> Result<()> {
    if let Some(file) = download {
        super::admin::check_download_target(ctx, file)?;
    }
    let config = ctx.config()?;
    ctx.with_client(&config, |ctx, client| {
        let answer: BackupAnswer = client.post("/db/backup", &json!({"to": to, "keep": keep}))?;
        for b in &answer.backups {
            let mut text = format!("Backed up {} to {}\n", b.path.display(), b.copy.display());
            for old in &b.deleted {
                let _ = writeln!(text, "Deleted old backup {}", old.display());
            }
            ctx.print(&text);
        }
        match download {
            Some(file) => super::admin::download(ctx, client, file),
            None => Ok(()),
        }
    })
}
