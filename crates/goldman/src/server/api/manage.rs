//! Changing categories and rules: what `goldman budget category`, `txn-category`,
//! and `rules` do.

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, Event, Params, Store, blocking};
use crate::domain::categories::{
    add_category as add_budget_category, add_transaction_category as add_tc,
    archive_category as archive_budget_category, archive_transaction_category as archive_tc,
    assign_transaction_category as assign_tc, describe_transaction_category as describe_tc,
    find_active, init_categories as init_budget_categories,
    rename_category as rename_budget_category, rename_transaction_category as rename_tc,
    restore_category as restore_budget_category, restore_transaction_category as restore_tc,
    set_contribution,
};
use crate::domain::classify::{
    DEFAULT_PFC_SEEDS, DEFAULT_RULE_PRIORITY, add_rule as store_rule, apply_rule as run_rule,
    delete_rule as remove_rule, init_rules as seed_rules, preview_rule as preview, rule_matches,
    update_rule,
};
use crate::domain::{MatchKind, Money, Rule, RuleField, RuleOrigin, Transaction};
use crate::error::{Error, Result, quote};
use crate::storage::Tx;

/// Runs `change` in one database transaction, commits, announces `event`, and
/// answers with what `change` returned.
async fn change<D: Store, T: Serialize + Send + 'static>(
    state: AppState<D>,
    event: Event,
    change: impl for<'t> FnOnce(&mut D::Tx<'t>, &AppState<D>) -> Result<T> + Send + 'static,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let out = blocking(move || {
        let mut tx = state.db.begin()?;
        let out = change(&mut tx, &state)?;
        tx.commit()?;
        Ok(json!(out))
    })
    .await?;
    events.send(event);
    Ok(Json(out))
}

// --- Budget categories -------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct AddCategory {
    name: String,
    #[serde(default = "yes")]
    counts_toward_spend: bool,
    /// Also add a transaction category of the same name under it.
    #[serde(default)]
    with_transaction_category: bool,
}

const fn yes() -> bool {
    true
}

pub(super) async fn add_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<AddCategory>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        add_budget_category(
            tx,
            &b.name,
            b.counts_toward_spend,
            b.with_transaction_category,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct InitCategories {
    #[serde(default)]
    with_transaction_categories: bool,
}

/// Creates the default categories that are missing; answers with the new ones.
pub(super) async fn init_categories<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<InitCategories>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        init_budget_categories(tx, b.with_transaction_categories)
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Rename {
    old: String,
    new: String,
}

pub(super) async fn rename_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<Rename>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        rename_budget_category(tx, &b.old, &b.new)
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct ArchiveCategory {
    name: String,
    /// End its budget first instead of refusing.
    #[serde(default)]
    force: bool,
}

pub(super) async fn archive_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<ArchiveCategory>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, s| {
        archive_budget_category(
            tx,
            &b.name,
            s.clock.now().timestamp(),
            s.clock.today(),
            b.force,
            s.week_start,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Named {
    name: String,
}

pub(super) async fn restore_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<Named>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        restore_budget_category(tx, &b.name)
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Contribution {
    name: String,
    contribution: bool,
}

/// Makes a category's budget a target to reach, or a limit again.
pub(super) async fn contribution<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<Contribution>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        set_contribution(tx, &b.name, b.contribution)
    })
    .await
}

// --- Transaction categories --------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct AddTransactionCategory {
    name: String,
    budget_category: String,
    /// What belongs here, for the classifier.
    hint: Option<String>,
}

pub(super) async fn add_transaction_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<AddTransactionCategory>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        add_tc(tx, &b.name, &b.budget_category, b.hint.as_deref())
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Assign {
    name: String,
    budget_category: String,
}

/// Moves a transaction category, and its past transactions, to another budget
/// category.
/// Moves a transaction category, then sends the alerts the move caused: its past
/// spending now counts toward another budget.
pub(super) async fn assign_transaction_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<Assign>,
) -> Result<Json<Value>, ApiError> {
    let ops = state.ops.clone();
    let Json(category) = change(state, Event::CategoriesChanged, move |tx, _| {
        assign_tc(tx, &b.name, &b.budget_category)
    })
    .await?;
    let alerts = super::alerts_after(ops).await?;
    Ok(Json(json!({"category": category, "alerts": alerts})))
}

#[derive(Deserialize)]
pub(super) struct Describe {
    name: String,
    /// Blank or missing clears the hint.
    hint: Option<String>,
}

