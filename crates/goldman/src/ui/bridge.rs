//! What the webview can ask of the Rust side, without Tauri: finding and connecting
//! to a server, calling the API, the theme, and the keybindings. `ui::app` exposes
//! each method as a Tauri command; tests call them directly over fakes.
//!
//! The webview never holds the device token or touches the network. It names an API
//! call (method and path), and [`Bridge::call`] makes it with the pinned client, if
//! the call is one the UI uses ([`ALLOWED`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use serde::Serialize;
use serde_json::Value;

use super::keys::{Bindings, Keymap};
use crate::cli::Remote;
use crate::client::{self, Client, EventStream, Method};
use crate::config::{self, AutoHours, Config, Env, Theme};
use crate::error::Error;
use crate::mdns::Found;
use crate::system::Fs;

/// The API calls the UI makes: a method and a path under `/api/v2`, where `{}` is one
/// segment (an id). The query string is free.
pub const ALLOWED: &[(Method, &str)] = &[
    (Method::Get, "/about"),
    (Method::Get, "/status"),
    (Method::Get, "/jobs"),
    (Method::Get, "/logs"),
    (Method::Get, "/server"),
    (Method::Get, "/clients"),
    (Method::Get, "/config"),
    (Method::Get, "/doctor"),
    (Method::Get, "/schedule"),
    (Method::Put, "/schedule"),
    (Method::Get, "/accounts"),
    (Method::Get, "/categories"),
    (Method::Post, "/categories"),
    (Method::Post, "/categories/init"),
    (Method::Post, "/categories/rename"),
    (Method::Post, "/categories/archive"),
    (Method::Post, "/categories/restore"),
    (Method::Post, "/categories/contribution"),
    (Method::Get, "/transaction-categories"),
    (Method::Post, "/transaction-categories"),
    (Method::Post, "/transaction-categories/assign"),
    (Method::Post, "/transaction-categories/describe"),
    (Method::Post, "/transaction-categories/rename"),
    (Method::Post, "/transaction-categories/archive"),
    (Method::Post, "/transaction-categories/restore"),
    (Method::Post, "/classify"),
    (Method::Post, "/classify/preview"),
    (Method::Get, "/classify/progress"),
    (Method::Post, "/classify/selected"),
    (Method::Post, "/classify/selected/preview"),
    (Method::Get, "/rules"),
    (Method::Post, "/rules"),
    (Method::Put, "/rules/{}"),
    (Method::Delete, "/rules/{}"),
    (Method::Post, "/rules/{}/enable"),
    (Method::Post, "/rules/{}/disable"),
    (Method::Post, "/rules/{}/apply"),
    (Method::Post, "/rules/preview"),
    (Method::Post, "/rules/test"),
    (Method::Get, "/budgets/plan"),
    (Method::Get, "/budgets/current"),
    (Method::Get, "/budgets/history"),
    (Method::Get, "/period"),
    (Method::Put, "/budgets"),
    (Method::Get, "/paydays"),
    (Method::Put, "/paydays"),
    (Method::Get, "/transactions"),
    (Method::Get, "/transactions/{}/linked"),
    (Method::Get, "/transactions/{}/link-candidates"),
    (Method::Get, "/transactions/{}/rule-options"),
    (Method::Put, "/transactions/{}/category"),
    (Method::Put, "/transactions/category"),
    (Method::Post, "/transactions/category/undo"),
    (Method::Put, "/transactions/{}/link"),
    (Method::Delete, "/transactions/{}/link"),
    (Method::Get, "/transactions/{}/refund-candidates"),
    (Method::Put, "/transactions/{}/refund"),
    (Method::Delete, "/transactions/{}/refund"),
    (Method::Get, "/analytics"),
    (Method::Get, "/balances"),
    (Method::Get, "/alerts"),
    (Method::Post, "/sync"),
    (Method::Get, "/link/items"),
    (Method::Get, "/link/status"),
    (Method::Delete, "/link/items/{}"),
];

/// Whether the UI may make this call.
#[must_use]
pub fn allowed(method: Method, path: &str) -> bool {
    let path = path.split_once('?').map_or(path, |(p, _)| p);
    let segments: Vec<&str> = path.split('/').collect();
    ALLOWED.iter().any(|(m, pattern)| {
        let wanted: Vec<&str> = pattern.split('/').collect();
        *m == method
            && wanted.len() == segments.len()
            && wanted.iter().zip(&segments).all(|(w, s)| {
                if *w == "{}" {
                    !s.is_empty() && !s.contains(['.', '%'])
                } else {
                    w == s
                }
            })
    })
}

