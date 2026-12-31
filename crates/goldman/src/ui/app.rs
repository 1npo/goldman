//! The Tauri side of the app: the main window, a command for each [`Bridge`] method, a
//! thread that follows the server's event stream and forwards it to the window, and
//! the Link window ([`LinkFlow`]).
//!
//! Each window may call only its own commands (`build.rs` lists them all;
//! `capabilities/` grants them per window). The Link window runs Plaid's script, so it
//! gets the Link session's commands and nothing else, and the bank sites Plaid opens
//! for an OAuth login get a plain pop-up window with no commands at all.
//!
//! Events sent to the webview:
//! - `server-event` `{"name"}`: something changed on the server (`budget_changed`,
//!   `job_finished`, …) or the stream (re)started (`hello`); refetch what is shown.
//! - `connection` `{"state", "message"?}`: `live`, `lost` (retrying), or `none`
//!   (not connected). The `connection` command answers the latest, for a page that
//!   loads after it was sent.
//! - `log-lines` [`LogLines`]: more of the log the page follows (`follow_log`).
//! - `link-finished` [`Finished`]: the Link window closed; what it did.
//! - `amazon-drag` [`Drag`]: files are dragged over the main window, or dropped on it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::Serialize;
use serde_json::Value;
use tauri::ipc::{InvokeBody, Request};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};

use super::bridge::{
    Answer, AutoHoursState, Bridge, Connected, Details, Discovered, Documents, Probe, UiError,
    UiResult,
};
use super::keys::Bindings;
use super::link::{Finished, LinkFlow, Start, Step};
use super::session::Session;
use crate::client::NetworkRemote;
use crate::config::{AutoHours, Env, Theme};
use crate::domain::orders::OrderKind;
use crate::error::{Error, Result};
use crate::logging::{LogBook, LogEntry, NewEntries, RecentLog};
use crate::system::OsFs;

/// The main window's label in `capabilities/main.json`.
const WINDOW: &str = "main";

/// The Link window's label in `capabilities/link.json`.
const LINK_WINDOW: &str = "link";

/// What the commands share: the bridge, and which event follower is current.
struct App {
    bridge: Arc<Bridge>,
    /// Bumped when the connection changes; a follower of an older one stops.
    generation: Arc<AtomicU64>,
    /// The event stream's state as last told, for a page that asks before it hears.
    connection: Arc<Mutex<Connection>>,
    link: Arc<LinkFlow>,
    /// This app's log since it started, for the System page.
    log: Arc<LogBook>,
    /// Which log follower is current, as the page numbered it; the others stop.
    log_follower: Arc<AtomicU64>,
}

/// How many lines of its own log the app keeps.
const LOG_LINES: usize = 2000;

