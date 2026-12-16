//! `review --interactive`: walk the transactions that have no transaction category,
//! oldest first, picking one for each and offering a rule.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::json;

use super::Ctx;
use super::read::{ReviewRow, review_list};
use super::write::segment;
use crate::client::Client;
use crate::domain::classify::rule_for_correction;
use crate::domain::{MatchKind, Rule, Transaction, TransactionCategory};
use crate::error::{Error, Result, quote};
use crate::server::services::AlertReport;

/// `review`: walk the queue when asked to, or by default on a terminal; else list it.
pub(super) fn review(ctx: &mut Ctx<'_, '_>, interactive: bool, list: bool) -> Result<()> {
    if !(interactive || (!list && ctx.console.interactive)) {
        return review_list(ctx);
    }
    let config = ctx.config()?;
    ctx.with_client(&config, walk)
}

/// What the person answered for one transaction.
enum Choice<'a> {
    Pick(&'a TransactionCategory),
    Skip,
    Quit,
}

#[derive(Deserialize)]
struct Categorized {
    rule: Option<Rule>,
    also_classified: usize,
    alerts: Option<AlertReport>,
}

fn walk(ctx: &mut Ctx<'_, '_>, client: &Client) -> Result<()> {
    let queue: Vec<ReviewRow> = client.get("/review")?;
    let categories: Vec<TransactionCategory> = client.get("/transaction-categories")?;
    if queue.is_empty() {
        ctx.print("Nothing to review\n");
        return Ok(());
    }
    let mut text = "Categories:\n".to_owned();
    for (n, category) in categories.iter().enumerate() {
        let _ = writeln!(text, "  {:>2}  {}", n + 1, category.name);
    }
    ctx.print(&text);
    // What is still waiting: a rule added on the way may categorize later ones.
    let mut waiting: BTreeSet<String> = ids(&queue);
    let (mut done, mut skipped) = (0, 0);
    let mut alerts: Vec<AlertReport> = Vec::new();
    for (position, item) in queue.iter().enumerate() {
        let txn = &item.transaction;
        if !waiting.contains(&txn.transaction_id) {
            continue;
        }
        ctx.print(&format!(
            "\n{}\n",
            describe(item, position + 1, queue.len())
        ));
        let category = match choose(ctx, &categories) {
            Choice::Quit => break,
            Choice::Skip => {
                skipped += 1;
                continue;
            }
            Choice::Pick(category) => category,
        };
        let rule = offer_rule(ctx, txn, category);
        let rest: Vec<&str> = queue[position + 1..]
            .iter()
            .map(|q| q.transaction.transaction_id.as_str())
            .collect();
        let answer = categorize(ctx, client, txn, category, rule.as_ref(), &rest)?;
        done += 1;
        if let Some(added) = &answer.rule {
            ctx.print(&format!(
                "Added rule {}; it categorized {} more\n",
                added.id, answer.also_classified
            ));
            waiting = ids(&client.get::<Vec<ReviewRow>>("/review")?);
        }
        alerts.extend(answer.alerts);
    }
    ctx.print(&format!(
        "\nReviewed: {done} categorized, {skipped} skipped\n"
    ));
    if let Some(report) = merged(alerts) {
        ctx.print_alerts(&report, true);
    }
    Ok(())
}

fn ids(queue: &[ReviewRow]) -> BTreeSet<String> {
    queue
        .iter()
        .map(|q| q.transaction.transaction_id.clone())
        .collect()
}

/// `[3/12] 2026-11-02  Checking  -$12.00  Coffee (pending)`.
fn describe(item: &ReviewRow, position: usize, total: usize) -> String {
    let t = &item.transaction;
    format!(
        "[{position}/{total}] {}  {}  {}  {}{}",
        t.period_date(),
        item.account_name,
        t.amount,
        t.merchant_or_name(),
        if t.pending { " (pending)" } else { "" }
    )
}