/// An error as the webview sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UiError {
    /// `not_connected`, `api` (the server refused: see `status` and `code`),
    /// `unreachable` (no answer, a wrong certificate, a version the client refuses),
    /// `refused` (a call the UI may not make), `invalid` (bad input), or `config`.
    pub kind: &'static str,
    pub message: String,
    pub status: Option<u16>,
    pub code: Option<String>,
}

impl UiError {
    pub(crate) fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            status: None,
            code: None,
        }
    }

    fn not_connected() -> Self {
        Self::new(
            "not_connected",
            "This app is not connected to a goldman server.",
        )
    }
}

impl From<Error> for UiError {
    fn from(e: Error) -> Self {
        match e {
            Error::Api {
                status,
                code,
                message,
            } => Self {
                kind: "api",
                message,
                status: Some(status),
                code: Some(code),
            },
            Error::Client(message) => Self::new("unreachable", message),
            Error::Config(message) => Self::new("config", message),
            other => Self::new("invalid", other.to_string()),
        }
    }
}

pub type UiResult<T> = Result<T, UiError>;

/// The auto hours as the page gets them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AutoHoursState {
    pub day: String,
    pub dusk: String,
    pub night: String,
}

impl From<AutoHours> for AutoHoursState {
    fn from(hours: AutoHours) -> Self {
        let [day, dusk, night] = hours.to_strings();
        Self { day, dusk, night }
    }
}

/// What the app shows before and around any data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct State {
    /// The saved server, if this machine is connected.
    pub server: Option<Server>,
    /// The choice: `system`, `day`, `dusk`, `night`, or `auto`.
    pub theme: &'static str,
    /// When `auto` switches: `"HH:MM"` for day, dusk, and night.
    pub auto_hours: AutoHoursState,
    pub app_version: &'static str,
    /// The commit the app was built from, or `unknown`.
    pub build: &'static str,
    /// Who wrote it, without the address.
    pub author: &'static str,
    pub repository: &'static str,
    pub license: &'static str,
    pub api_version: u32,
    pub config_file: String,
    /// This machine's name, for `goldman server token add <name>` on the Connect card.
    pub hostname: String,
    /// Whether the page should time itself and log the results (`scripts/ui-speed.sh`).
    pub speed_check: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Server {
    pub url: String,
    pub fingerprint: String,
}

/// This app: the program, the machine, and its files, for the System page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Details {
    pub hostname: String,
    pub os: &'static str,
    pub arch: &'static str,
    pub pid: u32,
    /// When the app started.
    pub started_at: Timestamp,
    pub config_file: String,
    pub keybindings_file: String,
    /// The web engine's version; absent when it can't be read.
    pub webview: Option<String>,
}

/// A server's certificate, read without trusting it, for the user to check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Probe {
    /// The URL as it will be saved (scheme and port filled in).
    pub url: String,
    pub fingerprint: String,
}

/// A server found on the LAN.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Discovered {
    pub name: String,
    pub url: String,
    pub version: Option<String>,
}

/// An API answer, and what the user should hear about the server along with it: a
/// different app version, a server warning.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Answer {
    pub data: Value,
    pub notice: Option<String>,
}

/// `GET /about` as `connect` reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct About {
    pub app_version: String,
    pub api_version: u32,
    pub device: String,
}

/// The Rust side of the app.
pub struct Bridge {
    config_path: Option<PathBuf>,
    env: Env,
    system_zone: String,
    fs: Arc<dyn Fs>,
    remote: Arc<dyn Remote + Send + Sync>,
    /// The client for the saved connection, made on first use and dropped when the
    /// connection changes.
    client: Mutex<Option<Arc<Client>>>,
    started_at: Timestamp,
}

impl Bridge {
    #[must_use]
    pub fn new(
        config_path: Option<PathBuf>,
        env: Env,
        system_zone: String,
        fs: Arc<dyn Fs>,
        remote: Arc<dyn Remote + Send + Sync>,
    ) -> Self {
        Self {
            config_path,
            env,
            system_zone,
            fs,
            remote,
            client: Mutex::new(None),
            started_at: Timestamp::now(),
        }
    }