/// Opens the app and returns when its window closes.
pub fn run(config_path: Option<PathBuf>, env: Env, system_zone: String) -> Result<()> {
    #[cfg(windows)]
    super::console::close_own_console();
    let book = Arc::new(LogBook::new(Box::new(RecentLog::new(LOG_LINES))));
    crate::logging::keep_in(Arc::clone(&book));
    tracing::info!("goldman {} started", env!("CARGO_PKG_VERSION"));
    let bridge = Arc::new(Bridge::new(
        config_path,
        env,
        system_zone,
        Arc::new(OsFs),
        Arc::new(NetworkRemote("app")),
    ));
    let app = App {
        bridge,
        generation: Arc::new(AtomicU64::new(0)),
        connection: Arc::new(Mutex::new(Connection {
            state: "connecting",
            message: None,
        })),
        link: Arc::new(LinkFlow::new()),
        log: book,
        log_follower: Arc::new(AtomicU64::new(0)),
    };
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            state,
            details,
            follow_log,
            browse,
            probe,
            connect,
            disconnect,
            call,
            set_theme,
            set_auto_hours,
            keybindings,
            bind,
            reset_keys,
            connection,
            ready,
            quit,
            log,
            open_link,
            open_repository,
            documents,
            link_start,
            link_succeeded,
            link_choose,
            link_exited,
            amazon_read,
            amazon_read_dropped,
            amazon_import,
            amazon_discard
        ])
        .setup(|tauri_app| {
            let window =
                WebviewWindowBuilder::new(tauri_app, WINDOW, WebviewUrl::App("index.html".into()))
                    .title(concat!("goldman ", env!("CARGO_PKG_VERSION")))
                    .inner_size(1280.0, 820.0)
                    .min_inner_size(880.0, 560.0)
                    // The page draws the title bar (ui/js/titlebar.js). The title above
                    // still names the window in the taskbar.
                    .decorations(false)
                    // Shown by `ready` once the page has its theme, so it doesn't flash white;
                    // after a few seconds anyway, should the page fail.
                    .visible(false)
                    .on_new_window(|_, _| NewWindowResponse::Deny)
                    .build()?;
            forward_drops(&window, Arc::clone(&app.bridge));
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(4));
                let _ = window.show();
            });
            follow(tauri_app.handle(), &app);
            tauri_app.manage(app);
            Ok(())
        })
        .run(tauri::generate_context!())
        .map_err(|e| Error::Client(format!("The app failed: {e}")))
}

/// Runs `work` on a blocking thread, so a slow server doesn't freeze the window.
async fn blocking<T: Send + 'static>(
    app: &State<'_, App>,
    work: impl FnOnce(&Bridge) -> UiResult<T> + Send + 'static,
) -> UiResult<T> {
    let bridge = Arc::clone(&app.bridge);
    tauri::async_runtime::spawn_blocking(move || work(&bridge))
        .await
        .map_err(|e| UiError::from(Error::Client(format!("The app's worker failed: {e}"))))?
}

#[tauri::command]
async fn state(app: State<'_, App>) -> UiResult<super::bridge::State> {
    blocking(&app, Bridge::state).await
}

#[tauri::command]
async fn details(app: State<'_, App>) -> UiResult<Details> {
    let webview = tauri::webview_version().ok();
    blocking(&app, move |b| b.details(webview)).await
}

/// More of the log that follower `id` reads.
#[derive(Clone, Serialize)]
struct LogLines {
    id: u64,
    /// `start` (all there is so far, in place of what was shown), `lines` (more), `lost`
    /// (the server is gone; tried again), or `failed` (not tried again).
    kind: &'static str,
    entries: Vec<LogEntry>,
    missed: u64,
    message: Option<String>,
}

/// Sends the page `source`'s log (`client` or `server`) as it is written, as `log-lines`
/// events numbered `id`, until it follows another. An empty `source` only stops.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their arguments by value"
)]
fn follow_log(
    handle: AppHandle,
    app: State<'_, App>,
    id: u64,
    source: String,
    level: String,
    limit: usize,
) {
    app.log_follower.store(id, Ordering::SeqCst);
    let current = Arc::clone(&app.log_follower);
    let more = move |kind, new: NewEntries, error: Option<UiError>| {
        let on = current.load(Ordering::SeqCst) == id;
        // Nothing new: only whether to go on.
        let quiet = kind == "lines" && new.is_empty();
        if on && !quiet {
            let _ = handle.emit(
                "log-lines",
                LogLines {
                    id,
                    kind,
                    entries: new.entries,
                    missed: new.missed,
                    message: error.map(|e| e.message),
                },
            );
        }
        on
    };
    let name = "goldman-log".to_owned();
    let thread = std::thread::Builder::new().name(name);
    // The server's log stream ends once the page follows another, even while it is quiet.
    let wanted = {
        let current = Arc::clone(&app.log_follower);
        move || current.load(Ordering::SeqCst) == id
    };
    let started = match source.as_str() {
        "client" => {
            let book = Arc::clone(&app.log);
            thread.spawn(move || follow_own_log(&book, &level, limit, more))
        }
        "server" => {
            let bridge = Arc::clone(&app.bridge);
            thread.spawn(move || follow_server_log(&bridge, &level, limit, wanted, more))
        }
        _ => return,
    };
    started.expect("spawn the log follower");
}

