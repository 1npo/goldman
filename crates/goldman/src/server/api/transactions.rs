//! The transaction list, as the Transactions view needs it.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Params, Store, blocking};
use crate::domain::categories::budget_categories_by_transaction_category;
use crate::domain::reconcile::is_detail_account;
use crate::domain::refunds::refunded_purchases;
use crate::domain::{Account, Category, Classification, Transaction, TransactionCategory};
use crate::error::Result;
use crate::storage::{TransactionFilter, Tx};

const DEFAULT_LIMIT: usize = 500;

/// The most purchases listed for one charge; `covered_more` counts the rest.
const COVERED_LIMIT: usize = 20;

#[derive(Deserialize)]
pub(super) struct ListParams {
    /// Text in the merchant, the bank's description, or the name of a category the row
    /// shows (a charge with live details shows theirs), ignoring case.
    text: Option<String>,
    /// A budget category's id.
    category_id: Option<i64>,
    /// A transaction category's id.
    txn_category_id: Option<i64>,
    account_id: Option<String>,
    /// First day, inclusive.
    since: Option<Date>,
    /// Last day, inclusive.
    until: Option<Date>,
    /// Only transactions that still need a category.
    #[serde(default)]
    review_only: bool,
    /// Only transactions with a link (a detail of a charge, a charge with live details,
    /// a refund, or a refunded purchase), or only those without.
    linked: Option<bool>,
    /// Comma-separated transaction ids: show just these.
    only_ids: Option<String>,
    limit: Option<usize>,
    /// Leave out charges that live details pay for.
    #[serde(default)]
    hide_superseded: bool,
}

/// Transactions, newest first. A charge that live details pay for is listed with
/// `covers` > 0 (superseded): its details carry the spend.
pub(super) async fn list<D: Store>(
    State(state): State<AppState<D>>,
    Params(params): Params<ListParams>,
) -> Result<Json<Value>, ApiError> {
    let rows = blocking(move || rows(&state.db.begin()?, &params)).await?;
    Ok(Json(Value::Array(rows)))
}

/// The accounts and categories rows are described with.
struct Names {
    accounts: BTreeMap<String, Account>,
    categories: BTreeMap<i64, TransactionCategory>,
    budget_of: BTreeMap<i64, Category>,
}

impl Names {
    fn load(tx: &impl Tx) -> Result<Self> {
        Ok(Self {
            accounts: tx
                .accounts(None, true)?
                .into_iter()
                .map(|a| (a.account_id.clone(), a))
                .collect(),
            categories: tx
                .transaction_categories(true)?
                .into_iter()
                .map(|c| (c.id, c))
                .collect(),
            budget_of: budget_categories_by_transaction_category(tx)?,
        })
    }

    fn account<'a>(&'a self, txn: &'a Transaction) -> &'a str {
        self.accounts
            .get(&txn.account_id)
            .map_or(&txn.account_id, |a| &a.name)
    }

    /// The transaction category a classification names, and its budget category.
    fn of(
        &self,
        current: Option<&Classification>,
    ) -> (Option<&TransactionCategory>, Option<&Category>) {
        let category = current
            .and_then(|c| c.transaction_category_id)
            .and_then(|id| self.categories.get(&id));
        (category, category.and_then(|c| self.budget_of.get(&c.id)))
    }

    /// The other end of a link, in short.
    fn brief(&self, txn: &Transaction) -> Value {
        json!({
            "transaction_id": &txn.transaction_id,
            "name": &txn.name,
            "merchant_name": &txn.merchant_name,
            "amount": &txn.amount,
            "date": txn.date,
            "account_name": self.account(txn),
        })
    }
}

/// Refunds and purchases that are linked, both live, by each one's id.
#[derive(Default)]
struct Refunds {
    purchase_of: BTreeMap<String, Transaction>,
    refunds_of: BTreeMap<String, Vec<Transaction>>,
}

impl Refunds {
    fn load(tx: &impl Tx) -> Result<Self> {
        let mut all = Self::default();
        for (refund_id, purchase) in refunded_purchases(tx)? {
            let Some(refund) = tx
                .transaction(&refund_id)?
                .filter(|r| r.removed_at.is_none())
            else {
                continue;
            };
            all.refunds_of
                .entry(purchase.transaction_id.clone())
                .or_default()
                .push(refund);
            all.purchase_of.insert(refund_id, purchase);
        }
        for refunds in all.refunds_of.values_mut() {
            refunds.sort_by(|a, b| (a.date, &a.transaction_id).cmp(&(b.date, &b.transaction_id)));
        }
        Ok(all)
    }
}