    fn config(&self) -> UiResult<Config> {
        Ok(Config::load_with(
            self.config_path.as_deref(),
            &self.env,
            &self.system_zone,
            self.fs.as_ref(),
        )?)
    }

    /// The saved connection and settings.
    pub fn state(&self) -> UiResult<State> {
        let config = self.config()?;
        let server = match (&config.client.url, &config.client.fingerprint) {
            (Some(url), Some(fingerprint)) if self.token(&config)?.is_some() => Some(Server {
                url: url.clone(),
                fingerprint: fingerprint.clone(),
            }),
            _ => None,
        };
        Ok(State {
            server,
            theme: config.client.theme.name(),
            auto_hours: config.client.auto_hours.into(),
            app_version: env!("CARGO_PKG_VERSION"),
            build: env!("GOLDMAN_BUILD"),
            author: author(),
            repository: env!("CARGO_PKG_REPOSITORY"),
            license: env!("CARGO_PKG_LICENSE"),
            api_version: crate::API_VERSION,
            config_file: config.file.display().to_string(),
            hostname: crate::server::hostname().unwrap_or_else(|| "this-machine".to_owned()),
            speed_check: self.env.get("GOLDMAN_UI_SPEED_CHECK").is_some(),
        })
    }

    /// This app and its files; `webview` is the web engine's version.
    pub fn details(&self, webview: Option<String>) -> UiResult<Details> {
        let config = self.config()?;
        Ok(Details {
            hostname: crate::server::hostname().unwrap_or_else(|| "this-machine".to_owned()),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            pid: std::process::id(),
            started_at: self.started_at,
            config_file: config.file.display().to_string(),
            keybindings_file: config::client::keybindings_path(&config)
                .display()
                .to_string(),
            webview,
        })
    }

    /// Servers that answer on the LAN (mDNS, a few seconds).
    pub fn browse(&self) -> UiResult<Vec<Discovered>> {
        Ok(self
            .remote
            .browse()?
            .into_iter()
            .map(|Found { name, url, version }| Discovered { name, url, version })
            .collect())
    }

    /// The certificate fingerprint of the server at `url`, as typed.
    pub fn probe(&self, url: &str) -> UiResult<Probe> {
        let url = client::server_url(url)?;
        let fingerprint = self.remote.probe(&url)?;
        Ok(Probe { url, fingerprint })
    }

    /// Checks `token` against the server at `url` with the certificate pinned to
    /// `fingerprint` (what the user confirmed), then saves all three.
    pub fn connect(&self, url: &str, fingerprint: &str, token: &str) -> UiResult<About> {
        let token = token.trim();
        if token.is_empty() {
            return Err(UiError::new("invalid", "Give the device token."));
        }
        let config = self.config()?;
        let client = Client::new(self.remote.transport(url, fingerprint)?, token.to_owned());
        let about: About = client.get("/about").map_err(|e| match e {
            Error::Api { status: 401, .. } => UiError::new(
                "invalid",
                "The server refused the token. Make one with goldman server token add \
                 DEVICE on the server.",
            ),
            other => other.into(),
        })?;
        config::client::save_connection(self.fs.as_ref(), &config, url, fingerprint, token)?;
        *self.client.lock().expect("client lock") = None;
        Ok(about)
    }

    /// One API call, if the UI may make it.
    pub fn call(&self, method: &str, path: &str, body: Option<&Value>) -> UiResult<Answer> {
        let method = match method {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "DELETE" => Method::Delete,
            other => return Err(UiError::new("refused", format!("No such method: {other}"))),
        };
        if !allowed(method, path) {
            return Err(UiError::new(
                "refused",
                format!(
                    "The app does not make this call: {} {path}",
                    method.as_str()
                ),
            ));
        }
        let client = self.client()?;
        let empty = Value::Object(serde_json::Map::new());
        let body = body.unwrap_or(&empty);
        let body = matches!(method, Method::Post | Method::Put).then_some(body);
        let (data, notice) = client.answer(method, path, body)?;
        Ok(Answer { data, notice })
    }

    /// The server's event stream, open until dropped.
    pub fn events(&self, connected_for: Duration) -> UiResult<EventStream> {
        Ok(self.client()?.events(connected_for)?)
    }

