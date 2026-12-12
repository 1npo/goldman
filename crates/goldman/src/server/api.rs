//! The HTTP API under `/api/v1`: JSON in and out, a device token on every request,
//! and the same error shape everywhere.

use axum::extract::{Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::DeviceStore;
use crate::API_VERSION;
use crate::domain::budgets::budget_status;
use crate::domain::{Clock, PeriodKind};
use crate::error::Error;
use crate::storage::{Database, SqliteDb};
use jiff::civil::{Date, Weekday};
use std::sync::Arc;

/// The app version, sent as `X-Goldman-Version` on every response.
pub const VERSION_HEADER: &str = "x-goldman-version";
/// The API version, sent as `X-Goldman-Api-Version` on every response.
pub const API_VERSION_HEADER: &str = "x-goldman-api-version";

/// What every handler can reach.
#[derive(Clone)]
pub struct AppState {
    pub devices: DeviceStore,
    pub db: SqliteDb,
    pub clock: Arc<dyn Clock>,
    pub week_start: Weekday,
}

/// The device that made the request.
#[derive(Clone)]
struct Caller(String);

/// An error as the API reports it: `{"error": {"code": ..., "message": ...}}`.
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, message: &str) -> Self {
        Self {
            status,
            code,
            message: message.to_owned(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = json!({"error": {"code": self.code, "message": self.message}});
        (self.status, Json(body)).into_response()
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/v1/about", get(about))
        .route("/api/v1/budgets", get(budgets))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(state.clone(), authenticate))
        .layer(middleware::from_fn(add_version_headers))
        .with_state(state)
}

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound(m) => Self::new(StatusCode::NOT_FOUND, "not_found", &m),
            Error::Invalid(m) | Error::Budget(m) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", &m)
            }
            other => {
                tracing::error!("Request failed: {other}");
                internal()
            }
        }
    }
}

/// Runs `work` on a blocking thread: the database calls are synchronous.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> crate::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| internal())?
        .map_err(ApiError::from)
}

#[derive(Deserialize)]
struct BudgetsQuery {
    kind: Option<String>,
    date: Option<String>,
}

/// Each budget of one kind with its spend in the period holding `date`
/// (default: the current month, today).
async fn budgets(
    State(state): State<AppState>,
    Query(query): Query<BudgetsQuery>,
) -> Result<Json<Value>, ApiError> {
    let bad = |m: String| ApiError::new(StatusCode::BAD_REQUEST, "bad_request", &m);
    let kind = query
        .kind
        .as_deref()
        .map_or(Ok(PeriodKind::Month), str::parse)
        .map_err(|_| bad("kind must be day, week, month, quarter or year".to_owned()))?;
    let day = match &query.date {
        Some(text) => text
            .parse::<Date>()
            .map_err(|_| bad("date must be YYYY-MM-DD".to_owned()))?,
        None => state.clock.today(),
    };
    let statuses = blocking(move || {
        let tx = state.db.begin()?;
        budget_status(&tx, kind, day, state.week_start)
    })
    .await?;
    Ok(Json(Value::Array(
        statuses
            .into_iter()
            .map(|s| {
                json!({
                    "category": s.category.name,
                    "kind": s.budget.period_kind.as_str(),
                    "cap": s.budget.cap.map(|c| c.decimal()),
                    "spent": s.spent.decimal(),
                    "remaining": s.remaining.decimal(),
                    "fraction": s.fraction,
                })
            })
            .collect(),
    )))
}

async fn add_version_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        VERSION_HEADER,
        HeaderValue::from_static(env!("CARGO_PKG_VERSION")),
    );
    headers.insert(API_VERSION_HEADER, HeaderValue::from(API_VERSION));
    response
}

async fn authenticate(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let unauthorized = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "A valid device token is required",
        )
    };
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_owned)
        .ok_or_else(unauthorized)?;
    let devices = state.devices.clone();
    let device = tokio::task::spawn_blocking(move || devices.verify(&token))
        .await
        .map_err(|_| internal())?
        .map_err(|e| {
            tracing::error!("Cannot check the device token: {e}");
            internal()
        })?
        .ok_or_else(unauthorized)?;
    request.extensions_mut().insert(Caller(device));
    Ok(next.run(request).await)
}

fn internal() -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "The server could not handle the request",
    )
}

async fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "not_found", "No such endpoint")
}

/// Who is calling, and the versions on either side.
async fn about(Extension(Caller(device)): Extension<Caller>) -> Json<serde_json::Value> {
    Json(json!({
        "app_version": env!("CARGO_PKG_VERSION"),
        "api_version": API_VERSION,
        "device": device,
    }))
}
