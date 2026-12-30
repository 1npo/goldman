//! `goldman link`: the Link page on this machine, and the subcommands that list,
//! import, remove, and (in the sandbox) break Items.
//!
//! The page is a small web app on `127.0.0.1` that drives Plaid Link in the browser.
//! It holds no Plaid secret and no access token: every call it makes goes to the
//! goldman server through the API, as this machine's device. It trusts nothing about
//! the network:
//!
//! - Every request's `Host` must be `127.0.0.1:<port>` or `localhost:<port>`, which
//!   defeats DNS rebinding.
//! - The page needs the per-run session key, from the printed URL (`?k=`) or the
//!   `HttpOnly` cookie the first visit sets. Every `/api/*` call must send it in the
//!   `X-Goldman-Key` header; a custom header also forces a CORS preflight, which the
//!   page never answers, so other sites cannot call it.

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};

use super::Ctx;
use super::output::{or_dash, table};
use super::write::segment;
use crate::client::Client;
use crate::error::{Error, Result};
use crate::protocol::LinkedView;
use crate::server::services::{LinkImport, LinkedItems};

const COOKIE: &str = "goldman_link";
const KEY_HEADER: &str = "x-goldman-key";
const PLAID_SCRIPT: &str = "https://cdn.plaid.com/link/v2/stable/link-initialize.js";
const TEMPLATE: &str = include_str!("../../templates/link/link.html");

// --- the subcommands -------------------------------------------------------------------------

/// `link`: serves the Link page on `127.0.0.1` until Ctrl-C.
pub(super) fn serve(ctx: &mut Ctx<'_, '_>, open: bool) -> Result<()> {
    let config = ctx.config()?;
    let client = ctx.client(&config)?;
    let linked: LinkedItems = client.get("/link/items")?;
    if let Some(notice) = client.take_notice() {
        let _ = writeln!(ctx.console.stderr, "{notice}");
    }
    let host = ctx.system.host;
    let port = config.link.port;
    let key = host.session_key();
    let url = format!("http://127.0.0.1:{port}/?k={key}");
    let page = page_router(client, key, port);
    host.serve(port, page, &mut || {
        ctx.print(&format!(
            "goldman link ({}) on {url}\n\
             From another machine: ssh -L {port}:127.0.0.1:{port} {}, then open the URL above.\n\
             Press Ctrl-C to stop.\n",
            linked.environment.to_uppercase(),
            host.hostname(),
        ));
        let _ = ctx.console.stdout.flush();
        if open && let Err(e) = host.open_browser(&url) {
            let _ = writeln!(ctx.console.stderr, "warning: cannot open a browser: {e}");
        }
    })?;
    ctx.print("\nStopped.\n");
    Ok(())
}

/// The accounts of an Item as one cell: `Checking (1234), Savings`.
fn accounts_cell(item: &LinkedView) -> String {
    if item.accounts.is_empty() {
        return "(not recorded)".to_owned();
    }
    let names: Vec<String> = item
        .accounts
        .iter()
        .map(|a| {
            let name = a
                .name
                .as_deref()
                .filter(|n| !n.is_empty())
                .unwrap_or(&a.account_id);
            match a.mask.as_deref().filter(|m| !m.is_empty()) {
                Some(mask) => format!("{name} ({mask})"),
                None => name.to_owned(),
            }
        })
        .collect();
    names.join(", ")
}

fn linked_cell(item: &LinkedView) -> String {
    item.linked
        .map_or_else(|| "-".to_owned(), |d| d.to_string())
}

fn institution_cell(item: &LinkedView) -> String {
    or_dash(item.institution_name.as_deref())
}

/// `link list`: the Items linked in the server's environment (never their tokens).
pub(super) fn list(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let linked: LinkedItems = ctx.call(|c| c.get("/link/items"))?;
    if linked.items.is_empty() {
        ctx.print(&format!(
            "No {} Items are linked. Run goldman link.\n",
            linked.environment
        ));
        return Ok(());
    }
    let rows: Vec<Vec<String>> = linked
        .items
        .iter()
        .map(|i| {
            vec![
                i.item_id.clone(),
                institution_cell(i),
                accounts_cell(i),
                linked_cell(i),
            ]
        })
        .collect();
    ctx.print(&table(
        &["ITEM", "INSTITUTION", "ACCOUNTS", "LINKED"],
        &rows,
        &[],
    ));
    Ok(())
}

