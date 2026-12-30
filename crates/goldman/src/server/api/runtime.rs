//! The server about itself: the job history, the log, the schedule, and the health of
//! the webhook loop.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::sse::{self, Sse};
use axum::{Extension, Json};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use super::{Access, ApiError, AppState, Body, Event, Params, Store, blocking};
use crate::server::runtime::NewEntries;

/// The newest runs of scheduled jobs, newest first: `{"runs": [JobRun]}`.
#[derive(Deserialize)]
pub(super) struct JobsQuery {
    limit: Option<usize>,
}

pub(super) async fn jobs<D: Store>(
    State(state): State<AppState<D>>,
    Params(query): Params<JobsQuery>,
) -> Json<Value> {
    let mut runs = state.runtime.history.list();
    runs.truncate(query.limit.unwrap_or(usize::MAX));
    Json(json!({"runs": runs}))
}

#[derive(Deserialize)]
pub(super) struct LogsQuery {
    /// At most this many entries, the newest (default 100, at most 5000).
    limit: Option<usize>,
    /// `ERROR`, `WARNING`, `INFO` (the default), or `DEBUG`: this level and worse.
    level: Option<String>,
    /// Only entries at or after this instant.
    since: Option<Timestamp>,
    /// Only entries at or before this instant.
    until: Option<Timestamp>,
}

/// The server's log, oldest first: `{"entries": [{"time", "level", "message"}]}`.
pub(super) async fn logs<D: Store>(
    State(state): State<AppState<D>>,
    Params(query): Params<LogsQuery>,
) -> Result<Json<Value>, ApiError> {
    let level = level(query.level)?;
    let limit = query.limit.unwrap_or(100).min(5000);
    let Some(book) = state.runtime.log.clone() else {
        return Ok(Json(json!({"entries": []})));
    };
    let entries = blocking(move || Ok(book.query(limit, &level, query.since, query.until))).await?;
    Ok(Json(json!({"entries": entries})))
}

fn level(asked: Option<String>) -> Result<String, ApiError> {
    let level = asked.unwrap_or_else(|| "INFO".to_owned()).to_uppercase();
    if ["ERROR", "WARNING", "INFO", "DEBUG"].contains(&level.as_str()) {
        return Ok(level);
    }
    Err(ApiError::bad_request(
        "level must be ERROR, WARNING, INFO, or DEBUG",
    ))
}

#[derive(Deserialize)]
pub(super) struct FollowQuery {
    /// How many of the newest entries to start with, as for `GET /logs`.
    limit: Option<usize>,
    level: Option<String>,
}

/// How often new entries are looked for; those of one look are one event.
const LOOK: Duration = Duration::from_millis(100);
/// The longest silence: an event without entries then tells both ends that the other is
/// still there.
const SILENCE: Duration = Duration::from_secs(5);

/// The server's log as it is written, as Server-Sent Events: `start` with the newest
/// entries kept, then `lines` with new ones, each `{"entries": [...], "missed": 0}`. The
/// token is checked before each event, so a revoked one gets nothing more.
pub(super) async fn follow_logs<D: Store>(
    State(state): State<AppState<D>>,
    Extension(access): Extension<Access>,
    Params(query): Params<FollowQuery>,
) -> Result<Sse<impl tokio_stream::Stream<Item = Result<sse::Event, Infallible>>>, ApiError> {
    let level = level(query.level)?;
    let limit = query.limit.unwrap_or(100).min(5000);
    let Some(book) = state.runtime.log.clone() else {
        let message = "This server keeps no log";
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", message));
    };
    let (send, events) = mpsc::channel(4);
    let (entries, mut tail) = blocking(move || Ok(book.follow(limit, &level))).await?;
    tokio::spawn(async move {
        let frame = |name: &str, new: &NewEntries| {
            Ok(sse::Event::default()
                .event(name)
                .json_data(new)
                .expect("log entries are JSON"))
        };
        let start = NewEntries { entries, missed: 0 };
        let mut open = send.send(frame("start", &start)).await.is_ok();
        let mut quiet = Duration::ZERO;
        // Ends when the client is gone, which sending finds out, or its token is.
        while open {
            tokio::time::sleep(LOOK).await;
            quiet += LOOK;
            let new = tail.take();
            if !new.is_empty() || quiet >= SILENCE {
                quiet = Duration::ZERO;
                open = access.holds().await && send.send(frame("lines", &new)).await.is_ok();
            }
        }
    });
    Ok(Sse::new(ReceiverStream::new(events)))
}

/// `[schedule]`: each key, its value, whether that is the default, and when its job
/// runs next: `{"entries": [ScheduleEntry]}`.
pub(super) async fn schedule<D: Store>(State(state): State<AppState<D>>) -> Json<Value> {
    let now = state.clock.now().timestamp();
    Json(json!({"entries": state.runtime.schedule.entries(now)}))
}

#[derive(Deserialize)]
pub(super) struct SetSchedule {
    key: String,
    /// The new value; `null` puts the key back to its default.
    value: Option<String>,
}

/// Changes one `[schedule]` key, saves it in the server's `config.toml`, and puts it in
/// force at once. Answers as `GET /schedule` does.
pub(super) async fn set_schedule<D: Store>(
    State(state): State<AppState<D>>,
    Body(body): Body<SetSchedule>,
) -> Result<Json<Value>, ApiError> {
    let control = state.runtime.schedule.clone();
    blocking(move || control.set(&body.key, body.value.as_deref())).await?;
    state.events.send(Event::ScheduleChanged);
    Ok(schedule(State(state)).await)
}

/// The machine, the process, and the files behind the server: `ServerFacts`, with
/// `database` (`{"path", "bytes"}`, `bytes` null when it can't be read).
pub(super) async fn server<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let mut body = json!(&*state.runtime.facts);
    body["database"] = blocking(move || {
        Ok(json!({"path": state.maintenance.path(), "bytes": state.maintenance.size()}))
    })
    .await?;
    Ok(Json(body))
}

/// Who has called since the server started, the connected ones first, and every device
/// with a token: `{"clients": [ClientInfo], "devices": [{"name", "created_at"}]}`.
pub(super) async fn clients<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let clients = state.runtime.clients.list();
    let devices = blocking(move || state.devices.list()).await?;
    let devices: Vec<Value> = devices
        .iter()
        .map(|d| json!({"name": d.name, "created_at": d.created_at}))
        .collect();
    Ok(Json(json!({"clients": clients, "devices": devices})))
}

/// The webhook loop's state, for `GET /status` and `GET /doctor`.
pub(super) fn webhooks<D>(state: &AppState<D>) -> Value {
    json!(state.runtime.health.webhooks())
}