pub(super) async fn describe_transaction_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<Describe>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        describe_tc(tx, &b.name, b.hint.as_deref())
    })
    .await
}

pub(super) async fn rename_transaction_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<Rename>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        rename_tc(tx, &b.old, &b.new)
    })
    .await
}

pub(super) async fn archive_transaction_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<Named>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, s| {
        archive_tc(tx, &b.name, s.clock.now().timestamp())
    })
    .await
}

pub(super) async fn restore_transaction_category<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<Named>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::CategoriesChanged, move |tx, _| {
        restore_tc(tx, &b.name)
    })
    .await
}

// --- Rules -------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct RuleParams {
    #[serde(default)]
    include_disabled: bool,
}

/// Rules in the order they are tried.
pub(super) async fn rules<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<RuleParams>,
) -> Result<Json<Value>, ApiError> {
    let rules = blocking(move || state.db.begin()?.rules(p.include_disabled)).await?;
    Ok(Json(json!(rules)))
}

#[derive(Deserialize)]
pub(super) struct NewRule {
    field: RuleField,
    match_kind: MatchKind,
    pattern: String,
    /// The transaction category's name.
    category: String,
    /// Lower is tried first.
    priority: Option<i64>,
    /// Dollar bounds on the transaction's spend, inclusive.
    min_spend: Option<String>,
    max_spend: Option<String>,
}

pub(super) async fn add_rule<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<NewRule>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::RulesChanged, move |tx, _| {
        let category = find_active(tx, &b.category)?;
        let bound = |text: &Option<String>| text.as_deref().map(Money::parse).transpose();
        store_rule(
            tx,
            &Rule {
                id: 0,
                priority: b.priority.unwrap_or(DEFAULT_RULE_PRIORITY),
                field: b.field,
                pattern: b.pattern,
                match_kind: b.match_kind,
                transaction_category_id: category.id,
                created_from: RuleOrigin::User,
                min_spend: bound(&b.min_spend)?,
                max_spend: bound(&b.max_spend)?,
                enabled: true,
            },
        )
    })
    .await
}

/// Creates a rule for each Plaid category that maps to a default transaction category:
/// `{"created": [Rule], "missing": [name]}`, `missing` naming the transaction
/// categories that don't exist. Safe to run again.
pub(super) async fn init_rules<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::RulesChanged, move |tx, _| {
        let (created, missing) = seed_rules(tx, &DEFAULT_PFC_SEEDS)?;
        Ok(json!({"created": created, "missing": missing}))
    })
    .await
}

pub(super) async fn enable_rule<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    set_enabled(state, id, true).await
}

pub(super) async fn disable_rule<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    set_enabled(state, id, false).await
}

async fn set_enabled<D: Store>(
    state: AppState<D>,
    id: i64,
    enabled: bool,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::RulesChanged, move |tx, _| {
        tx.set_rule_enabled(id, enabled)?;
        tx.rule(id)
    })
    .await
}

/// A rule as the client writes it, to edit or to preview.
#[derive(Deserialize)]
pub(super) struct RuleBody {
    field: RuleField,
    match_kind: MatchKind,
    pattern: String,
    /// The transaction category, by name (an active one) or by id.
    category: Option<String>,
    category_id: Option<i64>,
    /// Lower is tried first.
    priority: Option<i64>,
    /// Dollar bounds on the transaction's spend, inclusive.
    min_spend: Option<String>,
    max_spend: Option<String>,
    /// Missing: as it was (or on, for a draft).
    enabled: Option<bool>,
}

impl RuleBody {
    /// The rule this describes, with id `id` and the settings of `stored` (if any)
    /// where the body leaves them out.
    fn rule(&self, tx: &impl Tx, id: i64, stored: Option<&Rule>) -> Result<Rule> {
        let category =
            super::links::chosen_category(tx, self.category.as_deref(), self.category_id)?;
        if category.archived_at.is_some() {
            return Err(Error::Invalid(format!(
                "Transaction category {} is archived",
                quote(&category.name)
            )));
        }
        let bound = |text: &Option<String>| {
            text.as_deref()
                .filter(|t| !t.trim().is_empty())
                .map(Money::parse)
                .transpose()
        };
        Ok(Rule {
            id,
            priority: self.priority.unwrap_or(DEFAULT_RULE_PRIORITY),
            field: self.field,
            pattern: self.pattern.clone(),
            match_kind: self.match_kind,
            transaction_category_id: category.id,
            created_from: stored.map_or(RuleOrigin::User, |r| r.created_from),
            min_spend: bound(&self.min_spend)?,
            max_spend: bound(&self.max_spend)?,
            enabled: self.enabled.or(stored.map(|r| r.enabled)).unwrap_or(true),
        })
    }
}

