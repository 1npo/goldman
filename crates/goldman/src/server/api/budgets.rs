//! Budgets: what is spent against each cap, and setting or ending a cap.

use axum::Json;
use axum::extract::State;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, Event, Params, Store, blocking};
use crate::domain::budgets::{
    Effective, NewBudget, budget_history, budget_status, current_budgets, end_budget, set_budget,
};
use crate::domain::paydays::Paydays;
use crate::domain::plan::month_plan;
use crate::domain::{Money, Period, PeriodKind};
use crate::storage::Tx;

#[derive(Deserialize)]
pub(super) struct ListParams {
    kind: Option<PeriodKind>,
    date: Option<Date>,
}

/// Each budget of one kind with its spend in the period holding `date` (default: the
/// current month, today).
pub(super) async fn list<D: Store>(
    State(state): State<AppState<D>>,
    Params(params): Params<ListParams>,
) -> Result<Json<Value>, ApiError> {
    let kind = params.kind.unwrap_or(PeriodKind::Month);
    let day = params.date.unwrap_or_else(|| state.clock.today());
    let statuses = blocking(move || {
        let tx = state.db.begin()?;
        budget_status(&tx, kind, day, state.week_start)
    })
    .await?;
    Ok(Json(json!(statuses)))
}

#[derive(Deserialize)]
pub(super) struct PlanParams {
    date: Option<Date>,
}

/// The plan of the calendar month holding `date` (default: today): income, how it is
/// allocated, and each budget with how it is doing.
pub(super) async fn plan<D: Store>(
    State(state): State<AppState<D>>,
    Params(params): Params<PlanParams>,
) -> Result<Json<Value>, ApiError> {
    let today = state.clock.today();
    let month = Period::containing(
        PeriodKind::Month,
        params.date.unwrap_or(today),
        state.week_start,
    );
    let plan = blocking(move || month_plan(&state.db.begin()?, month, today)).await?;
    Ok(Json(json!(plan)))
}

/// How many coming paydays to show.
const NEXT_PAYDAYS: usize = 3;

fn paydays_json(paydays: Paydays, today: Date) -> Json<Value> {
    let mut body = json!(paydays);
    let next = paydays.next(today, NEXT_PAYDAYS);
    body["windows"] = json!(next.iter().map(|d| paydays.window(*d)).collect::<Vec<_>>());
    body["next"] = json!(next);
    Json(body)
}

/// How often the user is paid, a payday, how many weekdays early the bank deposits (0:
/// never), the next few paydays, and when the paycheck of each may arrive:
/// `{"every", "day", "early_days", "next", "windows": [{"payday", "from", "until"}]}`.
pub(super) async fn paydays<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let today = state.clock.today();
    let paydays = blocking(move || Paydays::load(&state.db.begin()?)).await?;
    Ok(paydays_json(paydays, today))
}

/// Changes the paydays. Answers as `GET /paydays` does.
pub(super) async fn set_paydays<D: Store>(
    State(state): State<AppState<D>>,
    Body(paydays): Body<Paydays>,
) -> Result<Json<Value>, ApiError> {
    let today = state.clock.today();
    let events = state.events.clone();
    blocking(move || {
        let mut tx = state.db.begin()?;
        paydays.save(&mut tx)?;
        tx.commit()
    })
    .await?;
    events.send(Event::BudgetChanged);
    Ok(paydays_json(paydays, today))
}

/// The period of one kind holding `date` (default: the current month, today), so a
/// client can name it and step to the next or previous one (`end`, `start` - 1 day)
/// without knowing the server's `week_start`.
pub(super) async fn period<D: Store>(
    State(state): State<AppState<D>>,
    Params(params): Params<ListParams>,
) -> Json<Value> {
    let kind = params.kind.unwrap_or(PeriodKind::Month);
    let day = params.date.unwrap_or_else(|| state.clock.today());
    Json(json!(Period::containing(kind, day, state.week_start)))
}

#[derive(Deserialize)]
pub(super) struct SetBody {
    category: String,
    kind: PeriodKind,
    /// A dollar amount as typed: `250`, `$1,250.50`.
    cap: String,
    /// `"now"` (from the start of the current period), a date, or the default: the
    /// start of the next period.
    effective: Option<String>,
    thresholds: Option<Vec<f64>>,
}

fn effective(text: Option<&str>) -> Result<Effective, ApiError> {
    match text {
        None | Some("next") => Ok(Effective::NextPeriod),
        Some("now") => Ok(Effective::CurrentPeriod),
        Some(day) => day.parse().map(Effective::On).map_err(|_| {
            ApiError::bad_request("effective must be \"now\", \"next\" or YYYY-MM-DD")
        }),
    }
}

pub(super) async fn set<D: Store>(
    State(state): State<AppState<D>>,
    Body(body): Body<SetBody>,
) -> Result<Json<Value>, ApiError> {
    let when = effective(body.effective.as_deref())?;
    let events = state.events.clone();
    let budget = blocking(move || {
        let new = NewBudget {
            kind: body.kind,
            cap: Money::parse(&body.cap)?,
            when,
            thresholds: body.thresholds,
        };
        let mut tx = state.db.begin()?;
        let budget = set_budget(
            &mut tx,
            &body.category,
            new,
            state.clock.today(),
            state.week_start,
        )?;
        tx.commit()?;
        Ok(budget)
    })
    .await?;
    events.send(Event::BudgetChanged);
    Ok(Json(json!(budget)))
}

#[derive(Deserialize)]
pub(super) struct EndBody {
    category: String,
    /// The day the budget ends; the default is the start of the next period.
    effective: Option<Date>,
}

pub(super) async fn end<D: Store>(
    State(state): State<AppState<D>>,
    Body(body): Body<EndBody>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let budget = blocking(move || {
        let mut tx = state.db.begin()?;
        let budget = end_budget(
            &mut tx,
            &body.category,
            body.effective,
            state.clock.today(),
            state.week_start,
        )?;
        tx.commit()?;
        Ok(budget)
    })
    .await?;
    events.send(Event::BudgetChanged);
    Ok(Json(json!(budget)))
}

#[derive(Deserialize)]
pub(super) struct HistoryParams {
    category: String,
}

/// Every version of a category's budget, oldest first.
pub(super) async fn history<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<HistoryParams>,
) -> Result<Json<Value>, ApiError> {
    let versions = blocking(move || budget_history(&state.db.begin()?, &p.category)).await?;
    Ok(Json(json!(versions)))
}

/// Each budget in effect today, with its category.
pub(super) async fn current<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let today = state.clock.today();
    let found = blocking(move || current_budgets(&state.db.begin()?, today)).await?;
    let list: Vec<_> = found
        .into_iter()
        .map(|(category, budget)| json!({"category": category, "budget": budget}))
        .collect();
    Ok(Json(json!(list)))
}
