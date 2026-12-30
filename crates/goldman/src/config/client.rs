//! The client's side of the configuration: `[client]` in `config.toml`, the device
//! token in `client-token` beside it, and in `client-about.json` what the server last said
//! about that token.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Writing to a `String` cannot fail.
macro_rules! put {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out, $($arg)*);
    }};
}

use super::edit::{is_header, key_of};
use super::render::json_string;
use super::{AutoHours, Config, Theme};
use crate::error::{Error, Result};
use crate::system::Fs;

/// The file that holds this machine's device token, beside `config.toml`.
#[must_use]
pub fn token_path(config: &Config) -> PathBuf {
    config.file.with_file_name("client-token")
}

/// The file that holds [`Identity`], beside `config.toml`.
#[must_use]
pub fn identity_path(config: &Config) -> PathBuf {
    config.file.with_file_name("client-about.json")
}

/// The UI's keybinding overrides, beside `config.toml`.
#[must_use]
pub fn keybindings_path(config: &Config) -> PathBuf {
    config.file.with_file_name("keybindings.toml")
}

/// `text` (a `config.toml`, possibly empty) with `[client] url` and `fingerprint` set.
pub fn set_server(text: &str, url: &str, fingerprint: &str) -> Result<String> {
    set_keys(text, &[("url", url), ("fingerprint", fingerprint)])
}

/// `text` with `[client] theme` set.
pub fn set_theme(text: &str, theme: Theme) -> Result<String> {
    set_keys(text, &[("theme", theme.name())])
}

/// `text` with `[client] auto_day_from`, `auto_dusk_from`, and `auto_night_from` set.
pub fn set_auto_hours(text: &str, hours: AutoHours) -> Result<String> {
    let [day, dusk, night] = hours.to_strings();
    let [kd, ku, kn] = AutoHours::KEYS;
    set_keys(text, &[(kd, &day), (ku, &dusk), (kn, &night)])
}

/// `text` with the string keys `wanted` set in `[client]`. Everything else, comments
/// included, is kept: the keys are replaced in place, or added at the top of an
/// existing `[client]` table, or in a new one at the end.
fn set_keys(text: &str, wanted: &[(&str, &str)]) -> Result<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if let Some(start) = lines.iter().position(|l| is_header(l, "client")) {
        let end = lines[start + 1..]
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .map_or(lines.len(), |i| start + 1 + i);
        let mut section: Vec<String> = lines[start + 1..end]
            .iter()
            .filter(|l| !wanted.iter().any(|(k, _)| key_of(l) == Some(*k)))
            .cloned()
            .collect();
        for (i, (key, value)) in wanted.iter().enumerate() {
            section.insert(i, format!("{key} = {}", json_string(value)));
        }
        lines.splice(start + 1..end, section);
    } else {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push("[client]".to_owned());
        for (key, value) in wanted {
            lines.push(format!("{key} = {}", json_string(value)));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    // A `[client]` written some other way (dotted keys, an inline table) can't be
    // edited line by line; say so rather than write a file that means something else.
    let check: toml::Table = out.parse().map_err(|_| cannot_edit(wanted))?;
    let client = check.get("client").and_then(toml::Value::as_table);
    let same = |key: &str, value: &str| {
        client
            .and_then(|t| t.get(key))
            .and_then(toml::Value::as_str)
            == Some(value)
    };
    if wanted.iter().all(|(k, v)| same(k, v)) {
        Ok(out)
    } else {
        Err(cannot_edit(wanted))
    }
}

/// Saves a connection: `[client] url` and `fingerprint` in the config file, the token
/// in `client-token` (both readable by the owner only).
pub fn save_connection(
    fs: &dyn Fs,
    config: &Config,
    url: &str,
    fingerprint: &str,
    token: &str,
) -> Result<()> {
    let updated = set_server(&read_config(fs, config)?, url, fingerprint)?;
    if let Some(dir) = config.file.parent() {
        fs.create_private_dir(dir)
            .map_err(|e| cannot_write(dir, &e))?;
    }
    let token_path = token_path(config);
    fs.write_private(&token_path, format!("{token}\n").as_bytes())
        .map_err(|e| cannot_write(&token_path, &e))?;
    fs.write_private(&config.file, updated.as_bytes())
        .map_err(|e| cannot_write(&config.file, &e))
}

/// What the server last said about the saved token (`GET /about`): the device name it
/// knows the token by, and its own version. For what is told about the token when the
/// server can't be asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub device: String,
    pub version: String,
}

/// [`Identity`] as `client-about.json` holds it.
#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct StoredIdentity {
    /// The SHA-256 of the token this is about, so it is never taken for another's.
    token_sha256: String,
    device: String,
    app_version: String,
}

