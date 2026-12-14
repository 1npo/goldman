//! Per-transaction actions: the links between details and charges, and choosing a
//! category by hand.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, State};
use jiff::ToSpan as _;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, Event, Params, Store, blocking};
use crate::domain::classify::{
    add_rule, classify_transactions, correct, review_queue, rule_for_correction,
};
use crate::domain::reconcile::is_detail_account;
use crate::domain::{ClassificationSource, LinkMethod, MatchKind, RuleField, TransactionLink};
use crate::error::{Error, Result, quote};
use crate::storage::{TransactionFilter, Tx};

/// How far from a detail's day to look for the charge that paid for it.
const LINK_SEARCH_DAYS: i64 = 10;

/// The transaction, the charge it is linked to (or the details linked to it), and
/// that charge's other details.
pub(super) async fn linked<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let ids = blocking(move || {
        let tx = state.db.begin()?;
        let settlement = tx
            .link_for_detail(&id)?
            .map_or_else(|| id.clone(), |l| l.settlement_id);
        let mut ids = vec![id, settlement.clone()];
        ids.extend(
            tx.links_for_settlement(&settlement)?
                .into_iter()
                .map(|l| l.detail_id),
        );
        let mut seen = BTreeSet::new();
        ids.retain(|i| seen.insert(i.clone()));
        Ok(ids)
    })
    .await?;
    Ok(Json(json!(ids)))
}

#[derive(Deserialize)]
pub(super) struct CandidateParams {
    limit: Option<usize>,
}

/// Charges the detail could be linked to: not details themselves, in its currency,
/// those with the same amount first, then nearest in date.
pub(super) async fn candidates<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
    Params(params): Params<CandidateParams>,
) -> Result<Json<Value>, ApiError> {
    let rows = blocking(move || {
        let tx = state.db.begin()?;
        let Some(detail) = tx.transaction(&id)? else {
            return Ok(Vec::new());
        };
        let accounts: std::collections::BTreeMap<_, _> = tx
            .accounts(None, false)?
            .into_iter()
            .map(|a| (a.account_id.clone(), a))
            .collect();
        let day = detail.period_date();
        let near = tx.transactions(&TransactionFilter {
            since: day.checked_sub(LINK_SEARCH_DAYS.days()).ok(),
            until: day.checked_add((LINK_SEARCH_DAYS + 1).days()).ok(),
            ..TransactionFilter::default()
        })?;
        let mut found: Vec<_> = near
            .into_iter()
            .filter(|t| {
                accounts
                    .get(&t.account_id)
                    .is_some_and(|a| !is_detail_account(a))
                    && t.amount.currency() == detail.amount.currency()
            })
            .collect();
        found.sort_by_key(|t| {
            (
                t.amount != detail.amount,
                (t.period_date() - day).get_days().abs(),
                t.transaction_id.clone(),
            )
        });
        Ok(found
            .into_iter()
            .take(params.limit.unwrap_or(40))
            .map(|t| json!({"account_name": accounts[&t.account_id].name, "transaction": t}))
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(Value::Array(rows)))
}

#[derive(Deserialize)]
pub(super) struct LinkBody {
    settlement_id: String,
}

/// Links by hand, whatever the amounts; this also clears a remembered rejection.
pub(super) async fn link<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
    Body(body): Body<LinkBody>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    blocking(move || {
        let mut tx = state.db.begin()?;
        tx.add_link(&TransactionLink {
            detail_id: id,
            settlement_id: body.settlement_id,
            method: LinkMethod::Manual,
            created_at: state.clock.now().timestamp(),
            confidence: None,
        })?;
        tx.commit()
    })
    .await?;
    events.send(Event::LinkChanged);
    Ok(Json(json!({"linked": true})))
}

/// Undoes the links of a detail, or of every detail of a charge. An automatic link
/// that is undone is remembered, so reconciling does not make it again.
pub(super) async fn unlink<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let removed = blocking(move || {
        let mut tx = state.db.begin()?;
        let mut links = tx.links_for_settlement(&id)?;
        links.extend(tx.link_for_detail(&id)?);
        for link in &links {
            tx.remove_link(&link.detail_id)?;
            if link.method == LinkMethod::Auto {
                tx.reject_link(
                    &link.detail_id,
                    &link.settlement_id,
                    state.clock.now().timestamp(),
                )?;
            }
        }
        tx.commit()?;
        Ok(links.len())
    })
    .await?;
    events.send(Event::LinkChanged);
    Ok(Json(json!({"removed": removed})))
}