fn stored_rule(tx: &impl Tx, id: i64) -> Result<Rule> {
    tx.rule(id)?
        .ok_or_else(|| Error::NotFound(format!("No rule {id}")))
}

/// Replaces a rule's settings; its id and where it came from stay.
pub(super) async fn edit_rule<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<i64>,
    Body(b): Body<RuleBody>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::RulesChanged, move |tx, _| {
        let stored = stored_rule(tx, id)?;
        let rule = b.rule(tx, id, Some(&stored))?;
        update_rule(tx, &rule)
    })
    .await
}

/// Deletes a rule; the classifications it made stay.
pub(super) async fn delete_rule<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    change(state, Event::RulesChanged, move |tx, _| {
        remove_rule(tx, id)?;
        Ok(json!({"deleted": id}))
    })
    .await
}

/// How many transactions a preview lists.
const PREVIEW_LIMIT: usize = 20;

#[derive(Deserialize)]
pub(super) struct PreviewBody {
    /// A stored rule: previewed as stored unless `rule` is given, then as edited.
    id: Option<i64>,
    /// A rule not yet saved.
    rule: Option<RuleBody>,
}

/// What a rule (a draft, an edit, or a stored one) would do: counts by outcome, and
/// the newest matches.
pub(super) async fn preview_rule<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<PreviewBody>,
) -> Result<Json<Value>, ApiError> {
    let found = blocking(move || {
        let tx = state.db.begin()?;
        let stored = b.id.map(|id| stored_rule(&tx, id)).transpose()?;
        let rule = match (&b.rule, stored) {
            (Some(body), stored) => body.rule(&tx, b.id.unwrap_or(0), stored.as_ref())?,
            (None, Some(stored)) => stored,
            (None, None) => return Err(Error::Invalid("Give a rule or an id".to_owned())),
        };
        Ok(json!(preview(&tx, &rule, PREVIEW_LIMIT)?))
    })
    .await?;
    Ok(Json(found))
}

/// Runs a stored rule over the transactions it would change (manual choices stay):
/// `{"changed": [...]}`, then the alerts the change caused.
pub(super) async fn apply_rule<D: Store>(
    State(state): State<AppState<D>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let ops = state.ops.clone();
    let changed = blocking(move || run_rule(&state.db, id, state.clock.as_ref())).await?;
    if !changed.is_empty() {
        events.send(Event::Categorized);
    }
    let alerts = if changed.is_empty() {
        None
    } else {
        super::alerts_after(ops).await?
    };
    Ok(Json(json!({"changed": changed, "alerts": alerts})))
}

#[derive(Deserialize)]
pub(super) struct TestParams {
    text: String,
}

/// The first enabled rule that would match `text`, tried as merchant, name, Plaid
/// category, and account. Spend limits are ignored.
pub(super) async fn test_rule<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<TestParams>,
) -> Result<Json<Value>, ApiError> {
    let found = blocking(move || {
        let (now, today) = (state.clock.now(), state.clock.today());
        let text = p.text;
        let probe = Transaction {
            transaction_id: "probe".to_owned(),
            account_id: "probe".to_owned(),
            lineage_id: "probe".to_owned(),
            pending_transaction_id: None,
            amount: Money::usd(-100),
            date: today,
            authorized_date: None,
            name: text.clone(),
            merchant_name: Some(text.clone()),
            pfc_primary: Some(text.clone()),
            pfc_detailed: Some(text.clone()),
            pending: false,
            raw_json: "{}".to_owned(),
            first_seen_at: now.timestamp(),
            updated_at: now.timestamp(),
            removed_at: None,
        };
        let tx = state.db.begin()?;
        for rule in tx.rules(false)? {
            if rule_matches(&rule, &probe, &text, false)? {
                let category = tx
                    .transaction_categories(true)?
                    .into_iter()
                    .find(|c| c.id == rule.transaction_category_id);
                return Ok(json!({"rule": rule, "category": category}));
            }
        }
        Ok(json!({"rule": null, "category": null}))
    })
    .await?;
    Ok(Json(found))
}