/// `more` sends what is new to the page, and answers whether the page still wants it.
fn follow_own_log(
    book: &LogBook,
    level: &str,
    limit: usize,
    more: impl Fn(&'static str, NewEntries, Option<UiError>) -> bool,
) {
    let (entries, mut tail) = book.follow(limit, level);
    let mut on = more("start", NewEntries { entries, missed: 0 }, None);
    while on {
        std::thread::sleep(Duration::from_millis(100));
        on = more("lines", tail.take(), None);
    }
}

fn follow_server_log(
    bridge: &Bridge,
    level: &str,
    limit: usize,
    wanted: impl Fn() -> bool + Clone + Send + 'static,
    more: impl Fn(&'static str, NewEntries, Option<UiError>) -> bool,
) {
    let mut delay = Duration::from_secs(1);
    loop {
        let why = match bridge.follow_logs(level, limit) {
            // Refused, or not connected: trying again would not change it.
            Err(e) if e.kind != "unreachable" => {
                more("failed", NewEntries::default(), Some(e));
                return;
            }
            Err(e) => Some(e),
            Ok(stream) => {
                for event in stream.only_while(wanted.clone()) {
                    let Ok(event) = event else { break };
                    let Ok(new) = serde_json::from_str(&event.data) else {
                        continue;
                    };
                    let kind = if event.name == "start" {
                        "start"
                    } else {
                        "lines"
                    };
                    if !more(kind, new, None) {
                        return;
                    }
                    delay = Duration::from_secs(1);
                }
                None
            }
        };
        if !more("lost", NewEntries::default(), why) {
            return;
        }
        std::thread::sleep(delay);
        delay = (delay * 2).min(Duration::from_secs(30));
    }
}

#[tauri::command]
async fn browse(app: State<'_, App>) -> UiResult<Vec<Discovered>> {
    blocking(&app, Bridge::browse).await
}

#[tauri::command]
async fn probe(app: State<'_, App>, url: String) -> UiResult<Probe> {
    blocking(&app, move |b| b.probe(&url)).await
}

#[tauri::command]
async fn connect(
    handle: AppHandle,
    app: State<'_, App>,
    url: String,
    fingerprint: String,
    token: String,
) -> UiResult<Connected> {
    let connected = blocking(&app, move |b| b.connect(&url, &fingerprint, &token)).await?;
    follow(&handle, &app);
    Ok(connected)
}

/// Ends the connection (see [`Bridge::disconnect`]), and then stops following the server:
/// the new follower finds no connection and says so, and the old one's stream is dropped.
#[tauri::command]
async fn disconnect(handle: AppHandle, app: State<'_, App>, local_only: bool) -> UiResult<()> {
    blocking(&app, move |b| b.disconnect(local_only)).await?;
    follow(&handle, &app);
    Ok(())
}

#[tauri::command]
async fn call(
    app: State<'_, App>,
    method: String,
    path: String,
    body: Option<Value>,
) -> UiResult<Answer> {
    blocking(&app, move |b| b.call(&method, &path, body.as_ref())).await
}

#[tauri::command]
async fn set_auto_hours(
    app: State<'_, App>,
    day: String,
    dusk: String,
    night: String,
) -> UiResult<()> {
    blocking(&app, move |b| b.set_auto_hours(&day, &dusk, &night)).await
}

#[tauri::command]
async fn set_theme(app: State<'_, App>, theme: String) -> UiResult<()> {
    blocking(&app, move |b| b.set_theme(&theme)).await
}

#[tauri::command]
async fn keybindings(app: State<'_, App>) -> UiResult<Bindings> {
    blocking(&app, Bridge::keybindings).await
}

#[tauri::command]
async fn bind(app: State<'_, App>, id: String, keys: Vec<String>) -> UiResult<Bindings> {
    blocking(&app, move |b| b.bind(&id, &keys)).await
}

#[tauri::command]
async fn reset_keys(app: State<'_, App>, id: Option<String>) -> UiResult<Bindings> {
    blocking(&app, move |b| b.reset_keys(id.as_deref())).await
}

/// The event stream's state: `connecting`, `live`, `lost`, or `none`.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
fn connection(app: State<'_, App>) -> Connection {
    app.connection.lock().expect("connection lock").clone()
}

/// The page has drawn itself: show the window.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands the handle by value"
)]
fn ready(handle: AppHandle) {
    if let Some(window) = handle.get_webview_window(WINDOW) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands the handle by value"
)]
fn quit(handle: AppHandle) {
    handle.exit(0);
}

