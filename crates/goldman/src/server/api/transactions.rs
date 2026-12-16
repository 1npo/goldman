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
use crate::domain::{Account, Transaction};
use crate::error::Result;
use crate::storage::{TransactionFilter, Tx};

const DEFAULT_LIMIT: usize = 500;

#[derive(Deserialize)]
pub(super) struct ListParams {
    /// Text in the merchant or the bank's description, ignoring case.
    text: Option<String>,
    /// A budget category's id.
    category_id: Option<i64>,
    account_id: Option<String>,
    /// First day, inclusive.
    since: Option<Date>,
    /// Last day, inclusive.
    until: Option<Date>,
    /// Only transactions that still need a category.
    #[serde(default)]
    review_only: bool,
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

fn rows(tx: &impl Tx, params: &ListParams) -> Result<Vec<Value>> {
    let accounts: BTreeMap<_, _> = tx
        .accounts(None, true)?
        .into_iter()
        .map(|a| (a.account_id.clone(), a))
        .collect();
    let categories: BTreeMap<_, _> = tx
        .transaction_categories(true)?
        .into_iter()
        .map(|c| (c.id, c))
        .collect();
    let budget_of = budget_categories_by_transaction_category(tx)?;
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
        let covers = live_details(tx, &txn.transaction_id)?;
        if params.review_only && covers > 0 {
            continue; // its details carry the spend
        }
        if !needle.is_empty() && !haystack(&txn).contains(&needle) {
            continue;
        }
        let current = tx.current_classification(&txn.transaction_id)?;
        let category = current
            .as_ref()
            .and_then(|c| c.transaction_category_id)
            .and_then(|id| categories.get(&id));
        let budget = category.and_then(|c| budget_of.get(&c.id));
        if params.review_only && category.is_some() {
            continue;
        }
        if let Some(wanted) = params.category_id
            && budget.is_none_or(|b| b.id != wanted)
        {
            continue;
        }
        rows.push(json!({
            "transaction": &txn,
            "account_name": accounts.get(&txn.account_id).map_or(&txn.account_id, |a| &a.name),
            "category": category,
            "source": current.as_ref().map(|c| c.source),
            "budget_category": budget,
            "is_detail": accounts.get(&txn.account_id).is_some_and(is_detail),
            "linked_to": tx.link_for_detail(&txn.transaction_id)?.map(|l| l.settlement_id),
            "covers": covers,
        }));
        if rows.len() >= limit {
            break;
        }
    }
    Ok(rows)
}

fn is_detail(account: &Account) -> bool {
    is_detail_account(account)
}

fn haystack(txn: &Transaction) -> String {
    format!(
        "{} {}",
        txn.merchant_name.as_deref().unwrap_or(""),
        txn.name
    )
    .to_lowercase()
}

/// How many of the charge's linked details are still live (not removed).
fn live_details(tx: &impl Tx, settlement_id: &str) -> Result<usize> {
    let mut live = 0;
    for link in tx.links_for_settlement(settlement_id)? {
        if tx
            .transaction(&link.detail_id)?
            .is_some_and(|d| d.removed_at.is_none())
        {
            live += 1;
        }
    }
    Ok(live)
}