fn rows(tx: &impl Tx, params: &ListParams) -> Result<Vec<Value>> {
    let names = Names::load(tx)?;
    let refunds = Refunds::load(tx)?;
    let found = tx.transactions(&TransactionFilter {
        since: params.since,
        until: params.until.and_then(|d| d.tomorrow().ok()),
        account_id: params.account_id.clone(),
        include_superseded: !params.hide_superseded,
        ..TransactionFilter::default()
    })?;
    let only: Option<Vec<&str>> = params.only_ids.as_deref().map(|s| s.split(',').collect());
    let needle = params.text.as_deref().unwrap_or("").trim().to_lowercase();
    let limit = params.limit.unwrap_or(DEFAULT_LIMIT);
    let mut rows = Vec::new();
    for txn in found {
        if only
            .as_ref()
            .is_some_and(|ids| !ids.contains(&txn.transaction_id.as_str()))
        {
            continue;
        }
        let details = live_details(tx, &txn.transaction_id)?;
        if params.review_only && !details.is_empty() {
            continue; // its details carry the spend
        }
        let link = tx.link_for_detail(&txn.transaction_id)?;
        let refund_of = refunds.purchase_of.get(&txn.transaction_id);
        let refunded_by = refunds.refunds_of.get(&txn.transaction_id);
        let is_linked =
            link.is_some() || !details.is_empty() || refund_of.is_some() || refunded_by.is_some();
        if params.linked.is_some_and(|wanted| wanted != is_linked) {
            continue;
        }
        let current = tx.current_classification(&txn.transaction_id)?;
        let (category, budget) = names.of(current.as_ref());
        if params.review_only && category.is_some() {
            continue;
        }
        if let Some(wanted) = params.category_id
            && budget.is_none_or(|b| b.id != wanted)
        {
            continue;
        }
        if let Some(wanted) = params.txn_category_id
            && category.is_none_or(|c| c.id != wanted)
        {
            continue;
        }
        let covered = details
            .iter()
            .map(|d| Ok((d, tx.current_classification(&d.transaction_id)?)))
            .collect::<Result<Vec<_>>>()?;
        if !needle.is_empty() {
            let shown = if covered.is_empty() {
                vec![(category, budget)]
            } else {
                covered.iter().map(|(_, c)| names.of(c.as_ref())).collect()
            };
            if !matches(&needle, &txn, &shown) {
                continue;
            }
        }
        let linked = match &link {
            Some(l) => tx.transaction(&l.settlement_id)?.map(|t| names.brief(&t)),
            None => None,
        };
        rows.push(json!({
            "transaction": &txn,
            "account_name": names.account(&txn),
            "category": category,
            "source": current.as_ref().map(|c| c.source),
            "budget_category": budget,
            "is_detail": names.accounts.get(&txn.account_id).is_some_and(is_detail_account),
            "linked_to": link.map(|l| l.settlement_id),
            "linked": linked,
            "refund_of": refund_of.map(|t| names.brief(t)),
            "refunds": refunded_by
                .into_iter()
                .flatten()
                .map(|t| names.brief(t))
                .collect::<Vec<_>>(),
            "covers": covered.len(),
            "covered": covered.iter().take(COVERED_LIMIT).map(|(detail, current)| {
                let (category, budget) = names.of(current.as_ref());
                let mut row = names.brief(detail);
                row["category"] = json!(category);
                row["budget_category"] = json!(budget);
                row["source"] = json!(current.as_ref().map(|c| c.source));
                row
            }).collect::<Vec<_>>(),
            "covered_more": covered.len().saturating_sub(COVERED_LIMIT),
        }));
        if rows.len() >= limit {
            break;
        }
    }
    Ok(rows)
}

/// Whether `needle` (in lower case) is in the merchant, the description, or the name of
/// one of the categories `shown`.
fn matches(
    needle: &str,
    txn: &Transaction,
    shown: &[(Option<&TransactionCategory>, Option<&Category>)],
) -> bool {
    let text = format!(
        "{} {}",
        txn.merchant_name.as_deref().unwrap_or(""),
        txn.name
    );
    let categories = shown.iter().flat_map(|(category, budget)| {
        [
            category.map(|c| c.name.as_str()),
            budget.map(|b| b.name.as_str()),
        ]
    });
    std::iter::once(text.as_str())
        .chain(categories.flatten())
        .any(|part| part.to_lowercase().contains(needle))
}

/// The charge's linked details that are still live (not removed).
fn live_details(tx: &impl Tx, settlement_id: &str) -> Result<Vec<Transaction>> {
    let mut live = Vec::new();
    for link in tx.links_for_settlement(settlement_id)? {
        live.extend(
            tx.transaction(&link.detail_id)?
                .filter(|d| d.removed_at.is_none()),
        );
    }
    Ok(live)
}