/// Opens the project's page, from About, in the system's browser. The page gives no
/// address, so it can open no other.
#[tauri::command]
fn open_repository() -> UiResult<()> {
    crate::system::browser::open(env!("CARGO_PKG_REPOSITORY"))
        .map_err(|e| UiError::from(Error::Client(format!("Cannot open the browser: {e}"))))
}

/// The license and the changelog, for About.
#[tauri::command]
fn documents() -> Documents {
    super::bridge::documents()
}

/// A JavaScript error or warning from the page, into the log (stderr).
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their arguments by value"
)]
fn log(level: String, message: String) {
    if level == "error" {
        tracing::error!("ui: {message}");
    } else {
        tracing::warn!("ui: {message}");
    }
}

/// Opens the Link window, for a new Item or to fix `item_id`'s login; the main
/// window hears how it went as `link-finished`.
#[tauri::command]
async fn open_link(
    handle: AppHandle,
    app: State<'_, App>,
    item_id: Option<String>,
) -> UiResult<()> {
    if let Some(window) = handle.get_webview_window(LINK_WINDOW) {
        let _ = window.set_focus();
        return Err(UiError::new("invalid", "Link is already open."));
    }
    let link = Arc::clone(&app.link);
    let fixing = item_id.is_some();
    blocking(&app, move |b| link.open(b, item_id.as_deref())).await?;
    if let Err(e) = link_window(&handle, &app.link, fixing) {
        app.link.cancel();
        return Err(UiError::new(
            "invalid",
            format!("Cannot open the Link window: {e}"),
        ));
    }
    Ok(())
}

/// The Link window: `link.html` over the main window, its pop-ups (a bank's OAuth
/// login) in windows of their own.
fn link_window(handle: &AppHandle, link: &Arc<LinkFlow>, fixing: bool) -> tauri::Result<()> {
    static POPUPS: AtomicUsize = AtomicUsize::new(0);
    let opener = handle.clone();
    let mut builder =
        WebviewWindowBuilder::new(handle, LINK_WINDOW, WebviewUrl::App("link.html".into()))
            .title(if fixing {
                "Fix a login – goldman"
            } else {
                "Link an account – goldman"
            })
            .inner_size(520.0, 820.0)
            .min_inner_size(420.0, 680.0)
            .center()
            .on_new_window(move |url, features| {
                let label = format!("oauth-{}", POPUPS.fetch_add(1, Ordering::SeqCst));
                tracing::info!("Link opened a pop-up for {}", url.host_str().unwrap_or("?"));
                match WebviewWindowBuilder::new(
                    &opener,
                    label,
                    WebviewUrl::External("about:blank".parse().expect("about:blank")),
                )
                .window_features(features)
                .title("Bank login – goldman")
                .on_document_title_changed(|window, title| {
                    let _ = window.set_title(&title);
                })
                .build()
                {
                    Ok(window) => NewWindowResponse::Create { window },
                    Err(e) => {
                        tracing::error!("Cannot open Link's pop-up: {e}");
                        NewWindowResponse::Deny
                    }
                }
            });
    if let Some(main) = handle.get_webview_window(WINDOW) {
        builder = builder.parent(&main)?;
    }
    let window = builder.build()?;
    let link = Arc::clone(link);
    let events = handle.clone();
    window.on_window_event(move |event| {
        // Closed by the user before Link finished: the session ends with nothing done.
        if matches!(event, WindowEvent::Destroyed) && link.cancel() {
            let _ = events.emit_to(WINDOW, "link-finished", Finished::nothing_done());
        }
    });
    Ok(())
}

