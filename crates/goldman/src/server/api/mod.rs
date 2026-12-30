//! The HTTP API under `/api/v2`: JSON in and out, a device token on every request,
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
use super::clients::ClientId;
use crate::API_VERSION;
use crate::domain::Clock;
use crate::error::Error;
use crate::storage::Database;
use jiff::civil::Weekday;
use std::net::IpAddr;
use std::sync::Arc;

mod admin;
mod analytics;
mod budgets;
mod events;
mod links;
mod manage;
mod operations;
mod reference;
mod runtime;
mod transactions;

pub use admin::{BackedUp, Maintenance, Migrated, SqliteMaintenance};
pub use events::{Bus, Event};

/// The app version, sent as `X-Goldman-Version` on every response.
pub const VERSION_HEADER: &str = "x-goldman-version";
/// The API version, sent as `X-Goldman-Api-Version` on every response.
pub const API_VERSION_HEADER: &str = "x-goldman-api-version";
/// Sent on every response while something on the server needs the user's attention.
pub const WARNING_HEADER: &str = "x-goldman-warning";

/// A database the API can serve: any [`Database`] that can be shared across threads.
pub trait Store: Database + Clone + Send + Sync + 'static {}

impl<D: Database + Clone + Send + Sync + 'static> Store for D {}

/// What every handler can reach.
#[derive(Clone)]
pub struct AppState<D> {
    pub devices: DeviceStore,
    pub db: D,
    /// What the API does to the database's file: its path, migrating, backing up.
    pub maintenance: Arc<dyn Maintenance>,
    pub clock: Arc<dyn Clock>,
    pub week_start: Weekday,
    pub events: Bus,
    /// The job history, the log, the schedule, and the webhook loop's health.
    pub runtime: super::runtime::Runtime,
    /// What needs secrets and the outside world; `None` when the server has none.
    pub ops: Option<Arc<dyn super::services::Operations>>,
    /// The server's configuration as `config show` prints it, secrets redacted.
    pub config_text: Option<Arc<str>>,
}

/// The client that made the request.
#[derive(Clone)]
struct Caller(ClientId);

/// The device token the request came with: for the call that ends it, and for the streams,
/// which stay open after the request was checked.
#[derive(Clone)]
struct Access {
    devices: DeviceStore,
    token: String,
}

impl Access {
    /// Whether the token still works. When that can't be told, it doesn't.
    async fn holds(&self) -> bool {
        let access = self.clone();
        match tokio::task::spawn_blocking(move || access.devices.verify(&access.token)).await {
            Ok(Ok(device)) => device.is_some(),
            Ok(Err(e)) => {
                tracing::error!("Cannot check the device token: {e}");
                false
            }
            Err(_) => false,
        }
    }
}

