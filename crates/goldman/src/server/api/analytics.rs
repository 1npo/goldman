//! What the Analytics and Balances views show.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use jiff::ToSpan;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Params, Store, blocking};
use crate::domain::insights::{
    Insights, NetWorth, TREND_MONTHS, YearOverYear, build_insights, entries, history_start,
    net_worth, net_worth_series, worth,
};
use crate::domain::paydays::{LATE_DAYS, Paydays, count_on_paydays};
use crate::domain::reports::{REPORT_KINDS, build_report, due_report};
use crate::domain::{ItemSource, ItemStatus, Period, PeriodKind, is_liability};
use crate::services::email::render_report;
use crate::storage::Tx;

#[derive(Deserialize)]
pub(super) struct PeriodParams {
    kind: Option<PeriodKind>,
    date: Option<Date>,
}

/// Spend by category, the monthly trend, and the insights for the period holding
/// `date` (default: the current month, today).
pub(super) async fn analytics<D: Store>(
    State(state): State<AppState<D>>,
    Params(params): Params<PeriodParams>,
) -> Result<Json<Value>, ApiError> {
    let today = state.clock.today();
    let period = Period::containing(
        params.kind.unwrap_or(PeriodKind::Month),
        params.date.unwrap_or(today),
        state.week_start,
    );
    let body = blocking(move || {
        let tx = state.db.begin()?;
        let statuses = tx.budget_status(&period)?;
        // A paycheck counts on its payday, which may be in the period after or before.
        let mut history = entries(
            &tx,
            history_start(&period, today),
            period.end() + LATE_DAYS.days(),
        )?;
        count_on_paydays(&mut history, Paydays::load(&tx)?);
        history.retain(|e| e.day() < period.end());
        let insights = insights_json(&build_insights(&history, &statuses, &period, today));
        Ok(json!({
            "period": period,
            "by_category": tx.spend_by_category(&period)?,
            "trend": tx.monthly_trend(
                u32::try_from(TREND_MONTHS).expect("a small count"),
                period.start(),
            )?,
            "merchants": insights["merchants"],
            "insights": insights,
        }))
    })
    .await?;
    Ok(Json(body))
}

/// The insights with the figures derived from them, so clients don't redo the
/// arithmetic: the projected total, each trend's change against its average, each
/// recurring charge's annual cost and rise, each anomaly's merchant, and each
/// merchant's average and change.
fn insights_json(insights: &Insights) -> Value {
    let mut v = json!(insights);
    if let Some(p) = &insights.projection {
        v["projection"]["total"] = json!(p.total());
    }
    for (i, line) in insights.pace.iter().enumerate() {
        v["pace"][i]["gap"] = json!(line.gap());
    }
    for (i, trend) in insights.trends.iter().enumerate() {
        v["trends"][i]["delta"] = json!(trend.delta());
    }
    for (i, r) in insights.recurring.iter().enumerate() {
        v["recurring"][i]["annual"] = json!(r.annual());
        v["recurring"][i]["increase"] = json!(r.increase());
    }
    for (i, a) in insights.anomalies.iter().enumerate() {
        v["anomalies"][i]["merchant"] = json!(a.entry.merchant());
        v["anomalies"][i]["flagged"] = json!(a.flagged());
    }
    for (i, m) in insights.merchants.iter().enumerate() {
        v["merchants"][i]["average"] = json!(m.average());
        v["merchants"][i]["change"] = json!(m.change());
    }
    if let Some(y) = &insights.year_over_year {
        v["year_over_year"]["change"] = json!(YearOverYear::change(y.current, y.previous));
        v["year_over_year"]["ytd_change"] =
            json!(YearOverYear::change(y.ytd_current, y.ytd_previous));
    }
    v
}

/// Net worth with its net figure.
fn worth_json(worth: &NetWorth) -> Value {
    let mut v = json!(worth);
    v["net"] = json!(worth.net());
    v
}

/// Every live Plaid account with its newest balance, today's net worth, and net
/// worth over time.
pub(super) async fn balances<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let body = blocking(move || {
        let tx = state.db.begin()?;
        let items: BTreeMap<_, _> = tx
            .items()?
            .into_iter()
            .filter(|i| i.source == ItemSource::Plaid && i.status != ItemStatus::Removed)
            .map(|i| (i.item_id.clone(), i))
            .collect();
        let accounts: Vec<_> = tx
            .accounts(None, false)?
            .into_iter()
            .filter(|a| items.contains_key(&a.item_id))
            .collect();
        let latest: BTreeMap<_, _> = tx
            .latest_balances()?
            .into_iter()
            .map(|b| (b.account_id.clone(), b))
            .collect();
        let mut rows: Vec<_> = accounts
            .iter()
            .map(|a| {
                let item = &items[&a.item_id];
                (
                    item.institution_name
                        .clone()
                        .unwrap_or_else(|| a.item_id.clone()),
                    a,
                    latest.get(&a.account_id),
                )
            })
            .collect();
        rows.sort_by_key(|(institution, a, _)| (institution.to_lowercase(), a.name.to_lowercase()));
        let total = net_worth(
            rows.iter()
                .filter_map(|(_, a, s)| s.map(|s| (a.kind.as_str(), s))),
        );
        let series = net_worth_series(&accounts, &tx.balance_history(None, None)?);
        let rows: Vec<_> = rows
            .iter()
            .map(|(institution, account, snapshot)| {
                json!({
                    "institution": institution,
                    "account": account,
                    "snapshot": snapshot,
                    "worth": snapshot.and_then(|s| worth(&account.kind, s)),
                    "liability": is_liability(&account.kind),
                })
            })
            .collect();
        let series: Vec<_> = series
            .iter()
            .map(|p| json!({"day": p.day, "worth": worth_json(&p.worth)}))
            .collect();
        Ok(json!({"rows": rows, "net_worth": worth_json(&total), "series": series}))
    })
    .await?;
    Ok(Json(body))
}

#[derive(Deserialize)]
pub(super) struct ReportParams {
    kind: PeriodKind,
    /// Report the period holding this day; default: the one that just ended.
    date: Option<Date>,
}

/// The data of a report, as the emailed report shows it.
pub(super) async fn report<D: Store>(
    State(state): State<AppState<D>>,
    Params(params): Params<ReportParams>,
) -> Result<Json<Value>, ApiError> {
    if !REPORT_KINDS.iter().any(|(_, k)| *k == params.kind) {
        return Err(ApiError::bad_request(
            "kind must be day, week, month, quarter or year",
        ));
    }
    let period = params.date.map_or_else(
        || due_report(params.kind, state.clock.today(), state.week_start),
        |day| Period::containing(params.kind, day, state.week_start),
    );
    let data = blocking(move || build_report(&state.db.begin()?, period)).await?;
    Ok(Json(json!(data)))
}

/// A report as the email would show it: subject, plain text, and HTML.
pub(super) async fn report_preview<D: Store>(
    State(state): State<AppState<D>>,
    Params(params): Params<ReportParams>,
) -> Result<Json<Value>, ApiError> {
    if !REPORT_KINDS.iter().any(|(_, k)| *k == params.kind) {
        return Err(ApiError::bad_request(
            "kind must be day, week, month, quarter or year",
        ));
    }
    let period = params.date.map_or_else(
        || due_report(params.kind, state.clock.today(), state.week_start),
        |day| Period::containing(params.kind, day, state.week_start),
    );
    let note = render_report(&blocking(move || build_report(&state.db.begin()?, period)).await?);
    Ok(Json(json!({
        "period": period,
        "subject": note.subject,
        "text": note.text,
        "html": note.html,
    })))
}
