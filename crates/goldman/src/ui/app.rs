//! The Tauri side of the app: one window, a command for each [`Bridge`] method, and a
//! thread that follows the server's event stream and forwards it to the window.
//!
//! Events sent to the webview:
//! - `server-event` `{"name"}`: something changed on the server (`budget_changed`,
//!   `job_finished`, …) or the stream (re)started (`hello`); refetch what is shown.
//! - `connection` `{"state", "message"?}`: `live`, `lost` (retrying), or `none`
//!   (not connected). The `connection` command answers the latest, for a page that
//!   loads after it was sent.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

use super::bridge::{About, Answer, Bridge, Discovered, Probe, UiError, UiResult};
use super::keys::Bindings;
use crate::cli::NetworkRemote;
use crate::config::Env;
use crate::error::{Error, Result};
use crate::system::OsFs;

/// The window's label in `capabilities/main.json`.
const WINDOW: &str = "main";

/// What the commands share: the bridge, and which event follower is current.
struct App {
    bridge: Arc<Bridge>,
    /// Bumped when the connection changes; a follower of an older one stops.
    generation: Arc<AtomicU64>,
    /// The event stream's state as last told, for a page that asks before it hears.
    connection: Arc<Mutex<Connection>>,
}

/// Opens the app and returns when its window closes.
pub fn run(config_path: Option<PathBuf>, env: Env, system_zone: String) -> Result<()> {
    let bridge = Arc::new(Bridge::new(
        config_path,
        env,
        system_zone,
        Arc::new(OsFs),
        Arc::new(NetworkRemote),
    ));
    let app = App {
        bridge,
        generation: Arc::new(AtomicU64::new(0)),
        connection: Arc::new(Mutex::new(Connection {
            state: "connecting",
            message: None,
        })),
    };
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            state,
            browse,
            probe,
            connect,
            call,
            set_theme,
            keybindings,
            bind,
            reset_keys,
            connection,
            ready,
            quit,
            log
        ])
        .setup(|tauri_app| {
            let window =
                WebviewWindowBuilder::new(tauri_app, WINDOW, WebviewUrl::App("index.html".into()))
                    .title("goldman")
                    .inner_size(1280.0, 820.0)
                    .min_inner_size(880.0, 560.0)
                    // Shown by `ready` once the page has its theme, so it doesn't flash white;
                    // after a few seconds anyway, should the page fail.
                    .visible(false)
                    .build()?;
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
) -> UiResult<About> {
    let about = blocking(&app, move |b| b.connect(&url, &fingerprint, &token)).await?;
    follow(&handle, &app);
    Ok(about)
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
    let generation = Arc::clone(&app.generation);
    let bridge = Arc::clone(&app.bridge);
    let connection = Arc::clone(&app.connection);
    let handle = handle.clone();
    std::thread::Builder::new()
        .name("goldman-events".to_owned())
        .spawn(move || {
            let current = || generation.load(Ordering::SeqCst) == me;
            let tell = |state, message: Option<String>| {
                if current() {
                    let now = Connection { state, message };
                    *connection.lock().expect("connection lock") = now.clone();
                    let _ = handle.emit("connection", now);
                }
            };
            let mut delay = Duration::from_secs(1);
            while current() {
                match bridge.events() {
                    Err(e) if e.kind == "not_connected" => {
                        tell("none", None);
                        return;
                    }
                    Err(e) => tell("lost", Some(e.message)),
                    Ok(stream) => {
                        let mut why = "The server closed the event stream.".to_owned();
                        for event in stream {
                            if !current() {
                                return;
                            }
                            match event {
                                Ok(event) => {
                                    if event.name == "hello" {
                                        tell("live", None);
                                        delay = Duration::from_secs(1);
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
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_secs(30));
            }
        })
        .expect("spawn the event follower");
}