/// The address a connection comes from; the listener adds it to each request.
#[derive(Clone, Copy)]
pub(super) struct Peer(pub IpAddr);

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

    pub(super) fn new(status: StatusCode, code: &'static str, message: &str) -> Self {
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

// One route per line: the length is the table's, not complexity.
#[allow(clippy::too_many_lines)]
pub fn router<D: Store>(state: AppState<D>) -> Router {
    Router::new()
        .route("/api/v2/about", get(about))
        .route(
            "/api/v2/devices/self",
            axum::routing::delete(revoke_self::<D>),
        )
        .route(
            "/api/v2/budgets",
            get(budgets::list::<D>).put(budgets::set::<D>),
        )
        .route("/api/v2/budgets/plan", get(budgets::plan::<D>))
        .route("/api/v2/budgets/end", post(budgets::end::<D>))
        .route(
            "/api/v2/paydays",
            get(budgets::paydays::<D>).put(budgets::set_paydays::<D>),
        )
        .route("/api/v2/period", get(budgets::period::<D>))
        .route("/api/v2/events", get(events::stream::<D>))
        .route("/api/v2/jobs", get(runtime::jobs::<D>))
        .route("/api/v2/logs", get(runtime::logs::<D>))
        .route("/api/v2/logs/stream", get(runtime::follow_logs::<D>))
        .route("/api/v2/server", get(runtime::server::<D>))
        .route("/api/v2/clients", get(runtime::clients::<D>))
        .route(
            "/api/v2/schedule",
            get(runtime::schedule::<D>).put(runtime::set_schedule::<D>),
        )
        .route("/api/v2/sync", post(operations::sync::<D>))
        .route("/api/v2/email/test", post(operations::email_test::<D>))
        .route("/api/v2/reports/send", post(operations::send_report::<D>))
        .route("/api/v2/alerts/check", post(operations::check_alerts::<D>))
        .route("/api/v2/alerts/test", post(operations::alerts_test::<D>))
        .route("/api/v2/classify", post(operations::classify::<D>))
        .route(
            "/api/v2/classify/selected",
            post(operations::classify_selected::<D>),
        )
        .route(
            "/api/v2/classify/selected/preview",
            post(operations::preview_selected::<D>),
        )
        .route(
            "/api/v2/classify/progress",
            get(operations::classify_progress::<D>),
        )
        .route(
            "/api/v2/classify/preview",
            post(operations::preview_classify::<D>),
        )
        .route("/api/v2/link/token", post(operations::link_token::<D>))
        .route(
            "/api/v2/link/exchange",
            post(operations::link_exchange::<D>),
        )
        .route("/api/v2/items/webhook", post(operations::set_webhooks::<D>))
        .route(
            "/api/v2/items/{id}/fire-webhook",
            post(operations::fire_webhook::<D>),
        )
        .route("/api/v2/recurring", get(operations::recurring::<D>))
        .route("/api/v2/doctor", get(operations::doctor::<D>))
        .route("/api/v2/link/items", get(operations::link_items::<D>))
        .route(
            "/api/v2/link/items/{id}",
            axum::routing::delete(operations::link_remove::<D>),
        )
        .route(
            "/api/v2/link/items/{id}/reset-login",
            post(operations::link_reset_login::<D>),
        )
        .route(
            "/api/v2/link/duplicates",
            post(operations::link_duplicates::<D>),
        )
        .route(
            "/api/v2/link/update-done",
            post(operations::link_update_done::<D>),
        )
        .route("/api/v2/link/status", get(operations::link_status::<D>))
        .route("/api/v2/link/import", post(operations::link_import::<D>))
        .route("/api/v2/accounts", get(reference::accounts::<D>))
        .route("/api/v2/items", get(reference::items::<D>))
        .route("/api/v2/status", get(reference::status::<D>))
        .route(
            "/api/v2/categories",
            get(reference::categories::<D>).post(manage::add_category::<D>),
        )
        .route(
            "/api/v2/categories/init",
            post(manage::init_categories::<D>),
        )
        .route(
            "/api/v2/categories/rename",
            post(manage::rename_category::<D>),
        )
        .route(
            "/api/v2/categories/archive",
            post(manage::archive_category::<D>),
        )
        .route(
            "/api/v2/categories/contribution",
            post(manage::contribution::<D>),
        )
        .route(
            "/api/v2/categories/restore",
            post(manage::restore_category::<D>),
        )
        .route(
            "/api/v2/transaction-categories",
            get(reference::transaction_categories::<D>).post(manage::add_transaction_category::<D>),
        )
        .route(
            "/api/v2/transaction-categories/assign",
            post(manage::assign_transaction_category::<D>),
        )
        .route(
            "/api/v2/transaction-categories/describe",
            post(manage::describe_transaction_category::<D>),
        )
        .route(
            "/api/v2/transaction-categories/rename",
            post(manage::rename_transaction_category::<D>),
        )
        .route(
            "/api/v2/transaction-categories/archive",
            post(manage::archive_transaction_category::<D>),
        )
        .route(
            "/api/v2/transaction-categories/restore",
            post(manage::restore_transaction_category::<D>),
        )
        .route(
            "/api/v2/rules",
            get(manage::rules::<D>).post(manage::add_rule::<D>),
        )
        .route("/api/v2/rules/init", post(manage::init_rules::<D>))
        .route("/api/v2/rules/preview", post(manage::preview_rule::<D>))
        .route(
            "/api/v2/rules/{id}",
            axum::routing::put(manage::edit_rule::<D>).delete(manage::delete_rule::<D>),
        )
        .route("/api/v2/rules/{id}/apply", post(manage::apply_rule::<D>))
        .route("/api/v2/rules/{id}/enable", post(manage::enable_rule::<D>))
        .route(
            "/api/v2/rules/{id}/disable",
            post(manage::disable_rule::<D>),
        )
        .route("/api/v2/budgets/history", get(budgets::history::<D>))
        .route("/api/v2/budgets/current", get(budgets::current::<D>))
        .route("/api/v2/rules/test", post(manage::test_rules::<D>))
        .route("/api/v2/review", get(reference::review::<D>))
        .route(
            "/api/v2/reports/preview",
            get(analytics::report_preview::<D>),
        )
        .route("/api/v2/reports", get(analytics::report::<D>))
        .route("/api/v2/reconcile", post(admin::reconcile::<D>))
        .route(
            "/api/v2/import/amazon",
            post(admin::import_amazon::<D>).layer(axum::extract::DefaultBodyLimit::max(256 << 20)),
        )
        .route("/api/v2/alerts", get(admin::alerts::<D>))
        .route("/api/v2/db/path", get(admin::path::<D>))
        .route("/api/v2/config", get(admin::config::<D>))
        .route("/api/v2/db/migrate", post(admin::migrate::<D>))
        .route("/api/v2/db/backup", post(admin::backup::<D>))
        .route("/api/v2/db/query", post(admin::query::<D>))
        .route("/api/v2/db/download", get(admin::download::<D>))
        .route("/api/v2/analytics", get(analytics::analytics::<D>))
        .route("/api/v2/balances", get(analytics::balances::<D>))
        .route("/api/v2/transactions", get(transactions::list::<D>))
        .route("/api/v2/transactions/{id}/linked", get(links::linked::<D>))
        .route(
            "/api/v2/transactions/{id}/refund-candidates",
            get(links::refund_candidates::<D>),
        )
        .route(
            "/api/v2/transactions/{id}/refund",
            axum::routing::put(links::link_refund::<D>).delete(links::unlink_refund::<D>),
        )
        .route(
            "/api/v2/transactions/{id}/link-candidates",
            get(links::candidates::<D>),
        )
        .route(
            "/api/v2/transactions/{id}/link",
            axum::routing::put(links::link::<D>).delete(links::unlink::<D>),
        )
        .route(
            "/api/v2/transactions/{id}/rule-options",
            get(links::rule_options::<D>),
        )
        .route(
            "/api/v2/transactions/category",
            axum::routing::put(links::recategorize_many::<D>),
        )
        .route(
            "/api/v2/transactions/category/undo",
            post(links::undo_recategorize::<D>),
        )
        .route(
            "/api/v2/transactions/{id}/category",
            axum::routing::put(links::recategorize::<D>),
        )
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            authenticate::<D>,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            add_version_headers::<D>,
        ))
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

