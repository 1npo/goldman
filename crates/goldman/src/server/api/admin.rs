//! Reconciling and looking after the database.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tokio_stream::StreamExt as _;

use super::{ApiError, AppState, Body, Event, Params, Store, blocking};
use crate::domain::alerts::ALERT_KINDS;
use crate::domain::orders::{OrderExport, Since, import_orders};
use crate::domain::reconcile::reconcile_database;
use crate::domain::refunds::link_refunds_in;
use crate::error::Error;
use crate::storage::{self, QueryRows, Tx as _};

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
    let result = blocking(move || {
        let result = reconcile_database(&state.db, &*state.clock, b.since, b.dry_run)?;
        if !b.dry_run {
            link_refunds_in(&state.db, &*state.clock)?;
        }
        Ok(result)
    })
    .await?;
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

/// Creates every environment's database if needed and applies pending migrations (a
/// running server has already done so for its own): `{"databases": [Migrated]}`.
pub(super) async fn migrate<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let databases = blocking(move || state.maintenance.migrate()).await?;
    Ok(Json(json!({"databases": databases})))
}

#[derive(Deserialize, Default)]
pub(super) struct BackupBody {
    /// Copies to keep per database; default 14.
    keep: Option<usize>,
    /// The folder for the copies, on the server (default: `backups/` beside the
    /// database).
    to: Option<PathBuf>,
}

/// Copies each existing database to `<name>-YYYYMMDD-HHMMSS.db` and deletes all but
/// the newest copies: `{"backups": [BackedUp]}`.
pub(super) async fn backup<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<BackupBody>,
) -> Result<Json<Value>, ApiError> {
    let backups = blocking(move || {
        let stamp = state.clock.now().strftime("%Y%m%d-%H%M%S").to_string();
        state
            .maintenance
            .backup(&stamp, b.keep.unwrap_or(14).max(1), b.to.as_deref())
    })
    .await?;
    Ok(Json(json!({"backups": backups})))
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

/// The largest upload of orders the server reads.
const LARGEST_UPLOAD: usize = 32 << 20;

/// How much of a larger upload is still read, and thrown away, so that its sender gets the
/// answer rather than a broken connection: a zip from an older client is this large.
const LARGEST_DRAINED: usize = 256 << 20;

/// An upload's bytes, unless it is a zip or too large.
async fn received(body: axum::body::Body) -> Result<Vec<u8>, ApiError> {
    let mut chunks = body.into_data_stream();
    let (mut kept, mut start, mut size) = (Vec::new(), Vec::new(), 0);
    while size <= LARGEST_DRAINED
        && let Some(chunk) = chunks.next().await
    {
        let chunk = chunk.map_err(|e| ApiError::bad_request(&e.to_string()))?;
        start.extend(chunk.iter().copied().take(2 - start.len()));
        size += chunk.len();
        if start != b"PK" && size <= LARGEST_UPLOAD {
            kept.extend_from_slice(&chunk);
        }
    }
    // How a zip starts: what a client from before this format sends.
    if start == b"PK" {
        return Err(Error::Invalid(
            "This server takes the orders read out of the zip, not the zip itself: update \
             goldman on the computer that sent it"
                .to_owned(),
        )
        .into());
    }
    if size > LARGEST_UPLOAD {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid",
            "More than 32 MiB of orders: import fewer at a time",
        ));
    }
    Ok(kept)
}

/// The orders a client read out of its export. They say what gets stored, so they are
/// checked; the ids are made here, always in the Amazon namespace.
fn uploaded(body: &[u8]) -> crate::Result<OrderExport> {
    let export: OrderExport = serde_json::from_slice(body)
        .map_err(|e| Error::Invalid(format!("The upload is not Amazon orders: {e}")))?;
    export.check()?;
    Ok(export)
}

/// Imports Amazon orders, sent as the JSON of an [`OrderExport`].
pub(super) async fn import_amazon<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<ImportParams>,
    body: axum::body::Body,
) -> Result<Json<Value>, ApiError> {
    let body = received(body).await?;
    let events = state.events.clone();
    let report = blocking(move || {
        let export = uploaded(&body)?;
        let since = match (p.all, p.since) {
            (true, _) => Since::All,
            (false, Some(day)) => Since::From(day),
            (false, None) => Since::Default,
        };
        let classifier = state.ops.as_ref().and_then(|ops| ops.classifier());
        import_orders(
            &state.db,
            &export,
            since,
            classifier.as_deref(),
            &*state.clock,
            p.dry_run,
        )
    })
    .await?;
    if !p.dry_run {
        events.send(Event::LinkChanged);
    }
    Ok(Json(json!(report)))
}

