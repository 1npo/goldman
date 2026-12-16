//! Editing `config.toml` in place: one key of one table changes, and everything else,
//! comments included, stays as the user wrote it.

use crate::error::{Error, Result};

/// `value` written as TOML on one line: a string quoted, anything else as its literal.
#[must_use]
pub fn inline(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => super::render::json_string(s),
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => f.to_string(),
        toml::Value::Boolean(b) => b.to_string(),
        toml::Value::Datetime(d) => d.to_string(),
        toml::Value::Array(items) => {
            let items: Vec<String> = items.iter().map(inline).collect();
            format!("[{}]", items.join(", "))
        }
        toml::Value::Table(table) => {
            let pairs: Vec<String> = table
                .iter()
                .map(|(k, v)| format!("{} = {}", super::render::json_string(k), inline(v)))
                .collect();
            format!("{{ {} }}", pairs.join(", "))
        }
    }
}

/// `text` (a `config.toml`, possibly empty) with `[table] key` set to `value`, or
/// removed when `value` is `None`. The key is replaced on its own line, or added at the
/// end of the table's lines, or in a new table at the end of the file.
///
/// A table written some other way (dotted keys, an inline table) can't be edited line
/// by line; that is an error rather than a file that means something else.
pub fn set_key(text: &str, table: &str, key: &str, value: Option<&toml::Value>) -> Result<String> {
    let line = value.map(|v| format!("{key} = {}", inline(v)));
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if let Some(start) = lines.iter().position(|l| is_header(l, table)) {
        let end = lines[start + 1..]
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .map_or(lines.len(), |i| start + 1 + i);
        let existing = (start + 1..end).find(|&i| key_of(&lines[i]) == Some(key));
        match (existing, line) {
            (Some(i), Some(line)) => lines[i] = line,
            (Some(i), None) => {
                lines.remove(i);
            }
            (None, Some(line)) => {
                // After the table's last non-blank line, so blank lines between tables stay.
                let at = (start + 1..end)
                    .rev()
                    .find(|&i| !lines[i].trim().is_empty())
                    .map_or(start + 1, |i| i + 1);
                lines.insert(at, line);
            }
            (None, None) => {}
        }
    } else if let Some(line) = line {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("[{table}]"));
        lines.push(line);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    let parsed: toml::Table = out.parse().map_err(|_| cannot_edit(table, key))?;
    let now = parsed
        .get(table)
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get(key));
    if now == value {
        Ok(out)
    } else {
        Err(cannot_edit(table, key))
    }
}

fn cannot_edit(table: &str, key: &str) -> Error {
    Error::Config(format!(
        "Cannot update {table}.{key} in the config file; it is written in a way goldman \
         can't edit (dotted keys or an inline table). Set it there by hand"
    ))
}

/// Whether `line` opens the table `[name]` (a trailing comment allowed).
pub(super) fn is_header(line: &str, name: &str) -> bool {
    let line = line.split('#').next().unwrap_or_default().trim();
    line.strip_prefix('[')
        .and_then(|l| l.strip_suffix(']'))
        .is_some_and(|inner| inner.trim() == name)
}

/// The bare key a `key = value` line sets.
pub(super) fn key_of(line: &str) -> Option<&str> {
    let (key, _) = line.split_once('=')?;
    let key = key.trim();
    (!key.is_empty() && !key.starts_with('#')).then_some(key)
}