fn digest(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// Records what the server said about `token`. The file is written only when that changed.
pub fn save_identity(fs: &dyn Fs, config: &Config, token: &str, identity: &Identity) -> Result<()> {
    if load_identity(fs, config, token).as_ref() == Some(identity) {
        return Ok(());
    }
    let path = identity_path(config);
    let text = serde_json::to_string_pretty(&StoredIdentity {
        token_sha256: digest(token),
        device: identity.device.clone(),
        app_version: identity.version.clone(),
    })
    .expect("an identity serializes");
    if let Some(dir) = path.parent() {
        fs.create_private_dir(dir)
            .map_err(|e| cannot_write(dir, &e))?;
    }
    fs.write_private(&path, text.as_bytes())
        .map_err(|e| cannot_write(&path, &e))
}

/// What was recorded about `token`; `None` if nothing was, or only about another token.
#[must_use]
pub fn load_identity(fs: &dyn Fs, config: &Config, token: &str) -> Option<Identity> {
    let text = fs.read_to_string(&identity_path(config)).ok()?;
    let stored: StoredIdentity = serde_json::from_str(&text).ok()?;
    (stored.token_sha256 == digest(token)).then_some(Identity {
        device: stored.device,
        version: stored.app_version,
    })
}

/// The device token in `client-token`; `None` when there is none.
pub fn read_token(fs: &dyn Fs, config: &Config) -> Result<Option<String>> {
    let path = token_path(config);
    match fs.read_to_string(&path) {
        Ok(text) => Ok(Some(text.trim().to_owned()).filter(|t| !t.is_empty())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Client(format!(
            "Cannot read the device token {}: {e}",
            path.display()
        ))),
    }
}

/// Forgets the device token, and what was recorded about it. The server's URL and
/// fingerprint stay. Fails only when the token is still there.
pub fn remove_token(fs: &dyn Fs, config: &Config) -> Result<()> {
    let path = token_path(config);
    match fs.remove(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(Error::Config(format!(
                "Cannot delete {}: {e}",
                path.display()
            )));
        }
    }
    // It names the token it is about, so one left behind is ignored.
    let _ = fs.remove(&identity_path(config));
    Ok(())
}

/// The connection saved now, as it is read before another replaces it.
#[derive(Debug)]
pub struct Saved {
    pub url: String,
    pub fingerprint: String,
    /// An error when `client-token` is there but can't be read.
    pub token: Result<String>,
    pub identity: Option<Identity>,
}

/// The saved connection; `None` when this machine isn't connected (no server, or no token).
#[must_use]
pub fn saved(fs: &dyn Fs, config: &Config) -> Option<Saved> {
    let (url, fingerprint) = (
        config.client.url.clone()?,
        config.client.fingerprint.clone()?,
    );
    let token = read_token(fs, config).transpose()?;
    let identity = token
        .as_ref()
        .ok()
        .and_then(|t| load_identity(fs, config, t));
    Some(Saved {
        url,
        fingerprint,
        token,
        identity,
    })
}

/// Saves `[client] theme` in the config file.
pub fn save_theme(fs: &dyn Fs, config: &Config, theme: Theme) -> Result<()> {
    let updated = set_theme(&read_config(fs, config)?, theme)?;
    if let Some(dir) = config.file.parent() {
        fs.create_private_dir(dir)
            .map_err(|e| cannot_write(dir, &e))?;
    }
    fs.write_private(&config.file, updated.as_bytes())
        .map_err(|e| cannot_write(&config.file, &e))
}

/// Saves the three `[client] auto_*_from` keys in the config file.
pub fn save_auto_hours(fs: &dyn Fs, config: &Config, hours: AutoHours) -> Result<()> {
    let updated = set_auto_hours(&read_config(fs, config)?, hours)?;
    if let Some(dir) = config.file.parent() {
        fs.create_private_dir(dir)
            .map_err(|e| cannot_write(dir, &e))?;
    }
    fs.write_private(&config.file, updated.as_bytes())
        .map_err(|e| cannot_write(&config.file, &e))
}

/// The config file's text; empty when there is none yet.
fn read_config(fs: &dyn Fs, config: &Config) -> Result<String> {
    match fs.read_to_string(&config.file) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(Error::Config(format!(
            "Cannot read config file {}: {e}",
            config.file.display()
        ))),
    }
}

fn cannot_write(path: &Path, e: &std::io::Error) -> Error {
    Error::Config(format!("Cannot write {}: {e}", path.display()))
}

fn cannot_edit(wanted: &[(&str, &str)]) -> Error {
    let keys: Vec<&str> = wanted.iter().map(|(k, _)| *k).collect();
    Error::Config(format!(
        "Cannot update [client] in the config file; set {} there by hand",
        keys.join(" and ")
    ))
}

/// The client's half of `config show`: where it connects and whether it holds a token.
#[must_use]
pub fn render(config: &Config, token_found: bool) -> String {
    let c = &config.client;
    let mut out = format!("\n# Client: {}\n[client]\n", config.file.display());
    for (key, value) in [("url", &c.url), ("fingerprint", &c.fingerprint)] {
        match value {
            Some(v) => put!(out, "{key} = {}", json_string(v)),
            None => put!(out, "# {key} is unset"),
        }
    }
    put!(out, "theme = {}", json_string(c.theme.name()));
    for (key, time) in AutoHours::KEYS.iter().zip(c.auto_hours.to_strings()) {
        put!(out, "{key} = {}", json_string(&time));
    }
    let token = token_path(config);
    let state = if token_found { "***" } else { "missing" };
    put!(out, "# device token: {state} ({})", token.display());
    out
}
