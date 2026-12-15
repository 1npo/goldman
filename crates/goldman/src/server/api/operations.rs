//! The endpoints that call Plaid or send mail: they need secrets, which the server
//! resolves when the request arrives.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, Params, Store, blocking};
use crate::server::schedule::ReportKind;
use crate::server::services::{Operations, RedoSource};

fn ops<D: Store>(state: &AppState<D>) -> Result<Arc<dyn Operations>, ApiError> {
    state.ops.clone().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "This server has no connection to Plaid or email",
        )
    })
}

#[derive(Deserialize, Default)]
pub(super) struct SyncBody {
    /// Ask Plaid to refresh first (a billed add-on), wait, then sync.
    #[serde(default)]
    refresh: bool,
}

/// Syncs every Item, then classifies and checks alerts.
pub(super) async fn sync<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<SyncBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let outcome = blocking(move || ops.sync_now(b.refresh)).await?;
    Ok(Json(json!({"ok": outcome.ok, "message": outcome.message})))
}

pub(super) async fn email_test<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let message = blocking(move || ops.email_test()).await?;
    Ok(Json(json!({"message": message})))
}

#[derive(Deserialize)]
pub(super) struct ReportBody {
    kind: ReportKind,
    /// Report the period containing this day instead of the one that just ended.
    period_of: Option<Date>,
    /// Send even if this report was already sent.
    #[serde(default)]
    force: bool,
}

pub(super) async fn send_report<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<ReportBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let message = blocking(move || ops.send_report(b.kind, b.period_of, b.force)).await?;
    Ok(Json(json!({"message": message})))
}

#[derive(Deserialize, Default)]
pub(super) struct AlertsBody {
    /// List what would be sent; send nothing.
    #[serde(default)]
    dry_run: bool,
}

pub(super) async fn check_alerts<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<AlertsBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let message = blocking(move || ops.check_alerts(b.dry_run)).await?;
    Ok(Json(json!({"message": message})))
}

pub(super) async fn alerts_test<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let message = blocking(move || ops.alerts_test()).await?;
    Ok(Json(json!({"message": message})))
}

#[derive(Deserialize, Default)]
pub(super) struct ClassifyBody {
    since: Option<Date>,
    source: Option<RedoSource>,
}

/// Runs the rules and the classifier again over automatic classifications.
pub(super) async fn classify<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<ClassifyBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let message = blocking(move || ops.reclassify(b.since, b.source)).await?;
    Ok(Json(json!({"message": message})))
}

#[derive(Deserialize, Default)]
pub(super) struct LinkTokenBody {
    /// An Item to repair (Link's update mode); none links a new one.
    item_id: Option<String>,
}

pub(super) async fn link_token<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<LinkTokenBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let token = blocking(move || ops.link_token(b.item_id.as_deref())).await?;
    Ok(Json(json!({"link_token": token})))
}

#[derive(Deserialize)]
pub(super) struct ExchangeBody {
    public_token: String,
    /// What Link reported: the institution and the accounts chosen.
    #[serde(default)]
    metadata: Value,
    /// Items this link replaces (a duplicate relink).
    #[serde(default)]
    replaces: Vec<String>,
}

pub(super) async fn link_exchange<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<ExchangeBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let result =
        blocking(move || ops.link_exchange(&b.public_token, &b.metadata, &b.replaces)).await?;
    Ok(Json(json!(result)))
}

#[derive(Deserialize, Default)]
pub(super) struct WebhooksBody {
    /// The Items to update; leave out for every Item.
    item_ids: Option<Vec<String>>,
}

pub(super) async fn set_webhooks<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<WebhooksBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let outcome = blocking(move || ops.set_webhooks(b.item_ids.as_deref())).await?;
    Ok(Json(json!(outcome)))
}

#[derive(Deserialize, Default)]
pub(super) struct FireBody {
    code: Option<String>,
}

pub(super) async fn fire_webhook<D: Store>(
    State(state): State<AppState<D>>,
    Path(item_id): Path<String>,
    Body(b): Body<FireBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let code = b
        .code
        .unwrap_or_else(|| "SYNC_UPDATES_AVAILABLE".to_owned());
    let message = blocking(move || ops.fire_webhook(&item_id, &code)).await?;
    Ok(Json(json!({"message": message})))
}

#[derive(Deserialize, Default)]
pub(super) struct RecurringQuery {
    /// Repeating deposits, not charges.
    #[serde(default)]
    inflows: bool,
    /// Include streams Plaid thinks have stopped.
    #[serde(default)]
    all: bool,
}

pub(super) async fn recurring<D: Store>(
    State(state): State<AppState<D>>,
    Params(q): Params<RecurringQuery>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let report = blocking(move || ops.recurring(q.inflows, q.all)).await?;
    Ok(Json(json!(report)))
}

pub(super) async fn doctor<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let checks = blocking(move || Ok(ops.doctor())).await?;
    Ok(Json(json!({
        "ok": crate::doctor::all_passed(&checks),
        "checks": checks,
    })))
}
