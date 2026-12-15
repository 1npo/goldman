//! The client's side of the configuration: `[client]` in `config.toml` and the device
//! token in `client-token` beside it.

use std::fmt::Write as _;
use std::path::PathBuf;

/// Writing to a `String` cannot fail.
macro_rules! put {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out, $($arg)*);
    }};
}

use super::render::json_string;
use super::{Config, Theme};
use crate::error::{Error, Result};

/// The file that holds this machine's device token, beside `config.toml`.
#[must_use]
pub fn token_path(config: &Config) -> PathBuf {
    config.file.with_file_name("client-token")
}

/// `text` (a `config.toml`, possibly empty) with `[client] url` and `fingerprint` set.
/// Everything else, comments included, is kept: the keys are replaced in place, or
/// added at the top of an existing `[client]` table, or in a new one at the end.
pub fn set_server(text: &str, url: &str, fingerprint: &str) -> Result<String> {
    let wanted = [("url", url), ("fingerprint", fingerprint)];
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
    let check: toml::Table = out.parse().map_err(|_| cannot_edit())?;
    let client = check.get("client").and_then(toml::Value::as_table);
    let same = |key: &str, value: &str| {
        client
            .and_then(|t| t.get(key))
            .and_then(toml::Value::as_str)
            == Some(value)
    };
    if same("url", url) && same("fingerprint", fingerprint) {
        Ok(out)
    } else {
        Err(cannot_edit())
    }
}

fn cannot_edit() -> Error {
    Error::Config(
        "Cannot update [client] in the config file; set url and fingerprint there by hand"
            .to_owned(),
    )
}

/// Whether `line` opens the table `[name]` (a trailing comment allowed).
fn is_header(line: &str, name: &str) -> bool {
    let line = line.split('#').next().unwrap_or_default().trim();
    line.strip_prefix('[')
        .and_then(|l| l.strip_suffix(']'))
        .is_some_and(|inner| inner.trim() == name)
}

/// The bare key a `key = value` line sets.
fn key_of(line: &str) -> Option<&str> {
    let (key, _) = line.split_once('=')?;
    let key = key.trim();
    (!key.is_empty() && !key.starts_with('#')).then_some(key)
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
    let theme = match c.theme {
        Theme::Light => "light",
        Theme::Dark => "dark",
        Theme::System => "system",
    };
    put!(out, "theme = {}", json_string(theme));
    let token = token_path(config);
    let state = if token_found { "***" } else { "missing" };
    put!(out, "# device token: {state} ({})", token.display());
    out
}
