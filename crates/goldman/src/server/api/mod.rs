//! The HTTP API under `/api/v1`: JSON in and out, a device token on every request,
//! and the same error shape everywhere.

use axum::extract::{FromRequest, FromRequestParts, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::de::DeserializeOwned;
use serde_json::json;

use super::DeviceStore;
use crate::API_VERSION;
use crate::domain::Clock;
use crate::error::Error;
use crate::storage::SqliteDb;
use jiff::civil::Weekday;
use std::sync::Arc;

mod admin;
mod analytics;
mod budgets;
mod events;
mod links;
mod manage;
mod operations;
mod reference;
mod transactions;

pub use events::{Bus, Event};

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
    pub events: Bus,
    pub history: super::schedule::History,
    /// What needs secrets and the outside world; `None` when the server has none.
    pub ops: Option<Arc<dyn super::services::Operations>>,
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
    pub(super) fn bad_request(message: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }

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
        .route("/api/v1/budgets", get(budgets::list).put(budgets::set))
        .route("/api/v1/budgets/end", post(budgets::end))
        .route("/api/v1/events", get(events::stream))
        .route("/api/v1/jobs", get(admin::jobs))
        .route("/api/v1/sync", post(operations::sync))
        .route("/api/v1/email/test", post(operations::email_test))
        .route("/api/v1/reports/send", post(operations::send_report))
        .route("/api/v1/alerts/check", post(operations::check_alerts))
        .route("/api/v1/alerts/test", post(operations::alerts_test))
        .route("/api/v1/classify", post(operations::classify))
        .route("/api/v1/link/token", post(operations::link_token))
        .route("/api/v1/link/exchange", post(operations::link_exchange))
        .route("/api/v1/items/webhook", post(operations::set_webhooks))
        .route(
            "/api/v1/items/{id}/fire-webhook",
            post(operations::fire_webhook),
        )
        .route("/api/v1/recurring", get(operations::recurring))
        .route("/api/v1/doctor", get(operations::doctor))
        .route("/api/v1/accounts", get(reference::accounts))
        .route("/api/v1/items", get(reference::items))
        .route("/api/v1/status", get(reference::status))
        .route(
            "/api/v1/categories",
            get(reference::categories).post(manage::add_category),
        )
        .route("/api/v1/categories/init", post(manage::init_categories))
        .route("/api/v1/categories/rename", post(manage::rename_category))
        .route("/api/v1/categories/archive", post(manage::archive_category))
        .route(
            "/api/v1/transaction-categories",
            get(reference::transaction_categories).post(manage::add_transaction_category),
        )
        .route(
            "/api/v1/transaction-categories/assign",
            post(manage::assign_transaction_category),
        )
        .route(
            "/api/v1/transaction-categories/describe",
            post(manage::describe_transaction_category),
        )
        .route(
            "/api/v1/transaction-categories/rename",
            post(manage::rename_transaction_category),
        )
        .route(
            "/api/v1/transaction-categories/archive",
            post(manage::archive_transaction_category),
        )
        .route("/api/v1/rules", get(manage::rules).post(manage::add_rule))
        .route("/api/v1/rules/{id}/enable", post(manage::enable_rule))
        .route("/api/v1/rules/{id}/disable", post(manage::disable_rule))
        .route("/api/v1/budgets/history", get(budgets::history))
        .route("/api/v1/reports", get(analytics::report))
        .route("/api/v1/reconcile", post(admin::reconcile))
        .route(
            "/api/v1/import/amazon",
            post(admin::import_amazon).layer(axum::extract::DefaultBodyLimit::max(256 << 20)),
        )
        .route("/api/v1/alerts", get(admin::alerts))
        .route("/api/v1/db/path", get(admin::path))
        .route("/api/v1/db/migrate", post(admin::migrate))
        .route("/api/v1/db/backup", post(admin::backup))
        .route("/api/v1/analytics", get(analytics::analytics))
        .route("/api/v1/balances", get(analytics::balances))
        .route("/api/v1/transactions", get(transactions::list))
        .route("/api/v1/transactions/{id}/linked", get(links::linked))
        .route(
            "/api/v1/transactions/{id}/link-candidates",
            get(links::candidates),
        )
        .route(
            "/api/v1/transactions/{id}/link",
            axum::routing::put(links::link).delete(links::unlink),
        )
        .route(
            "/api/v1/transactions/{id}/rule-options",
            get(links::rule_options),
        )
        .route(
            "/api/v1/transactions/{id}/category",
            axum::routing::put(links::recategorize),
        )
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(state.clone(), authenticate))
        .layer(middleware::from_fn(add_version_headers))
        .with_state(state)
}

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound(m) => Self::new(StatusCode::NOT_FOUND, "not_found", &m),
            Error::Duplicate(m) => Self::new(StatusCode::CONFLICT, "duplicate", &m),
            Error::Invalid(m)
            | Error::Budget(m)
            | Error::Rule(m)
            | Error::InvalidAmount(m)
            | Error::ExportFormat(m) => Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", &m),
            Error::Config(m) => Self::new(StatusCode::UNPROCESSABLE_ENTITY, "not_configured", &m),
            Error::Secret(m) | Error::TokenStore(m) => {
                Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &m)
            }
            Error::Plaid(e) => Self::new(StatusCode::BAD_GATEWAY, "plaid", &e.to_string()),
            Error::Notifier(e) => Self::new(StatusCode::BAD_GATEWAY, "email", &e.to_string()),
            other => {
                tracing::error!("Request failed: {other}");
                internal()
            }
        }
    }
}

/// Runs `work` on a blocking thread: the database calls are synchronous.
pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> crate::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| internal())?
        .map_err(ApiError::from)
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

pub(super) fn internal() -> ApiError {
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

/// A JSON request body; a bad one is a `bad_request` in the API's error shape.
pub(super) struct Body<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        Json::<T>::from_request(request, state)
            .await
            .map(|Json(v)| Self(v))
            .map_err(|e| ApiError::bad_request(&e.body_text()))
    }
}

/// Query parameters; a bad one is a `bad_request` in the API's error shape.
pub(super) struct Params<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Params<T> {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, ApiError> {
        axum::extract::Query::<T>::from_request_parts(parts, state)
            .await
            .map(|axum::extract::Query(v)| Self(v))
            .map_err(|e| ApiError::bad_request(&e.body_text()))
    }
}
