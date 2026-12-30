//! The read-only commands: they ask the server for records and print them as the
//! Python build did.

use std::fmt::Write as _;
use std::path::Path;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::Ctx;
use super::args::BudgetPeriod;
use super::conditions::describe;
use super::output::{or_dash, table};
use crate::client::Client;
use crate::config;
use crate::domain::{
    Account, Budget, BudgetStatus, Category, Item, Money, Rule, SentLogKey, SentStatus,
    Transaction, TransactionCategory, python_json_indented,
};
use crate::error::{Error, Result, quote};

/// `path` with `params` as a query string; a parameter that is `None` is left out.
pub(super) fn query(path: &str, params: &[(&str, Option<String>)]) -> String {
    let mut out = path.to_owned();
    let mut sep = '?';
    for (name, value) in params {
        let Some(value) = value else { continue };
        out.push(sep);
        sep = '&';
        out.push_str(name);
        out.push('=');
        for byte in value.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                out.push(char::from(byte));
            } else {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

fn flag(on: bool) -> Option<String> {
    on.then(|| "true".to_owned())
}

fn yes_no(on: bool) -> String {
    (if on { "yes" } else { "no" }).to_owned()
}

/// A fraction as a whole percent, rounding halves to even as Python's `round` does.
fn percent(fraction: f64) -> String {
    format!("{:.0}%", (fraction * 100.0).round_ties_even())
}

/// A cap as people read it: `ended` when the budget has none.
fn cap_text(cap: Option<Money>) -> String {
    cap.map_or_else(|| "ended".to_owned(), |c| c.to_string())
}

fn budget_json(name: &str, b: &Budget) -> Value {
    json!({
        "category": name,
        "period": b.period_kind.as_str(),
        "cap_cents": b.cap.map(|c| c.cents()),
        "effective_from": b.effective_from.to_string(),
        "thresholds": b.thresholds,
    })
}

fn print_json(ctx: &mut Ctx<'_, '_>, value: &Value) {
    ctx.print(&format!("{}\n", python_json_indented(value)));
}

// --- budget -------------------------------------------------------------------------

pub(super) fn category_list(ctx: &mut Ctx<'_, '_>, all: bool) -> Result<()> {
    let config = ctx.config()?;
    let found: Vec<Category> = ctx.with_client(&config, |_, c| {
        c.get(&query("/categories", &[("include_archived", flag(all))]))
    })?;
    let mut headers = vec!["CATEGORY", "COUNTS TOWARD SPEND"];
    if all {
        headers.push("ARCHIVED");
    }
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|c| {
            let mut row = vec![c.name.clone(), yes_no(c.counts_toward_spend)];
            if all {
                row.push(yes_no(c.archived_at.is_some()));
            }
            row
        })
        .collect();
    ctx.print(&table(&headers, &rows, &[]));
    Ok(())
}

#[derive(Deserialize)]
struct Current {
    category: Category,
    budget: Budget,
}

pub(super) fn budget_list(ctx: &mut Ctx<'_, '_>, as_json: bool) -> Result<()> {
    let config = ctx.config()?;
    let current: Vec<Current> = ctx.with_client(&config, |_, c| c.get("/budgets/current"))?;
    if as_json {
        let list: Vec<Value> = current
            .iter()
            .map(|c| budget_json(&c.category.name, &c.budget))
            .collect();
        print_json(ctx, &Value::Array(list));
    } else if current.is_empty() {
        ctx.print("No budgets set\n");
    } else {
        let rows: Vec<Vec<String>> = current
            .iter()
            .map(|c| {
                vec![
                    c.category.name.clone(),
                    cap_text(c.budget.cap),
                    c.budget.period_kind.to_string(),
                    c.budget.effective_from.to_string(),
                ]
            })
            .collect();
        ctx.print(&table(
            &["CATEGORY", "BUDGET", "PERIOD", "EFFECTIVE"],
            &rows,
            &[1],
        ));
    }
    Ok(())
}

pub(super) fn budget_history(ctx: &mut Ctx<'_, '_>, category: &str, as_json: bool) -> Result<()> {
    let config = ctx.config()?;
    let history: Vec<Budget> = ctx.with_client(&config, |_, c| {
        c.get(&query(
            "/budgets/history",
            &[("category", Some(category.to_owned()))],
        ))
    })?;
    let name = category.trim();
    if as_json {
        let list: Vec<Value> = history.iter().map(|b| budget_json(name, b)).collect();
        print_json(ctx, &Value::Array(list));
    } else if history.is_empty() {
        ctx.print(&format!("{name} has never had a budget\n"));
    } else {
        let rows: Vec<Vec<String>> = history
            .iter()
            .map(|b| {
                vec![
                    b.effective_from.to_string(),
                    cap_text(b.cap),
                    b.period_kind.to_string(),
                ]
            })
            .collect();
        ctx.print(&table(&["EFFECTIVE", "BUDGET", "PERIOD"], &rows, &[1]));
    }
    Ok(())
}

pub(super) fn budget_status(
    ctx: &mut Ctx<'_, '_>,
    period: BudgetPeriod,
    on: Option<Date>,
    as_json: bool,
) -> Result<()> {
    let config = ctx.config()?;
    let kind = period.kind();
    let statuses: Vec<BudgetStatus> = ctx.with_client(&config, |_, c| {
        c.get(&query(
            "/budgets",
            &[
                ("kind", Some(kind.to_string())),
                ("date", on.map(|d| d.to_string())),
            ],
        ))
    })?;
    if as_json {
        let list: Vec<Value> = statuses
            .iter()
            .map(|s| {
                json!({
                    "category": s.category.name,
                    "cap_cents": s.budget.cap.map(|c| c.cents()),
                    "spent_cents": s.spent.cents(),
                    "remaining_cents": s.remaining.cents(),
                    "fraction": s.fraction,
                })
            })
            .collect();
        print_json(ctx, &Value::Array(list));
    } else if statuses.is_empty() {
        ctx.print(&format!("No {kind}ly budgets in effect for that period\n"));
    } else {
        let rows: Vec<Vec<String>> = statuses
            .iter()
            .map(|s| {
                vec![
                    s.category.name.clone(),
                    cap_text(s.budget.cap),
                    s.spent.to_string(),
                    s.remaining.to_string(),
                    percent(s.fraction),
                ]
            })
            .collect();
        ctx.print(&table(
            &["CATEGORY", "BUDGET", "SPENT", "REMAINING", "USED"],
            &rows,
            &[1, 2, 3, 4],
        ));
    }
    Ok(())
}

// --- rules and transaction categories -------------------------------------------------

pub(super) fn rules_list(ctx: &mut Ctx<'_, '_>, all: bool) -> Result<()> {
    let config = ctx.config()?;
    let (names, rules) = ctx.with_client(&config, |_, c| {
        let categories: Vec<TransactionCategory> =
            c.get("/transaction-categories?include_archived=true")?;
        let rules: Vec<Rule> = c.get(&query("/rules", &[("include_disabled", flag(all))]))?;
        Ok((categories, rules))
    })?;
    if rules.is_empty() {
        ctx.print("No rules\n");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = rules
        .iter()
        .map(|r| {
            vec![
                r.id.to_string(),
                r.priority.to_string(),
                describe(&r.when),
                names
                    .iter()
                    .find(|c| c.id == r.transaction_category_id)
                    .map_or_else(|| r.transaction_category_id.to_string(), |c| c.name.clone()),
                yes_no(r.enabled),
            ]
        })
        .collect();
    ctx.print(&table(
        &["ID", "PRIORITY", "WHEN", "CATEGORY", "ON"],
        &rows,
        &[0, 1],
    ));
    Ok(())
}

#[derive(Deserialize)]
struct Verdict {
    depends_on: Vec<String>,
    outcomes: Vec<Outcome>,
}

#[derive(Deserialize)]
struct Outcome {
    rule: Option<Rule>,
    category: Option<TransactionCategory>,
}

pub(super) fn rules_test(
    ctx: &mut Ctx<'_, '_>,
    text: &str,
    amount: Option<Money>,
    account: Option<&str>,
    pfc: Option<&str>,
) -> Result<()> {
    let found: Verdict = ctx.call(|c| {
        c.post(
            "/rules/test",
            &json!({
                "text": text,
                "amount": amount.map(|m| m.decimal()),
                "account": account,
                "plaid_category": pfc,
            }),
        )
    })?;
    let line = |o: &Outcome, matches: &str| {
        o.rule.as_ref().map(|rule| {
            let target = o.category.as_ref().map_or_else(
                || rule.transaction_category_id.to_string(),
                |c| c.name.clone(),
            );
            format!(
                "Rule {}{matches}: {} -> {target}\n",
                rule.id,
                describe(&rule.when)
            )
        })
    };
    if let [only] = found.outcomes.as_slice() {
        let decided = line(only, " matches");
        ctx.print(&decided.unwrap_or_else(|| format!("No rule matches {}\n", quote(text))));
        return Ok(());
    }
    // A condition's field, and the option that gives it.
    let option = |field: &str| match field {
        "plaid_pfc" => "--pfc".to_owned(),
        other => format!("--{other}"),
    };
    let needed: Vec<String> = found.depends_on.iter().map(|f| option(f)).collect();
    ctx.print(&format!("Depends on {}:\n", needed.join(", ")));
    for outcome in &found.outcomes {
        let possible = line(outcome, "").unwrap_or_else(|| "No rule\n".to_owned());
        ctx.print(&format!("  {possible}"));
    }
    Ok(())
}

pub(super) fn txn_category_list(ctx: &mut Ctx<'_, '_>, all: bool) -> Result<()> {
    let config = ctx.config()?;
    let (budget, found) = ctx.with_client(&config, |_, c| {
        let budget: Vec<Category> = c.get("/categories?include_archived=true")?;
        let found: Vec<TransactionCategory> = c.get(&query(
            "/transaction-categories",
            &[("include_archived", flag(all))],
        ))?;
        Ok((budget, found))
    })?;
    if found.is_empty() {
        ctx.print("No transaction categories (run goldman budget init)\n");
        return Ok(());
    }
    let mut headers = vec!["TRANSACTION CATEGORY", "BUDGET CATEGORY", "DESCRIPTION"];
    if all {
        headers.push("ARCHIVED");
    }
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|t| {
            let owner = budget
                .iter()
                .find(|b| b.id == t.budget_category_id)
                .map_or("?", |b| b.name.as_str());
            let mut row = vec![
                t.name.clone(),
                owner.to_owned(),
                t.description.clone().unwrap_or_default(),
            ];
            if all {
                row.push(yes_no(t.archived_at.is_some()));
            }
            row
        })
        .collect();
    ctx.print(&table(&headers, &rows, &[]));
    Ok(())
}

// --- alerts ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct AlertEntry {
    key: SentLogKey,
    status: SentStatus,
    claimed_at: Timestamp,
    category_name: Option<String>,
    subject: Option<String>,
}

