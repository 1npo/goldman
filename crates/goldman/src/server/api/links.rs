//! Per-transaction actions: the links between details and charges, and choosing a
//! category by hand.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, State};
use jiff::ToSpan as _;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, Event, Params, Store, blocking};
use crate::domain::categories::find_active;
use crate::domain::classify::{
    Undo, add_rule, classify_transactions, correct, correct_many, review_queue,
    rule_for_correction, undo_corrections,
};
use crate::domain::reconcile::is_detail_account;
use crate::domain::refunds;
use crate::domain::{
    ClassificationSource, Condition, LinkMethod, RuleField, TextOp, TransactionLink,
};
use crate::error::{Error, Result, quote};
use crate::storage::{TransactionFilter, Tx};

/// How far from a detail's day to look for the charge that paid for it.
const LINK_SEARCH_DAYS: i64 = 10;

/// The transaction, the charge it is linked to (or the details linked to it), that
/// charge's other details, and the purchase it refunds or its refunds.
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
        for link in tx.refund_links()? {
            if link.refund_id == ids[0] || link.purchase_id == ids[0] {
                ids.extend([link.refund_id, link.purchase_id]);
            }
        }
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
        for tid in [&id, &body.settlement_id] {
            if tx.transaction(tid)?.is_none() {
                return Err(Error::NotFound(format!("No transaction {tid}")));
            }
        }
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

/// Purchases the refund could be for, likeliest first, each with how alike they are.
pub(super) async fn refund_candidates<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
    Params(params): Params<CandidateParams>,
) -> Result<Json<Value>, ApiError> {
    let rows = blocking(move || {
        let tx = state.db.begin()?;
        let refund = tx
            .transaction(&id)?
            .ok_or_else(|| Error::NotFound(format!("No transaction {id}")))?;
        let accounts: std::collections::BTreeMap<_, _> = tx
            .accounts(None, true)?
            .into_iter()
            .map(|a| (a.account_id, a.name))
            .collect();
        let found = refunds::refund_candidates(&tx, &refund, params.limit.unwrap_or(200))?;
        Ok(found
            .into_iter()
            .map(|(likeness, t)| {
                json!({
                    "likeness": likeness,
                    "account_name": accounts.get(&t.account_id),
                    "transaction": t,
                })
            })
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(Value::Array(rows)))
}

#[derive(Deserialize)]
pub(super) struct RefundBody {
    purchase_id: String,
}

/// Links a refund to its purchase by hand.
pub(super) async fn link_refund<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
    Body(body): Body<RefundBody>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let link = blocking(move || {
        let mut tx = state.db.begin()?;
        let now = state.clock.now().timestamp();
        let link = refunds::link_refund(&mut tx, &id, &body.purchase_id, now)?;
        tx.commit()?;
        Ok(link)
    })
    .await?;
    events.send(Event::LinkChanged);
    Ok(Json(json!(link)))
}

/// Undoes a refund's link, or every refund link of a purchase.
pub(super) async fn unlink_refund<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let removed = blocking(move || {
        let mut tx = state.db.begin()?;
        let removed = refunds::unlink_refunds(&mut tx, &id, state.clock.now().timestamp())?;
        tx.commit()?;
        Ok(removed)
    })
    .await?;
    events.send(Event::LinkChanged);
    Ok(Json(json!({"removed": removed})))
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

/// The rules offered after a correction, each as its one condition; "No rule" first.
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
        let suggested = rule_for_correction(&txn, category.id);
        let base = suggested.when.simple().expect("it has one text condition");
        let (label, capital) = if base.field == RuleField::Merchant {
            ("merchant", "Merchant")
        } else {
            ("name", "Name")
        };
        let value = quote(base.value);
        let mut options = vec![
            json!({"label": "No rule", "rule": null}),
            json!({
                "label": format!("Exact {label} {value}"),
                "rule": Condition::text(base.field, TextOp::Exact, base.value),
            }),
            json!({
                "label": format!("{capital} contains {value}"),
                "rule": Condition::text(base.field, TextOp::Contains, base.value),
            }),
        ];
        if base.field == RuleField::Merchant {
            options.push(json!({
                "label": format!("Exact name {}", quote(&txn.name)),
                "rule": Condition::text(RuleField::Name, TextOp::Exact, txn.name.as_str()),
            }));
        }
        Ok(options)
    })
    .await?;
    Ok(Json(Value::Array(options)))
}

/// The condition of a rule the client chooses; the rest comes from the correction.
#[derive(Deserialize)]
pub(super) struct RuleChoice {
    field: RuleField,
    op: TextOp,
    value: String,
}

#[derive(Deserialize)]
pub(super) struct RecategorizeBody {
    /// The transaction category, by id or by name (an active one).
    category_id: Option<i64>,
    category: Option<String>,
    /// A rule to add, built from the correction.
    rule: Option<RuleChoice>,
    /// Add the rule the correction suggests (as `goldman categorize --rule`), and run
    /// it over nothing.
    #[serde(default)]
    suggested_rule: bool,
    /// The transactions a new rule runs over; leave out for the whole review queue.
    classify: Option<Vec<String>>,
}

