//! Reconciling and looking after the database.

use axum::Json;
use axum::extract::State;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

use super::{ApiError, AppState, Body, Event, Params, Store, blocking};
use crate::domain::alerts::ALERT_KINDS;
use crate::domain::orders::{Since, import_orders};
use crate::domain::reconcile::reconcile_database;
use crate::services::amazon::read_export_from;
use crate::storage::{self, Tx as _};

#[derive(Deserialize, Default)]
pub(super) struct ReconcileBody {
    /// Only order dates from this day on.
    since: Option<Date>,
    /// Report what would link and write nothing.
    #[serde(default)]
    dry_run: bool,
}

/// Links the order lines that have exactly one best charge.
pub(super) async fn reconcile<D: Store>(
    State(state): State<AppState<D>>,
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

/// The server's configuration as `config show` prints it, secrets redacted.
pub(super) async fn config<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let text = state.config_text.ok_or_else(|| {
        ApiError::new(
            axum::http::StatusCode::NOT_FOUND,
            "not_configured",
            "This server has no configuration to show",
        )
    })?;
    Ok(Json(json!({"text": &*text})))
}

pub(super) async fn path<D: Store>(State(state): State<AppState<D>>) -> Json<Value> {
    Json(json!({"path": state.maintenance.path()}))
}

/// Applies any pending migrations (a running server has already done so) and says
/// which schema version the database is at.
pub(super) async fn migrate<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let (before, after) = blocking(move || state.maintenance.migrate()).await?;
    Ok(Json(json!({"version": after, "migrated_from": before})))
}

#[derive(Deserialize, Default)]
pub(super) struct BackupBody {
    /// Copies to keep; default 14.
    keep: Option<usize>,
}

/// Copies the database to `backups/` beside it, as `<name>-YYYYMMDD-HHMMSS.db`, and
/// deletes all but the newest copies.
pub(super) async fn backup<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<BackupBody>,
) -> Result<Json<Value>, ApiError> {
    let out = blocking(move || {
        let stamp = state.clock.now().strftime("%Y%m%d-%H%M%S").to_string();
        let (copy, deleted) = state
            .maintenance
            .backup(&stamp, b.keep.unwrap_or(14).max(1))?;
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
pub(super) async fn import_amazon<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<ImportParams>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let events = state.events.clone();
    let report = blocking(move || {
        let export = read_export_from(std::io::Cursor::new(&body[..]), "The upload")?;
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

/// What the API does to the database's file, which a fake database does not have.
pub trait Maintenance: Send + Sync {
    /// Where the database is.
    fn path(&self) -> PathBuf;

    /// Applies pending migrations; the schema version before and after.
    fn migrate(&self) -> crate::Result<(u32, u32)>;

    /// Copies the database into a `backups` folder beside it as `<name>-<stamp>.db`,
    /// keeps the newest `keep` copies, and returns the new one and the deleted ones.
    fn backup(&self, stamp: &str, keep: usize) -> crate::Result<(PathBuf, Vec<PathBuf>)>;
}

/// The real database file.
pub struct SqliteMaintenance(pub PathBuf);

impl Maintenance for SqliteMaintenance {
    fn path(&self) -> PathBuf {
        self.0.clone()
    }

    fn migrate(&self) -> crate::Result<(u32, u32)> {
        storage::open(&self.0).map(|(_, version)| version)
    }

    fn backup(&self, stamp: &str, keep: usize) -> crate::Result<(PathBuf, Vec<PathBuf>)> {
        storage::backup_into(&self.0, &self.0.with_file_name("backups"), stamp, keep)
    }
}

#[derive(Deserialize)]
pub(super) struct AlertParams {
    /// Only alerts claimed on or after this day (in the server's time zone).
    since: Option<Date>,
}

/// The alerts goldman has sent (or is sending), oldest first.
pub(super) async fn alerts<D: Store>(
    State(state): State<AppState<D>>,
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
        let tx = state.db.begin()?;
        let mut out = Vec::new();
        for entry in log {
            let category = match entry.key.category_id {
                Some(id) => tx.category(id)?.map(|c| c.name),
                None => None,
            };
            // The charge an alert is about: its newest version, as "merchant $amount".
            let subject = match entry.key.subject_id.as_deref() {
                None => None,
                Some(id) => Some(match tx.lineage(id)?.last() {
                    Some(t) => format!("{} {}", t.merchant_or_name(), t.spend()),
                    None => id.to_owned(),
                }),
            };
            let mut value = json!(entry);
            value["category_name"] = json!(category);
            value["subject"] = json!(subject);
            out.push(value);
        }
        Ok(out)
    })
    .await?;
    Ok(Json(json!(entries)))
}

/// The newest scheduled runs, newest first (kept in memory, so a restart clears them).
pub(super) async fn jobs<D: Store>(State(state): State<AppState<D>>) -> Json<Value> {
    Json(json!({"runs": state.history.list()}))
}