/// `link import FILE`: the Items of a Plaid Quickstart `tokens.json` (or a goldman
/// token document) that the server's token store doesn't hold yet.
pub(super) fn import(ctx: &mut Ctx<'_, '_>, path: &Path, yes: bool) -> Result<()> {
    let config = ctx.config()?;
    let text = ctx.system.fs.read_to_string(path).map_err(|e| {
        Error::Client(format!(
            "Cannot read {}: {}",
            path.display(),
            crate::services::tokens::strerror(&e)
        ))
    })?;
    // Said here, naming the file, rather than by the server about "the upload".
    crate::services::tokens::parse_document(&text, &path.display().to_string())?;
    ctx.with_client(&config, |ctx, client| {
        let preview: LinkImport =
            client.upload("/link/import?dry_run=true", text.clone().into())?;
        if preview.skipped > 0 {
            ctx.print(&format!(
                "{} Item(s) already in the {}; skipping them.\n",
                preview.skipped, preview.location
            ));
        }
        if preview.new.is_empty() {
            ctx.print("Nothing to import.\n");
            return Ok(());
        }
        let rows: Vec<Vec<String>> = preview
            .new
            .iter()
            .map(|i| {
                vec![
                    i.item_id.clone(),
                    i.environment.clone(),
                    institution_cell(i),
                    linked_cell(i),
                ]
            })
            .collect();
        ctx.print(&table(
            &["ITEM", "ENVIRONMENT", "INSTITUTION", "LINKED"],
            &rows,
            &[],
        ));
        let question = format!(
            "Import these {} Item(s) into the {}?",
            preview.new.len(),
            preview.location
        );
        if !yes && !ctx.confirm(&question) {
            ctx.failed = true;
            return Ok(());
        }
        let done: LinkImport = client.upload("/link/import", text.into())?;
        ctx.print(&format!("Imported {} Item(s).\n", done.new.len()));
        if let Some(why) = &done.lookup_skipped {
            ctx.eprint(&format!("Skipped looking up account details: {why}\n"));
        }
        for warning in &done.warnings {
            ctx.eprint(&format!("{warning}\n"));
        }
        Ok(())
    })
}

/// `link remove ITEM_ID`: removes the Item at Plaid and from the token store.
pub(super) fn remove(ctx: &mut Ctx<'_, '_>, item_id: &str, yes: bool) -> Result<()> {
    let config = ctx.config()?;
    ctx.with_client(&config, |ctx, client| {
        let linked: LinkedItems = client.get("/link/items")?;
        let Some(item) = linked.items.iter().find(|i| i.item_id == item_id) else {
            return Err(Error::NotFound(format!(
                "No {} Item {item_id} (see goldman link list)",
                linked.environment
            )));
        };
        let name = item
            .institution_name
            .clone()
            .unwrap_or_else(|| "this Item".to_owned());
        let question =
            format!("Remove {name} ({item_id})? It is deleted at Plaid and cannot be undone.");
        if !yes && !ctx.confirm(&question) {
            ctx.failed = true;
            return Ok(());
        }
        client.delete::<Value>(&format!("/link/items/{}", segment(item_id)))?;
        ctx.print(&format!("Removed {name} ({item_id}).\n"));
        Ok(())
    })
}

/// `link reset-login ITEM_ID`: sandbox only, makes the Item need a new login.
pub(super) fn reset_login(ctx: &mut Ctx<'_, '_>, item_id: &str) -> Result<()> {
    ctx.call(|c| {
        c.post::<Value>(
            &format!("/link/items/{}/reset-login", segment(item_id)),
            &json!({}),
        )
    })?;
    ctx.print(&format!(
        "{item_id} now needs a new login. Use Fix login in goldman link or the app's Institutions.\n"
    ));
    Ok(())
}

// --- the page --------------------------------------------------------------------------------

struct Page {
    client: Client,
    key: String,
    port: u16,
}

