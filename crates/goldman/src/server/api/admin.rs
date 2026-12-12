//! Reconciling and looking after the database.

use axum::Json;
use axum::extract::State;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, Event, blocking};
use crate::domain::reconcile::reconcile_database;
use crate::storage;

#[derive(Deserialize, Default)]
pub(super) struct ReconcileBody {
    /// Only order dates from this day on.
    since: Option<Date>,
    /// Report what would link and write nothing.
    #[serde(default)]
    dry_run: bool,
}

/// Links the order lines that have exactly one best charge.
pub(super) async fn reconcile(
    State(state): State<AppState>,
    Body(b): Body<ReconcileBody>,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let result =
        blocking(move || reconcile_database(&state.db, &*state.clock, b.since, b.dry_run)).await?;
    if !b.dry_run {
        events.send(Event::LinkChanged);
    }
    Ok(Json(json!(result)))
}

pub(super) async fn path(State(state): State<AppState>) -> Json<Value> {
    Json(json!({"path": state.db.path()}))
}

/// Applies any pending migrations (a running server has already done so) and says
/// which schema version the database is at.
pub(super) async fn migrate(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (before, after) = blocking(move || storage::open(state.db.path()).map(|(_, v)| v)).await?;
    Ok(Json(json!({"version": after, "migrated_from": before})))
}

#[derive(Deserialize, Default)]
pub(super) struct BackupBody {
    /// Copies to keep; default 14.
    keep: Option<usize>,
}

/// Copies the database to `backups/` beside it, as `<name>-YYYYMMDD-HHMMSS.db`, and
/// deletes all but the newest copies.
pub(super) async fn backup(
    State(state): State<AppState>,
    Body(b): Body<BackupBody>,
) -> Result<Json<Value>, ApiError> {
    let out = blocking(move || {
        let folder = state.db.path().with_file_name("backups");
        let stamp = state.clock.now().strftime("%Y%m%d-%H%M%S").to_string();
        let (copy, deleted) = storage::backup_into(
            state.db.path(),
            &folder,
            &stamp,
            b.keep.unwrap_or(14).max(1),
        )?;
        Ok(json!({"path": copy, "deleted": deleted}))
    })
    .await?;
    Ok(Json(out))
}