/// Ends the Link window's session: tells the main window, and closes the Link window.
fn finish(handle: &AppHandle, finished: Finished) {
    let _ = handle.emit_to(WINDOW, "link-finished", finished);
    if let Some(window) = handle.get_webview_window(LINK_WINDOW) {
        let _ = window.destroy();
    }
    if let Some(main) = handle.get_webview_window(WINDOW) {
        let _ = main.set_focus();
    }
}

/// What the Link window starts with.
#[derive(Serialize)]
struct LinkStart {
    #[serde(flatten)]
    start: Start,
    /// The main window's theme setting, and when its `auto` switches.
    theme: &'static str,
    auto_hours: AutoHoursState,
}

/// The Link window's start: the link token, and the theme (the defaults if the config can't
/// be read: that is no reason to refuse a link).
#[tauri::command]
async fn link_start(app: State<'_, App>) -> UiResult<LinkStart> {
    let start = app.link.start()?;
    let (theme, auto_hours) = blocking(&app, |b| {
        Ok(b.state().map_or_else(
            |_| (Theme::default().name(), AutoHours::default().into()),
            |s| (s.theme, s.auto_hours),
        ))
    })
    .await?;
    Ok(LinkStart {
        start,
        theme,
        auto_hours,
    })
}

/// Plaid Link's `onSuccess`.
#[tauri::command]
async fn link_succeeded(
    handle: AppHandle,
    app: State<'_, App>,
    public_token: String,
    metadata: Value,
) -> UiResult<Step> {
    let link = Arc::clone(&app.link);
    let step = blocking(&app, move |b| link.succeeded(b, &public_token, metadata)).await?;
    Ok(finished(&handle, step))
}

/// The user's answer about a duplicate: `replace`, `fix`, or `cancel`.
#[tauri::command]
async fn link_choose(handle: AppHandle, app: State<'_, App>, choice: String) -> UiResult<Step> {
    let link = Arc::clone(&app.link);
    let step = blocking(&app, move |b| link.choose(b, &choice)).await?;
    Ok(finished(&handle, step))
}

/// Plaid Link's `onExit`, with its error if it stopped on one.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their arguments by value"
)]
fn link_exited(handle: AppHandle, app: State<'_, App>, error: Option<Value>) {
    finish(&handle, app.link.exited(error.as_ref()));
}

/// A step that ends the session ends the window too.
fn finished(handle: &AppHandle, step: Step) -> Step {
    if let Step::Done(finished) = &step {
        finish(handle, finished.clone());
    }
    step
}

/// Reads the export zip the page sends as raw bytes, its name (base64 of UTF-8) in
/// `x-file-name`.
#[tauri::command]
async fn amazon_read(app: State<'_, App>, request: Request<'_>) -> UiResult<Answer> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(UiError::new("invalid", "The file did not arrive."));
    };
    let name = request
        .headers()
        .get("x-file-name")
        .and_then(|v| BASE64.decode(v.as_bytes()).ok())
        .and_then(|v| String::from_utf8(v).ok())
        .ok_or_else(|| UiError::new("invalid", "The file has no name."))?;
    let bytes = bytes.clone();
    blocking(&app, move |b| b.amazon_read(&name, bytes)).await
}

#[tauri::command]
async fn amazon_read_dropped(app: State<'_, App>) -> UiResult<Answer> {
    blocking(&app, Bridge::amazon_read_dropped).await
}