/// The Link page's web app: it answers on `127.0.0.1:port` and `localhost:port` only,
/// to whoever holds `key`, and passes each call on to the server through `client`.
pub fn page_router(client: Client, key: String, port: u16) -> Router {
    let page = Arc::new(Page { client, key, port });
    Router::new()
        .route("/", get(index))
        .route("/api/link_token", post(link_token))
        .route("/api/duplicates", post(duplicates))
        .route("/api/exchange", post(exchange))
        .route("/api/update_done", post(update_done))
        .route("/api/remove", post(remove_item))
        .route("/api/status", post(status))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(page.clone(), guard))
        .layer(middleware::from_fn(harden))
        .with_state(page)
}

/// An error as the page reads it: `{"error": {"code", "message"}}`.
fn page_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        axum::Json(json!({"error": {"code": code, "message": message}})),
    )
        .into_response()
}

fn forbidden(message: &str) -> Response {
    page_error(StatusCode::FORBIDDEN, "FORBIDDEN", message)
}

async fn not_found() -> Response {
    page_error(StatusCode::NOT_FOUND, "NOT_FOUND", "No such page")
}

/// Compares in time that doesn't depend on where the texts differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// The value of `name` in a `k=v&...` query or a `k=v; ...` cookie header.
fn find<'a>(text: &'a str, separator: char, name: &str) -> Option<&'a str> {
    text.split(separator)
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

async fn guard(State(page): State<Arc<Page>>, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .to_lowercase();
    let port = page.port;
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        tracing::warn!("Refused a request for host {host:?}");
        return forbidden(&format!(
            "Wrong host. Open http://127.0.0.1:{port}/ (the tunnel must use the same port)."
        ));
    }
    let matches = |value: Option<&str>| value.is_some_and(|v| same(v, &page.key));
    if request.uri().path().starts_with("/api/") {
        let sent = request
            .headers()
            .get(KEY_HEADER)
            .and_then(|v| v.to_str().ok());
        if !matches(sent) {
            return forbidden("Missing or wrong session key");
        }
    } else {
        let in_url = request.uri().query().and_then(|q| find(q, '&', "k"));
        let in_cookie = request
            .headers()
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|c| find(c, ';', COOKIE));
        if !matches(in_url) && !matches(in_cookie) {
            return forbidden("Open the URL that goldman link printed (it has ?k=...).");
        }
    }
    next.run(request).await
}

async fn harden(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        ("referrer-policy", "no-referrer"),
        ("cache-control", "no-store"),
        ("x-frame-options", "DENY"),
        ("x-content-type-options", "nosniff"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

/// Calls the server off the async threads (the client blocks), and answers what it
/// answered: its JSON, or its error with the same status.
async fn forward(
    page: Arc<Page>,
    call: impl FnOnce(&Client) -> Result<Value> + Send + 'static,
) -> Response {
    let answer = tokio::task::spawn_blocking(move || call(&page.client)).await;
    match answer {
        Ok(Ok(value)) => axum::Json(value).into_response(),
        Ok(Err(Error::Api {
            status,
            code,
            message,
        })) => page_error(
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            &code,
            &message,
        ),
        Ok(Err(e)) => page_error(StatusCode::BAD_GATEWAY, "SERVER", &e.to_string()),
        Err(_) => page_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ERROR",
            "Something went wrong; see the terminal",
        ),
    }
}

/// The request body as a JSON object, or the page's 400.
fn object(body: &[u8]) -> std::result::Result<serde_json::Map<String, Value>, Response> {
    match serde_json::from_slice(body) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(page_error(
            StatusCode::BAD_REQUEST,
            "BAD_REQUEST",
            "The request body must be a JSON object",
        )),
    }
}

/// A non-empty string field, or the page's 400.
fn string(
    data: &serde_json::Map<String, Value>,
    key: &str,
) -> std::result::Result<String, Response> {
    match data.get(key) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()),
        _ => Err(page_error(
            StatusCode::BAD_REQUEST,
            "BAD_REQUEST",
            &format!("{key} must be a non-empty string"),
        )),
    }
}

