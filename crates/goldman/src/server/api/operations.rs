//! The endpoints that call Plaid or send mail: they need secrets, which the server
//! resolves when the request arrives.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, blocking};
use crate::server::schedule::ReportKind;
use crate::server::services::Operations;

fn ops(state: &AppState) -> Result<Arc<dyn Operations>, ApiError> {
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
pub(super) async fn sync(
    State(state): State<AppState>,
    Body(b): Body<SyncBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let outcome = blocking(move || ops.sync_now(b.refresh)).await?;
    Ok(Json(json!({"ok": outcome.ok, "message": outcome.message})))
}

pub(super) async fn email_test(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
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

pub(super) async fn send_report(
    State(state): State<AppState>,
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

pub(super) async fn check_alerts(
    State(state): State<AppState>,
    Body(b): Body<AlertsBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let message = blocking(move || ops.check_alerts(b.dry_run)).await?;
    Ok(Json(json!({"message": message})))
}