#[tauri::command]
async fn amazon_import(
    app: State<'_, App>,
    kinds: Vec<OrderKind>,
    from: Date,
    to: Date,
) -> UiResult<Answer> {
    blocking(&app, move |b| b.amazon_import(&kinds, from, to)).await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
fn amazon_discard(app: State<'_, App>) {
    app.bridge.amazon_discard();
}

/// What the page hears of a drag: `enter`, `leave`, or `drop`, and the files' names.
/// Their paths stay here.
#[derive(Clone, Serialize)]
struct Drag {
    kind: &'static str,
    names: Vec<String>,
}

/// Sends `window`'s drags to its page as `amazon-drag`.
fn forward_drops(window: &tauri::WebviewWindow, bridge: Arc<Bridge>) {
    let page = window.clone();
    window.on_window_event(move |event| {
        let WindowEvent::DragDrop(event) = event else {
            return;
        };
        let (kind, names) = match event {
            DragDropEvent::Enter { .. } => ("enter", Vec::new()),
            DragDropEvent::Drop { paths, .. } => ("drop", bridge.amazon_dropped(paths)),
            DragDropEvent::Leave => ("leave", Vec::new()),
            _ => return,
        };
        let _ = page.emit_to(WINDOW, "amazon-drag", Drag { kind, names });
    });
}

#[derive(Clone, Serialize)]
struct Connection {
    state: &'static str,
    message: Option<String>,
}

#[derive(Clone, Serialize)]
struct ServerEvent {
    name: String,
}

/// Follows the server's event stream on a thread of its own, from now on, and stops
/// the follower of the previous connection.
fn follow(handle: &AppHandle, app: &App) {
    let me = app.generation.fetch_add(1, Ordering::SeqCst) + 1;
    // Before the thread starts, so that what `connection` answers from now on is about
    // this server: the page asks, rather than assume, as "live" may come at once.
    *app.connection.lock().expect("connection lock") = Connection {
        state: "connecting",
        message: None,
    };
    let generation = Arc::clone(&app.generation);
    let bridge = Arc::clone(&app.bridge);
    let connection = Arc::clone(&app.connection);
    let handle = handle.clone();
    std::thread::Builder::new()
        .name("goldman-events".to_owned())
        .spawn(move || {
            let current = || generation.load(Ordering::SeqCst) == me;
            let wanted = {
                let generation = Arc::clone(&generation);
                move || generation.load(Ordering::SeqCst) == me
            };
            let tell = |state, message: Option<String>| {
                if current() {
                    if let Some(why) = &message {
                        tracing::warn!("Event stream {state}: {why}");
                    } else {
                        tracing::info!("Event stream {state}");
                    }
                    let now = Connection { state, message };
                    *connection.lock().expect("connection lock") = now.clone();
                    let _ = handle.emit("connection", now);
                }
            };
            let mut session = Session::default();
            let mut delay = Duration::from_secs(1);
            while current() {
                match bridge.events(session.resume(Timestamp::now())) {
                    Err(e) if e.kind == "not_connected" => {
                        tell("none", None);
                        return;
                    }
                    Err(e) => tell("lost", Some(e.message)),
                    Ok(stream) => {
                        let mut why = "The server closed the event stream.".to_owned();
                        for event in stream.only_while(wanted.clone()) {
                            if !current() {
                                return;
                            }
                            match event {
                                Ok(event) => {
                                    if event.name == "hello" {
                                        session.live(Timestamp::now());
                                        tell("live", None);
                                        delay = Duration::from_secs(1);
                                        // On a thread of its own: events don't wait for it.
                                        let bridge = Arc::clone(&bridge);
                                        std::thread::spawn(move || bridge.learn());
                                    }
                                    let _ = handle
                                        .emit("server-event", ServerEvent { name: event.name });
                                }
                                Err(e) => {
                                    why = e.to_string();
                                    break;
                                }
                            }
                        }
                        tell("lost", Some(why));
                    }
                }
                session.lost(Timestamp::now());
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_secs(30));
            }
        })
        .expect("spawn the event follower");
}