/// Records the manual choice, adds the chosen rule, runs the rules over what is still
/// waiting for a category, and sends the alerts the change caused.
pub(super) async fn recategorize<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<String>,
    Body(body): Body<RecategorizeBody>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let ops = state.ops.clone();
    let mut result = blocking(move || recategorize_now(&state, &id, &body)).await?;
    events.send(Event::Categorized);
    result["alerts"] = json!(super::alerts_after(ops).await?);
    Ok(Json(result))
}

#[derive(Deserialize)]
pub(super) struct BulkCategoryBody {
    ids: Vec<String>,
    /// The transaction category, by id or by name (an active one).
    category_id: Option<i64>,
    category: Option<String>,
}

/// Records the same manual choice for many transactions at once, all or nothing, and
/// sends the alerts the change caused. Each change carries what it replaced, for undo.
pub(super) async fn recategorize_many<D: Store>(
    State(state): State<AppState<D>>,
    Body(body): Body<BulkCategoryBody>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let ops = state.ops.clone();
    let mut result = blocking(move || {
        let mut tx = state.db.begin()?;
        let category = chosen_category(&tx, body.category.as_deref(), body.category_id)?;
        let done = correct_many(&mut tx, &body.ids, &category, state.clock.now().timestamp())?;
        tx.commit()?;
        Ok(json!({"category": category, "changed": done.changed, "skipped": done.skipped}))
    })
    .await?;
    events.send(Event::Categorized);
    result["alerts"] = json!(super::alerts_after(ops).await?);
    Ok(Json(result))
}

/// A change to take back, as `recategorize_many` returned it.
#[derive(Deserialize)]
pub(super) struct UndoChange {
    transaction_id: String,
    classification_id: i64,
    previous: Option<PreviousRef>,
}

#[derive(Deserialize)]
pub(super) struct PreviousRef {
    id: i64,
}

#[derive(Deserialize)]
pub(super) struct UndoBody {
    changes: Vec<UndoChange>,
}

/// Takes back a bulk change: each transaction gets back the classification it had,
/// unless it was changed again since (those are listed as skipped).
pub(super) async fn undo_recategorize<D: Store>(
    State(state): State<AppState<D>>,
    Body(body): Body<UndoBody>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let ops = state.ops.clone();
    let changes: Vec<Undo> = body
        .changes
        .into_iter()
        .map(|c| Undo {
            transaction_id: c.transaction_id,
            classification_id: c.classification_id,
            previous_id: c.previous.map(|p| p.id),
        })
        .collect();
    let (restored, skipped) = blocking(move || {
        let mut tx = state.db.begin()?;
        let done = undo_corrections(&mut tx, &changes)?;
        tx.commit()?;
        Ok(done)
    })
    .await?;
    events.send(Event::Categorized);
    let alerts = super::alerts_after(ops).await?;
    Ok(Json(
        json!({"restored": restored, "skipped": skipped, "alerts": alerts}),
    ))
}

/// The transaction category a request names, by name (an active one) or by id.
pub(super) fn chosen_category(
    tx: &impl Tx,
    name: Option<&str>,
    id: Option<i64>,
) -> Result<crate::domain::TransactionCategory> {
    match (name, id) {
        (Some(name), _) => find_active(tx, name),
        (None, Some(id)) => tx
            .transaction_category(id)?
            .ok_or_else(|| Error::NotFound(format!("No category {id}"))),
        (None, None) => Err(Error::Invalid("Give category or category_id".to_owned())),
    }
}

fn recategorize_now<D: Store>(
    state: &AppState<D>,
    id: &str,
    body: &RecategorizeBody,
) -> Result<Value> {
    let (category, added, waiting) = {
        let mut tx = state.db.begin()?;
        let category = chosen_category(&tx, body.category.as_deref(), body.category_id)?;
        correct(&mut tx, id, &category, state.clock.now().timestamp())?;
        let wanted = match (&body.rule, body.suggested_rule) {
            (None, false) => None,
            (choice, _) => {
                let txn = tx
                    .transaction(id)?
                    .ok_or_else(|| Error::NotFound(format!("No transaction {id}")))?;
                let suggested = rule_for_correction(&txn, category.id);
                Some(match choice {
                    Some(c) => crate::domain::Rule {
                        when: Condition::text(c.field, c.op, c.value.as_str()).into(),
                        ..suggested
                    },
                    None => suggested,
                })
            }
        };
        let added = wanted.map(|rule| add_rule(&mut tx, &rule)).transpose()?;
        let waiting: Vec<String> = match (&added, &body.classify, body.suggested_rule) {
            (None, _, _) | (_, None, true) => Vec::new(),
            (Some(_), Some(ids), _) => ids.clone(),
            (Some(_), None, false) => review_queue(&tx)?
                .into_iter()
                .map(|q| q.transaction.transaction_id)
                .collect(),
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
