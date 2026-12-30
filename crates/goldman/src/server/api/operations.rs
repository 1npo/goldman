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
use crate::domain::classify::{BULK_LIMIT, Method, Redo};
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
    /// Sync only this Item.
    item_id: Option<String>,
    /// Ask Plaid to refresh first (a billed add-on), then sync.
    #[serde(default)]
    refresh: bool,
}

/// Syncs every Item (or one), then classifies and checks alerts.
pub(super) async fn sync<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<SyncBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let report = blocking(move || ops.sync_now(b.item_id.as_deref(), b.refresh)).await?;
    Ok(Json(json!(report)))
}

pub(super) async fn email_test<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let to = blocking(move || ops.email_test()).await?;
    Ok(Json(json!({"to": to})))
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
    let sent = blocking(move || ops.send_report(b.kind, b.period_of, b.force)).await?;
    Ok(Json(json!(sent)))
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
    let report = blocking(move || ops.check_alerts(b.dry_run)).await?;
    Ok(Json(json!(report)))
}

pub(super) async fn alerts_test<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let to = blocking(move || ops.alerts_test()).await?;
    Ok(Json(json!({"to": to})))
}

#[derive(Deserialize, Default)]
pub(super) struct ClassifyBody {
    since: Option<Date>,
    until: Option<Date>,
    source: Option<RedoSource>,
    method: Option<Method>,
}

impl ClassifyBody {
    fn which(self) -> (Redo, Option<RedoSource>, Method) {
        let range = Redo::Between {
            since: self.since,
            until: self.until,
        };
        (range, self.source, self.method.unwrap_or_default())
    }
}

/// Runs the rules and the classifier again over automatic classifications, those of a
/// range of days.
pub(super) async fn classify<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<ClassifyBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let (which, source, method) = b.which();
    let done = blocking(move || ops.reclassify(which, source, method)).await?;
    Ok(Json(json!(done)))
}

#[derive(Deserialize)]
pub(super) struct SelectedBody {
    ids: Vec<String>,
    source: Option<RedoSource>,
    method: Option<Method>,
}

impl SelectedBody {
    fn which(self) -> Result<(Redo, Option<RedoSource>, Method), ApiError> {
        if self.ids.is_empty() || self.ids.len() > BULK_LIMIT {
            return Err(crate::Error::Invalid(format!(
                "Give between 1 and {BULK_LIMIT} transactions"
            ))
            .into());
        }
        let method = self.method.unwrap_or_default();
        Ok((Redo::Ids(self.ids), self.source, method))
    }
}

/// `classify` over chosen transactions. A route of its own, so that a server without
/// it answers 404 instead of redoing everything.
pub(super) async fn classify_selected<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<SelectedBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let (which, source, method) = b.which()?;
    let done = blocking(move || ops.reclassify(which, source, method)).await?;
    Ok(Json(json!(done)))
}

/// What `classify/selected` would do with the same body.
pub(super) async fn preview_selected<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<SelectedBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let (which, source, method) = b.which()?;
    let preview = blocking(move || ops.preview_reclassify(which, source, method)).await?;
    Ok(Json(json!(preview)))
}

/// How far the running `classify` has got, and what the last finished one counted:
/// `{"progress": null, "last": null}` when none has run.
pub(super) async fn classify_progress<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    Ok(Json(json!(ops.reclassify_progress())))
}

/// What `classify` would do with the same body. A route of its own, so that a server
/// without it answers 404 instead of running.
pub(super) async fn preview_classify<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<ClassifyBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let (which, source, method) = b.which();
    let preview = blocking(move || ops.preview_reclassify(which, source, method)).await?;
    Ok(Json(json!(preview)))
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
    let mut checks = blocking(move || Ok(ops.doctor())).await?;
    checks.push(crate::doctor::webhook_loop(
        &state.runtime.health.webhooks(),
    ));
    Ok(Json(json!({
        "ok": crate::doctor::all_passed(&checks),
        "checks": checks,
    })))
}

/// The Items linked in the server's environment, without their access tokens.
pub(super) async fn link_items<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let items = blocking(move || ops.link_items()).await?;
    Ok(Json(json!(items)))
}

#[derive(Deserialize)]
pub(super) struct DuplicatesBody {
    /// What Link reported: the institution and the accounts chosen.
    #[serde(default)]
    metadata: Value,
}

pub(super) async fn link_duplicates<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<DuplicatesBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let found = blocking(move || ops.link_duplicates(&b.metadata)).await?;
    Ok(Json(json!({"duplicates": found})))
}

#[derive(Deserialize)]
pub(super) struct ItemBody {
    item_id: String,
}

/// After Link's update mode fixed an Item: refreshes its account list.
pub(super) async fn link_update_done<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<ItemBody>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let item_id = b.item_id.clone();
    let warnings = blocking(move || ops.link_update_done(&b.item_id)).await?;
    Ok(Json(json!({"item_id": item_id, "warnings": warnings})))
}

/// Each Item's state at Plaid.
pub(super) async fn link_status<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let items = blocking(move || ops.link_status()).await?;
    Ok(Json(json!({"items": items})))
}

pub(super) async fn link_remove<D: Store>(
    State(state): State<AppState<D>>,
    Path(item_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let id = item_id.clone();
    blocking(move || ops.link_remove(&id)).await?;
    Ok(Json(json!({"item_id": item_id})))
}

pub(super) async fn link_reset_login<D: Store>(
    State(state): State<AppState<D>>,
    Path(item_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let id = item_id.clone();
    blocking(move || ops.link_reset_login(&id)).await?;
    Ok(Json(json!({"item_id": item_id})))
}

#[derive(Deserialize, Default)]
pub(super) struct ImportParams {
    /// Say what would be imported; import nothing.
    #[serde(default)]
    dry_run: bool,
}

/// Imports the Items of a token document, sent as the request body.
pub(super) async fn link_import<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<ImportParams>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let ops = ops(&state)?;
    let report = blocking(move || {
        let text = std::str::from_utf8(&body)
            .map_err(|_| crate::Error::Invalid("The upload is not valid JSON".to_owned()))?;
        ops.link_import(text, p.dry_run)
    })
    .await?;
    Ok(Json(json!(report)))
}