async fn index(State(page): State<Arc<Page>>) -> Response {
    let linked = {
        let page = page.clone();
        tokio::task::spawn_blocking(move || page.client.get::<LinkedItems>("/link/items")).await
    };
    let linked = match linked {
        Ok(Ok(linked)) => linked,
        Ok(Err(e)) => return page_error(StatusCode::BAD_GATEWAY, "SERVER", &e.to_string()),
        Err(_) => {
            return page_error(StatusCode::INTERNAL_SERVER_ERROR, "ERROR", "Page failed");
        }
    };
    match render(&linked, &page.key) {
        Ok(html) => {
            let cookie = format!("{COOKIE}={}; HttpOnly; SameSite=Lax; Path=/", page.key);
            (
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
                    (header::SET_COOKIE, cookie),
                ],
                html,
            )
                .into_response()
        }
        Err(e) => {
            tracing::error!("The Link page did not render: {e}");
            page_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "ERROR",
                "The page did not render",
            )
        }
    }
}

/// The page, with the Items as the page may know them.
fn render(linked: &LinkedItems, key: &str) -> std::result::Result<String, minijinja::Error> {
    let items: Vec<Value> = linked
        .items
        .iter()
        .map(|i| {
            json!({
                "item_id": i.item_id,
                "institution_id": i.institution_id,
                "institution_name": i.institution_name.as_deref().filter(|n| !n.is_empty())
                    .unwrap_or("Unknown institution"),
                "accounts": i.accounts.iter().map(|a| json!({
                    "name": a.name.as_deref().filter(|n| !n.is_empty())
                        .or(a.official_name.as_deref().filter(|n| !n.is_empty()))
                        .unwrap_or(&a.account_id),
                    "mask": a.mask.as_deref().filter(|m| !m.is_empty()),
                    "type": a.subtype.as_deref().filter(|s| !s.is_empty())
                        .or(a.kind.as_deref().filter(|k| !k.is_empty())),
                })).collect::<Vec<_>>(),
                "linked": i.linked.map(|d| d.to_string()),
            })
        })
        .collect();
    let state = json!({"key": key, "environment": linked.environment, "items": items});
    let mut env = minijinja::Environment::new();
    env.add_template("link.html", TEMPLATE)?;
    env.get_template("link.html")?
        .render(minijinja::value::Serde(json!({
            "environment": linked.environment,
            "items": items,
            "state": script_json(&state),
            "plaid_script": PLAID_SCRIPT,
        })))
}

/// JSON that is safe inside a `<script>` element: `<`, `>`, and `&` escaped.
fn script_json(value: &Value) -> String {
    value
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

async fn link_token(State(page): State<Arc<Page>>, body: axum::body::Bytes) -> Response {
    let data = match object(&body) {
        Ok(data) => data,
        Err(e) => return e,
    };
    let item_id = match data.get("item_id") {
        None | Some(Value::Null) => None,
        Some(_) => match string(&data, "item_id") {
            Ok(id) => Some(id),
            Err(e) => return e,
        },
    };
    forward(page, move |c| {
        c.post("/link/token", &json!({"item_id": item_id}))
    })
    .await
}

async fn duplicates(State(page): State<Arc<Page>>, body: axum::body::Bytes) -> Response {
    let data = match object(&body) {
        Ok(data) => data,
        Err(e) => return e,
    };
    let metadata = data.get("metadata").cloned().unwrap_or_else(|| json!({}));
    forward(page, move |c| {
        c.post("/link/duplicates", &json!({"metadata": metadata}))
    })
    .await
}

async fn exchange(State(page): State<Arc<Page>>, body: axum::body::Bytes) -> Response {
    let data = match object(&body) {
        Ok(data) => data,
        Err(e) => return e,
    };
    if let Err(e) = string(&data, "public_token") {
        return e;
    }
    forward(page, move |c| {
        c.post("/link/exchange", &Value::Object(data))
    })
    .await
}

async fn update_done(State(page): State<Arc<Page>>, body: axum::body::Bytes) -> Response {
    let item_id = match object(&body).and_then(|d| string(&d, "item_id")) {
        Ok(id) => id,
        Err(e) => return e,
    };
    forward(page, move |c| {
        c.post("/link/update-done", &json!({"item_id": item_id}))
    })
    .await
}

async fn remove_item(State(page): State<Arc<Page>>, body: axum::body::Bytes) -> Response {
    let item_id = match object(&body).and_then(|d| string(&d, "item_id")) {
        Ok(id) => id,
        Err(e) => return e,
    };
    forward(page, move |c| {
        c.delete(&format!("/link/items/{}", segment(&item_id)))
    })
    .await
}

async fn status(State(page): State<Arc<Page>>) -> Response {
    forward(page, |c| c.get("/link/status")).await
}