pub(super) fn alerts_list(ctx: &mut Ctx<'_, '_>, since: Option<Date>) -> Result<()> {
    let config = ctx.config()?;
    let zone = config.zone()?;
    let entries: Vec<AlertEntry> = ctx.with_client(&config, |_, c| {
        c.get(&query(
            "/alerts",
            &[("since", since.map(|d| d.to_string()))],
        ))
    })?;
    if entries.is_empty() {
        ctx.print("No alerts\n");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = entries
        .iter()
        .map(|e| {
            vec![
                zone.to_datetime(e.claimed_at)
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string(),
                e.status.to_string(),
                e.key.kind.clone(),
                e.category_name.clone().unwrap_or_default(),
                e.key.threshold.map(percent).unwrap_or_default(),
                e.key
                    .period_start
                    .map(|d| d.to_string())
                    .unwrap_or_default(),
                e.subject.clone().unwrap_or_default(),
            ]
        })
        .collect();
    ctx.print(&table(
        &[
            "WHEN",
            "STATUS",
            "KIND",
            "CATEGORY",
            "THRESHOLD",
            "PERIOD",
            "TRANSACTION",
        ],
        &rows,
        &[],
    ));
    Ok(())
}

// --- transactions and review ------------------------------------------------------------

#[derive(Deserialize)]
struct TransactionRow {
    transaction: Transaction,
    account_name: String,
    category: Option<TransactionCategory>,
}

/// The account `text` names: an id, else a name ignoring case.
fn find_account<'a>(accounts: &'a [Account], text: &str) -> Result<&'a Account> {
    let by_id: Vec<&Account> = accounts.iter().filter(|a| a.account_id == text).collect();
    let matches = if by_id.is_empty() {
        let wanted = text.to_lowercase();
        accounts
            .iter()
            .filter(|a| a.name.to_lowercase() == wanted)
            .collect()
    } else {
        by_id
    };
    match matches.as_slice() {
        [] => Err(Error::Invalid(format!("No account named {}", quote(text)))),
        [one] => Ok(one),
        many => Err(Error::Invalid(format!(
            "{} accounts are named {}; use an id: {}",
            many.len(),
            quote(text),
            many.iter()
                .map(|a| a.account_id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

pub(super) fn transactions(
    ctx: &mut Ctx<'_, '_>,
    since: Option<Date>,
    account: Option<&str>,
    limit: usize,
) -> Result<()> {
    let config = ctx.config()?;
    let found: Vec<TransactionRow> = ctx.with_client(&config, |_, c| {
        let account_id = match account {
            None => None,
            Some(text) => {
                let accounts: Vec<Account> = c.get("/accounts?include_retired=true")?;
                Some(find_account(&accounts, text)?.account_id.clone())
            }
        };
        c.get(&query(
            "/transactions",
            &[
                ("since", since.map(|d| d.to_string())),
                ("account_id", account_id),
                ("limit", Some(limit.to_string())),
                ("hide_superseded", Some("true".to_owned())),
            ],
        ))
    })?;
    if found.is_empty() {
        ctx.print("No transactions\n");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|r| {
            let t = &r.transaction;
            vec![
                t.period_date().to_string(),
                r.account_name.clone(),
                t.amount.to_string(),
                t.merchant_or_name().to_owned(),
                r.category
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_default(),
                if t.pending { "yes" } else { "" }.to_owned(),
            ]
        })
        .collect();
    ctx.print(&table(
        &[
            "DATE",
            "ACCOUNT",
            "AMOUNT",
            "DESCRIPTION",
            "CATEGORY",
            "PENDING",
        ],
        &rows,
        &[2],
    ));
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct ReviewRow {
    pub(super) transaction: Transaction,
    pub(super) account_name: String,
}

pub(super) fn review_list(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let queue: Vec<ReviewRow> = ctx.with_client(&config, |_, c| c.get("/review"))?;
    if queue.is_empty() {
        ctx.print("Nothing to review\n");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = queue
        .iter()
        .map(|q| {
            let t = &q.transaction;
            vec![
                t.period_date().to_string(),
                q.account_name.clone(),
                t.amount.to_string(),
                t.merchant_or_name().to_owned(),
                t.transaction_id.clone(),
            ]
        })
        .collect();
    ctx.print(&table(
        &["DATE", "ACCOUNT", "AMOUNT", "DESCRIPTION", "ID"],
        &rows,
        &[2],
    ));
    Ok(())
}

// --- report ---------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Preview {
    html: String,
}

/// `report KIND --dry-run`: the HTML the email would carry, on stdout or in `out`.
pub(super) fn report_preview(
    ctx: &mut Ctx<'_, '_>,
    kind: crate::domain::PeriodKind,
    day: Option<Date>,
    out: Option<&Path>,
) -> Result<()> {
    let config = ctx.config()?;
    let preview: Preview = ctx.with_client(&config, |_, c: &Client| {
        c.get(&query(
            "/reports/preview",
            &[
                ("kind", Some(kind.to_string())),
                ("date", day.map(|d| d.to_string())),
            ],
        ))
    })?;
    match out {
        None => ctx.print(&preview.html),
        Some(path) => {
            ctx.system
                .fs
                .write_private(path, preview.html.as_bytes())
                .map_err(|e| Error::Client(format!("Cannot write {}: {e}", path.display())))?;
            let _ = writeln!(ctx.console.stderr, "Wrote {}", path.display());
        }
    }
    Ok(())
}

// --- recurring --------------------------------------------------------------------------------

#[derive(Deserialize)]
struct RecurringAnswer {
    streams: Vec<RecurringStream>,
    monthly_total: String,
    errors: Vec<String>,
}

#[derive(Deserialize)]
struct RecurringStream {
    name: String,
    account: String,
    frequency: String,
    average_amount: String,
    monthly_amount: Option<String>,
    last_amount: String,
    first_date: Date,
    last_date: Date,
    next_date: Option<Date>,
    active: bool,
    status: String,
}

fn every(frequency: &str) -> &'static str {
    match frequency {
        "WEEKLY" => "weekly",
        "BIWEEKLY" => "every 2 weeks",
        "SEMI_MONTHLY" => "twice a month",
        "MONTHLY" => "monthly",
        "ANNUALLY" => "yearly",
        _ => "unknown",
    }
}

/// An amount the server wrote as plain decimal text, as people read money.
fn people(decimal: &str) -> Result<String> {
    Ok(Money::parse(decimal)?.to_string())
}

pub(super) fn recurring(
    ctx: &mut Ctx<'_, '_>,
    inflows: bool,
    include_ended: bool,
    as_json: bool,
) -> Result<()> {
    let config = ctx.config()?;
    let found: RecurringAnswer = ctx.with_client(&config, |_, c| {
        c.get(&query(
            "/recurring",
            &[("inflows", flag(inflows)), ("all", flag(include_ended))],
        ))
    })?;
    if as_json {
        let list: Vec<Value> = found
            .streams
            .iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "account": s.account,
                    "frequency": s.frequency,
                    "average_amount": s.average_amount,
                    "monthly_amount": s.monthly_amount,
                    "last_amount": s.last_amount,
                    "first_date": s.first_date.to_string(),
                    "last_date": s.last_date.to_string(),
                    "next_date": s.next_date.map(|d| d.to_string()),
                    "active": s.active,
                    "status": s.status,
                })
            })
            .collect();
        print_json(ctx, &Value::Array(list));
    } else if found.streams.is_empty() {
        ctx.print(if inflows {
            "No repeating deposits\n"
        } else {
            "No repeating charges\n"
        });
    } else {
        let mut rows = Vec::new();
        for s in &found.streams {
            rows.push(vec![
                s.name.clone(),
                s.account.clone(),
                every(&s.frequency).to_owned(),
                people(&s.average_amount)?,
                s.monthly_amount
                    .as_deref()
                    .map(people)
                    .transpose()?
                    .unwrap_or_default(),
                s.last_date.to_string(),
                s.next_date.map(|d| d.to_string()).unwrap_or_default(),
            ]);
        }
        let mut text = table(
            &[
                "NAME",
                "ACCOUNT",
                "EVERY",
                "AMOUNT",
                "PER MONTH",
                "LAST",
                "NEXT",
            ],
            &rows,
            &[3, 4],
        );
        let label = if inflows { "deposits" } else { "charges" };
        let _ = write!(
            text,
            "\n{} {label}, about {} a month\n",
            found.streams.len(),
            found.monthly_total
        );
        ctx.print(&text);
    }
    for error in &found.errors {
        let _ = writeln!(ctx.console.stderr, "error: {error}");
    }
    // Every Item that failed was reported above; the exit status says so.
    ctx.failed = !found.errors.is_empty();
    Ok(())
}

#[derive(serde::Deserialize)]
struct ConfigAnswer {
    text: String,
}

/// `config show`: the local file as the Python build printed it, or, once connected,
/// the server's configuration and then this client's.
pub(super) fn config_show(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let Some(url) = config.client.url.clone() else {
        let text = config.render(ctx.env);
        ctx.print(&text);
        return Ok(());
    };
    let server: ConfigAnswer = ctx.with_client(&config, |_, client| client.get("/config"))?;
    let token_found = ctx.token(&config)?.is_some();
    let text = format!(
        "# Server: {url}\n{}{}",
        server.text,
        config::client::render(&config, token_found)
    );
    ctx.print(&text);
    Ok(())
}

/// `accounts`: every stored account, with its Item's institution.
pub(super) fn accounts(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let (items, found) = ctx.with_client(&config, |_, client| {
        let items: Vec<Item> = client.get("/items")?;
        let accounts: Vec<Account> = client.get("/accounts")?;
        Ok((items, accounts))
    })?;
    if found.is_empty() {
        ctx.print("No accounts. Run goldman sync.\n");
        return Ok(());
    }
    let institution = |item_id: &str| {
        or_dash(
            items
                .iter()
                .find(|i| i.item_id == item_id)
                .and_then(|i| i.institution_name.as_deref()),
        )
    };
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|a| {
            vec![
                a.account_id.clone(),
                institution(&a.item_id),
                a.name.clone(),
                or_dash(a.mask.as_deref()),
                a.subtype
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| a.kind.clone()),
                a.item_id.clone(),
            ]
        })
        .collect();
    let text = table(
        &["ACCOUNT ID", "INSTITUTION", "NAME", "MASK", "TYPE", "ITEM"],
        &rows,
        &[],
    );
    ctx.print(&text);
    Ok(())
}
