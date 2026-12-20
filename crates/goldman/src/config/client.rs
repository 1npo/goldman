//! The client's side of the configuration: `[client]` in `config.toml` and the device
//! token in `client-token` beside it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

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