#[derive(Deserialize)]
pub(super) struct CategoryParams {
    category_id: i64,
}

/// The rules offered after a correction, "No rule" first.
pub(super) async fn rule_options<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
    Params(params): Params<CategoryParams>,
) -> Result<Json<Value>, ApiError> {
    let options = blocking(move || {
        let tx = state.db.begin()?;
        let txn = tx
            .transaction(&id)?
            .ok_or_else(|| Error::NotFound(format!("No transaction {id}")))?;
        let category = tx
            .transaction_category(params.category_id)?
            .ok_or_else(|| Error::NotFound(format!("No category {}", params.category_id)))?;
        let base = rule_for_correction(&txn, category.id);
        let (label, capital) = if base.field == RuleField::Merchant {
            ("merchant", "Merchant")
        } else {
            ("name", "Name")
        };
        let pattern = quote(&base.pattern);
        let mut options = vec![
            json!({"label": "No rule", "rule": null}),
            json!({"label": format!("Exact {label} {pattern}"), "rule": base}),
            json!({
                "label": format!("{capital} contains {pattern}"),
                "rule": crate::domain::Rule { match_kind: MatchKind::Contains, ..base.clone() },
            }),
        ];
        if base.field == RuleField::Merchant {
            options.push(json!({
                "label": format!("Exact name {}", quote(&txn.name)),
                "rule": crate::domain::Rule {
                    field: RuleField::Name,
                    pattern: txn.name.clone(),
                    ..base
                },
            }));
        }
        Ok(options)
    })
    .await?;
    Ok(Json(Value::Array(options)))
}

/// The part of a rule the client chooses; the rest comes from the correction.
#[derive(Deserialize)]
pub(super) struct RuleChoice {
    field: RuleField,
    match_kind: MatchKind,
    pattern: String,
}

#[derive(Deserialize)]
pub(super) struct RecategorizeBody {
    category_id: i64,
    rule: Option<RuleChoice>,
}

/// Records the manual choice, adds the chosen rule, and runs the rules over what is
/// still waiting for a category.
pub(super) async fn recategorize<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
    Body(body): Body<RecategorizeBody>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let result = blocking(move || recategorize_now(&state, &id, &body)).await?;
    events.send(Event::Categorized);
    Ok(Json(result))
}

fn recategorize_now<D: Store>(
    state: &AppState<D>,
    id: &str,
    body: &RecategorizeBody,
) -> Result<Value> {
    let (category, added, waiting) = {
        let mut tx = state.db.begin()?;
        let category = tx
            .transaction_category(body.category_id)?
            .ok_or_else(|| Error::NotFound(format!("No category {}", body.category_id)))?;
        correct(&mut tx, id, &category, state.clock.now().timestamp())?;
        let added = match &body.rule {
            None => None,
            Some(choice) => {
                let txn = tx
                    .transaction(id)?
                    .ok_or_else(|| Error::NotFound(format!("No transaction {id}")))?;
                let rule = crate::domain::Rule {
                    field: choice.field,
                    match_kind: choice.match_kind,
                    pattern: choice.pattern.clone(),
                    ..rule_for_correction(&txn, category.id)
                };
                Some(add_rule(&mut tx, &rule)?)
            }
        };
        let waiting: Vec<String> = if added.is_some() {
            review_queue(&tx)?
                .into_iter()
                .map(|q| q.transaction.transaction_id)
                .collect()
        } else {
            Vec::new()
        };
        tx.commit()?;
        (category, added, waiting)
    };
    let also = if waiting.is_empty() {
        0
    } else {
        let ids: Vec<&str> = waiting.iter().map(String::as_str).collect();
        classify_transactions(
            &state.db,
            &ids,
            None,
            &*state.clock,
            &[ClassificationSource::Jev],
        )?
        .rule
    };
    Ok(json!({"category": category, "rule": added, "also_classified": also}))
}