/// Asks `question` and answers the line typed, trimmed; `None` at the end of input.
fn ask(ctx: &mut Ctx<'_, '_>, question: &str) -> Option<String> {
    ctx.print(&format!("{question}: "));
    let _ = ctx.console.stdout.flush();
    let mut line = String::new();
    match ctx.console.stdin.read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_owned()),
    }
}

/// Asks until the answer is a category's number, `s`, or `q`.
fn choose<'a>(ctx: &mut Ctx<'_, '_>, categories: &'a [TransactionCategory]) -> Choice<'a> {
    loop {
        let Some(answer) = ask(ctx, "Category (number, s = skip, q = quit)") else {
            return Choice::Quit;
        };
        match answer.to_lowercase().as_str() {
            "s" => return Choice::Skip,
            "q" => return Choice::Quit,
            _ => {}
        }
        let picked = answer.parse::<usize>().ok().filter(|n| {
            answer.bytes().all(|b| b.is_ascii_digit()) && (1..=categories.len()).contains(n)
        });
        if let Some(n) = picked {
            return Choice::Pick(&categories[n - 1]);
        }
        ctx.print(&format!(
            "Enter a number from 1 to {}, s, or q.\n",
            categories.len()
        ));
    }
}

/// Asks whether to make a rule from the pick; the rule to add, if any.
fn offer_rule(
    ctx: &mut Ctx<'_, '_>,
    txn: &Transaction,
    category: &TransactionCategory,
) -> Option<Rule> {
    let proposed = rule_for_correction(txn, category.id);
    let question = format!(
        "Create a rule? {} = {} -> {} [y/N/e(dit)]",
        proposed.field,
        quote(&proposed.pattern),
        category.name
    );
    match ask(ctx, &question)?.to_lowercase().as_str() {
        "y" | "yes" => Some(proposed),
        "e" | "edit" => {
            let pattern = ask(ctx, &format!("Pattern [{}]", proposed.pattern))?;
            let kind = ask(ctx, "Match (exact/contains/regex) [exact]")?.to_lowercase();
            let pattern = if pattern.is_empty() {
                proposed.pattern.clone()
            } else {
                pattern
            };
            let kind = if kind.is_empty() {
                "exact".to_owned()
            } else {
                kind
            };
            if let Ok(match_kind) = kind.parse::<MatchKind>() {
                Some(Rule {
                    pattern,
                    match_kind,
                    ..proposed
                })
            } else {
                ctx.print(&format!(
                    "{} is not exact, contains, or regex; no rule made.\n",
                    quote(&kind)
                ));
                None
            }
        }
        _ => None,
    }
}

/// Records the pick, with the rule if there is one. A rule the server refuses is
/// reported and left out; the pick still stands.
fn categorize(
    ctx: &mut Ctx<'_, '_>,
    client: &Client,
    txn: &Transaction,
    category: &TransactionCategory,
    rule: Option<&Rule>,
    rest: &[&str],
) -> Result<Categorized> {
    let path = format!("/transactions/{}/category", segment(&txn.transaction_id));
    let body = |rule: Option<&Rule>| {
        json!({
            "category_id": category.id,
            "rule": rule.map(|r| json!({
                "field": r.field,
                "match_kind": r.match_kind,
                "pattern": r.pattern,
            })),
            "classify": rest,
        })
    };
    match client.put(&path, &body(rule)) {
        Err(Error::Api {
            status: 422,
            message,
            ..
        }) if rule.is_some() => {
            ctx.print(&format!("Rule not added: {message}\n"));
            client.put(&path, &body(None))
        }
        answer => answer,
    }
}

/// The alerts the picks sent, as one report: every subject, and the last word on
/// what is still due.
fn merged(reports: Vec<AlertReport>) -> Option<AlertReport> {
    let last = reports.last()?.clone();
    Some(AlertReport {
        subjects: reports.into_iter().flat_map(|r| r.subjects).collect(),
        ..last
    })
}