/// One database `db migrate` looked at: its schema version before and after.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Migrated {
    pub environment: String,
    pub path: PathBuf,
    pub before: u32,
    pub after: u32,
}

/// One database `db backup` copied, the copy, and the old copies it deleted.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BackedUp {
    pub path: PathBuf,
    pub copy: PathBuf,
    pub deleted: Vec<PathBuf>,
}

/// What the API does to the database files, which a fake database does not have.
pub trait Maintenance: Send + Sync {
    /// Where the database is.
    fn path(&self) -> PathBuf;

    /// How large the database file is, in bytes, if it can be read.
    fn size(&self) -> Option<u64> {
        None
    }

    /// Creates every environment's database if needed and applies pending migrations.
    fn migrate(&self) -> crate::Result<Vec<Migrated>>;

    /// Copies each database that exists into `to` (default: a `backups` folder beside
    /// it) as `<name>-<stamp>.db`, and keeps the newest `keep` copies of each.
    fn backup(&self, stamp: &str, keep: usize, to: Option<&Path>) -> crate::Result<Vec<BackedUp>>;

    /// Runs one SQL statement that changes nothing and answers its first `limit` rows.
    fn query(&self, sql: &str, limit: usize) -> crate::Result<QueryRows>;

    /// A consistent copy of the database file.
    fn snapshot(&self) -> crate::Result<Vec<u8>>;
}

/// The most rows a client's query gets back.
const QUERY_ROWS: usize = 10_000;
/// How long a client's query may run.
const QUERY_TIME: std::time::Duration = std::time::Duration::from_secs(30);

/// The real database files: the server's own, and every environment's (`(name, path)`).
pub struct SqliteMaintenance {
    pub active: PathBuf,
    pub databases: Vec<(String, PathBuf)>,
}

impl Maintenance for SqliteMaintenance {
    fn path(&self) -> PathBuf {
        self.active.clone()
    }

    fn size(&self) -> Option<u64> {
        std::fs::metadata(&self.active).ok().map(|m| m.len())
    }

    fn migrate(&self) -> crate::Result<Vec<Migrated>> {
        self.databases
            .iter()
            .map(|(environment, path)| {
                let (_, (before, after)) = storage::open(path)?;
                Ok(Migrated {
                    environment: environment.clone(),
                    path: path.clone(),
                    before,
                    after,
                })
            })
            .collect()
    }

    fn backup(&self, stamp: &str, keep: usize, to: Option<&Path>) -> crate::Result<Vec<BackedUp>> {
        let found: Vec<&PathBuf> = self
            .databases
            .iter()
            .map(|(_, path)| path)
            .filter(|path| path.exists())
            .collect();
        if found.is_empty() {
            return Err(crate::Error::Invalid(
                "No database to back up (run goldman db migrate)".to_owned(),
            ));
        }
        found
            .into_iter()
            .map(|path| {
                let folder = to.map_or_else(|| path.with_file_name("backups"), Path::to_path_buf);
                let (copy, deleted) = storage::backup_into(path, &folder, stamp, keep)?;
                Ok(BackedUp {
                    path: path.clone(),
                    copy,
                    deleted,
                })
            })
            .collect()
    }

    fn query(&self, sql: &str, limit: usize) -> crate::Result<QueryRows> {
        storage::query_read_only(&self.active, sql, limit, QUERY_TIME)
    }

    fn snapshot(&self) -> crate::Result<Vec<u8>> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static TAKEN: AtomicU32 = AtomicU32::new(0);
        let name = self
            .active
            .file_name()
            .map_or_else(|| "goldman.db".into(), |n| n.to_string_lossy());
        let scratch = self.active.with_file_name(format!(
            ".{name}-download-{}-{}",
            std::process::id(),
            TAKEN.fetch_add(1, Ordering::Relaxed)
        ));
        storage::snapshot(&self.active, &scratch)
    }
}

#[derive(Deserialize)]
pub(super) struct QueryBody {
    sql: String,
}

/// Runs one read-only SQL statement on the database: `QueryRows`.
pub(super) async fn query<D: Store>(
    State(state): State<AppState<D>>,
    Body(b): Body<QueryBody>,
) -> Result<Json<Value>, ApiError> {
    let rows = blocking(move || state.maintenance.query(&b.sql, QUERY_ROWS)).await?;
    Ok(Json(json!(rows)))
}

/// A consistent copy of the database file, as the body.
pub(super) async fn download<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse as _;
    let bytes = blocking(move || state.maintenance.snapshot()).await?;
    Ok((
        [(axum::http::header::CONTENT_TYPE, "application/octet-stream")],
        bytes,
    )
        .into_response())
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
