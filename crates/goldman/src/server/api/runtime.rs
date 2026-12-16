//! The server about itself: the job history, the log, the schedule, and the health of
//! the webhook loop.

use axum::Json;
use axum::extract::State;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Body, Event, Params, Store, blocking};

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
}

/// The server's log, oldest first: `{"entries": [{"time", "level", "message"}]}`.
pub(super) async fn logs<D: Store>(
    State(state): State<AppState<D>>,
    Params(query): Params<LogsQuery>,
) -> Result<Json<Value>, ApiError> {
    let level = query
        .level
        .unwrap_or_else(|| "INFO".to_owned())
        .to_uppercase();
    if !["ERROR", "WARNING", "INFO", "DEBUG"].contains(&level.as_str()) {
        return Err(ApiError::bad_request(
            "level must be ERROR, WARNING, INFO, or DEBUG",
        ));
    }
    let limit = query.limit.unwrap_or(100).min(5000);
    let Some(book) = state.runtime.log.clone() else {
        return Ok(Json(json!({"entries": []})));
    };
    let entries = blocking(move || Ok(book.query(limit, &level, query.since))).await?;
    Ok(Json(json!({"entries": entries})))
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

/// The webhook loop's state, for `GET /status` and `GET /doctor`.
pub(super) fn webhooks<D>(state: &AppState<D>) -> Value {
    json!(state.runtime.health.webhooks())
}
