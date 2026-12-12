//! Reconciling and looking after the database.

use axum::Json;
use axum::extract::State;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, Event, Params, blocking};
use crate::domain::alerts::ALERT_KINDS;
use crate::domain::orders::{Since, import_orders};
use crate::domain::reconcile::reconcile_database;
use crate::services::amazon::read_export;
use crate::storage::{self, Database as _, Tx as _};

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

#[derive(Deserialize)]
pub(super) struct ImportParams {
    /// Skip orders before this day (default: the oldest transaction from anywhere else).
    since: Option<Date>,
    /// Import every order, however old.
    #[serde(default)]
    all: bool,
    /// Report what would change and write nothing.
    #[serde(default)]
    dry_run: bool,
}

/// Imports an Amazon "Your Orders.zip", sent as the request body.
pub(super) async fn import_amazon(
    State(state): State<AppState>,
    Params(p): Params<ImportParams>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let report = blocking(move || {
        // The reader wants a file; keep the upload private and short-lived.
        let file = Upload::store(state.db.path(), &body)?;
        let export = read_export(file.path())?;
        let since = match (p.all, p.since) {
            (true, _) => Since::All,
            (false, Some(day)) => Since::From(day),
            (false, None) => Since::Default,
        };
        import_orders(&state.db, &export, since, None, &*state.clock, p.dry_run)
    })
    .await?;
    if !p.dry_run {
        events.send(Event::LinkChanged);
    }
    Ok(Json(json!(report)))
}

/// An uploaded file stored beside the database, deleted when dropped.
struct Upload(std::path::PathBuf);

impl Upload {
    fn store(database: &std::path::Path, bytes: &[u8]) -> crate::Result<Self> {
        use std::io::Write as _;
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let fail =
            |e: std::io::Error| crate::Error::Storage(format!("Cannot store the upload: {e}"));
        let name = format!(
            "import-{}-{}.zip",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        );
        let path = database.with_file_name(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(fail)?;
        let upload = Self(path);
        file.write_all(bytes).map_err(fail)?;
        Ok(upload)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Deserialize)]
pub(super) struct AlertParams {
    /// Only alerts claimed on or after this day (in the server's time zone).
    since: Option<Date>,
}

/// The alerts goldman has sent (or is sending), oldest first.
pub(super) async fn alerts(
    State(state): State<AppState>,
    Params(p): Params<AlertParams>,
) -> Result<Json<Value>, ApiError> {
    let entries = blocking(move || {
        let since = match p.since {
            Some(day) => Some(
                state
                    .clock
                    .now()
                    .time_zone()
                    .to_timestamp(day.at(0, 0, 0, 0))
                    .map_err(|e| crate::Error::Invalid(format!("Not a usable date: {e}")))?,
            ),
            None => None,
        };
        let mut log = state.db.begin()?.sent_log(since)?;
        log.retain(|e| ALERT_KINDS.contains(&e.key.kind.as_str()));
        Ok(log)
    })
    .await?;
    Ok(Json(json!(entries)))
}

/// The newest scheduled runs, newest first (kept in memory, so a restart clears them).
pub(super) async fn jobs(State(state): State<AppState>) -> Json<Value> {
    Json(json!({"runs": state.history.list()}))
}