/// The alerts a change caused: the server sends them as soon as the change is made.
/// `None` without a mailer (no operations), or when checking failed (logged).
pub(super) async fn alerts_after(
    ops: Option<Arc<dyn super::services::Operations>>,
) -> Result<Option<super::services::AlertReport>, ApiError> {
    let Some(ops) = ops else { return Ok(None) };
    blocking(move || {
        Ok(ops
            .check_alerts(false)
            .inspect_err(|e| tracing::error!("Checking alerts failed: {e}"))
            .ok())
    })
    .await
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

/// The versions on every response, and a warning when something on the server needs
/// attention (the webhook loop is failing), which clients show to the user.
async fn add_version_headers<D: Store>(
    State(state): State<AppState<D>>,
    request: Request,
    next: Next,
) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    if let Some(warning) = state.runtime.health.warning()
        && let Ok(value) = HeaderValue::from_str(&warning.replace(['\r', '\n'], " "))
    {
        headers.insert(WARNING_HEADER, value);
    }
    headers.insert(
        VERSION_HEADER,
        HeaderValue::from_static(env!("CARGO_PKG_VERSION")),
    );
    headers.insert(API_VERSION_HEADER, HeaderValue::from(API_VERSION));
    response
}

async fn authenticate<D: Store>(
    State(state): State<AppState<D>>,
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
    let access = Access {
        devices: devices.clone(),
        token: token.clone(),
    };
    let device = tokio::task::spawn_blocking(move || devices.verify(&token))
        .await
        .map_err(|_| internal())?
        .map_err(|e| {
            tracing::error!("Cannot check the device token: {e}");
            internal()
        })?
        .ok_or_else(unauthorized)?;
    let agent = request
        .headers()
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let address = request.extensions().get::<Peer>().map(|p| p.0);
    let who = ClientId::new(device, address, agent);
    state
        .runtime
        .clients
        .seen(&who, state.clock.now().timestamp());
    request.extensions_mut().insert(Caller(who));
    request.extensions_mut().insert(access);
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
async fn about(Extension(Caller(who)): Extension<Caller>) -> Json<serde_json::Value> {
    Json(json!({
        "app_version": env!("CARGO_PKG_VERSION"),
        "api_version": API_VERSION,
        "device": who.device,
    }))
}

/// `DELETE /devices/self`: ends the caller's own token, as a client that disconnects or
/// pairs with another server does. No other token is touched.
async fn revoke_self<D: Store>(
    State(state): State<AppState<D>>,
    Extension(Caller(who)): Extension<Caller>,
    Extension(Access { token, .. }): Extension<Access>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let devices = state.devices.clone();
    blocking(move || devices.revoke_token(&token)).await?;
    tracing::info!("Device '{}' revoked its own token", who.device);
    // Who holds a token is part of `GET /clients`.
    state.events.send(Event::ClientsChanged);
    Ok(Json(json!({"device": who.device})))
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