    /// The server's log as it is written.
    pub fn follow_logs(&self, level: &str, limit: usize) -> UiResult<EventStream> {
        if !["DEBUG", "INFO", "WARNING", "ERROR"].contains(&level) {
            return Err(UiError::new("invalid", format!("No such level: {level}")));
        }
        Ok(self.client()?.follow_logs(level, limit)?)
    }

    /// Saves `[client] theme`.
    pub fn set_theme(&self, theme: &str) -> UiResult<()> {
        let Some(theme) = Theme::parse(theme) else {
            return Err(UiError::new(
                "invalid",
                format!(
                    "No such theme: {theme} (use one of {})",
                    Theme::NAMES.join(", ")
                ),
            ));
        };
        config::client::save_theme(self.fs.as_ref(), &self.config()?, theme)?;
        Ok(())
    }

    /// Saves `[client] auto_day_from`, `auto_dusk_from`, and `auto_night_from`, refusing
    /// times that are malformed or not strictly increasing, as the config loader does.
    pub fn set_auto_hours(&self, day: &str, dusk: &str, night: &str) -> UiResult<()> {
        let hours = AutoHours::parse(day, dusk, night).map_err(|m| UiError::new("invalid", m))?;
        config::client::save_auto_hours(self.fs.as_ref(), &self.config()?, hours)?;
        Ok(())
    }

    /// The keymap: the defaults with `keybindings.toml` on top.
    pub fn keybindings(&self) -> UiResult<Bindings> {
        let (map, warnings) = self.keymap()?;
        Ok(map.bindings(warnings))
    }

    /// Binds a command to `keys` (none unbinds it) and saves the file.
    pub fn bind(&self, id: &str, keys: &[String]) -> UiResult<Bindings> {
        let (mut map, _) = self.keymap()?;
        map.set(id, keys)
            .map_err(|why| UiError::new("invalid", why))?;
        self.save_keymap(&map)
    }

    /// Back to the default keys for one command, or all of them, and saves the file.
    pub fn reset_keys(&self, id: Option<&str>) -> UiResult<Bindings> {
        let (mut map, _) = self.keymap()?;
        map.reset(id);
        self.save_keymap(&map)
    }

    fn keymap(&self) -> UiResult<(Keymap, Vec<String>)> {
        let path = config::client::keybindings_path(&self.config()?);
        match self.fs.read_to_string(&path) {
            Ok(text) => Ok(Keymap::parse(&text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
            Err(e) => Ok((
                Keymap::default(),
                vec![format!(
                    "Cannot read {}: {e}; using the defaults",
                    path.display()
                )],
            )),
        }
    }

    fn save_keymap(&self, map: &Keymap) -> UiResult<Bindings> {
        let config = self.config()?;
        let path = config::client::keybindings_path(&config);
        let failed = |e: std::io::Error| {
            UiError::new("config", format!("Cannot write {}: {e}", path.display()))
        };
        if let Some(dir) = path.parent() {
            self.fs.create_private_dir(dir).map_err(failed)?;
        }
        self.fs
            .write_private(&path, map.to_toml().as_bytes())
            .map_err(failed)?;
        Ok(map.bindings(Vec::new()))
    }

    fn token(&self, config: &Config) -> UiResult<Option<String>> {
        let path = config::client::token_path(config);
        match self.fs.read_to_string(&path) {
            Ok(text) => Ok(Some(text.trim().to_owned()).filter(|t| !t.is_empty())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(UiError::new(
                "config",
                format!("Cannot read the device token {}: {e}", path.display()),
            )),
        }
    }

    /// The client for the saved connection.
    pub(crate) fn client(&self) -> UiResult<Arc<Client>> {
        let mut cached = self.client.lock().expect("client lock");
        if let Some(client) = &*cached {
            return Ok(client.clone());
        }
        let config = self.config()?;
        let (Some(url), Some(pin)) = (&config.client.url, &config.client.fingerprint) else {
            return Err(UiError::not_connected());
        };
        let token = self.token(&config)?.ok_or_else(UiError::not_connected)?;
        let client = Arc::new(Client::new(self.remote.transport(url, pin)?, token));
        *cached = Some(client.clone());
        Ok(client)
    }
}

/// The first of the package's authors, without the address Cargo keeps with the name.
fn author() -> &'static str {
    let all = env!("CARGO_PKG_AUTHORS");
    let first = all.split(':').next().unwrap_or(all);
    first.split(" <").next().unwrap_or(first)
}
