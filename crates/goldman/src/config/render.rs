//! `goldman config show`: the effective configuration as TOML.
//!
//! The output matches the Python build's byte for byte when the file has none of the
//! tables the Rust build added.

use std::fmt::Write as _;
use std::path::Path;

use super::load::WEEKDAYS;
use super::{Config, Env, PlaidEnvironment};
use crate::domain::Money;
use crate::secrets::{SecretName, env_value};

/// A value as `config show` prints it; `Unset` becomes a comment.
enum Item<'a> {
    Str(&'a str),
    Path(&'a Path),
    Int(i64),
    Bool(bool),
    Money(Money),
    Floats(&'a [f64]),
    Strs(&'a [String]),
    Unset,
}

impl Item<'_> {
    fn toml(&self) -> String {
        match self {
            Self::Str(s) => json_string(s),
            Self::Path(p) => json_string(&p.to_string_lossy()),
            Self::Int(n) => n.to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Money(m) => json_string(&m.decimal()),
            Self::Floats(fs) => list(fs.iter().map(|f| format!("{f:?}"))),
            Self::Strs(ss) => list(ss.iter().map(|s| json_string(s))),
            Self::Unset => unreachable!("unset values are comments"),
        }
    }
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(", "))
}

fn opt(value: Option<&str>) -> Item<'_> {
    value.map_or(Item::Unset, Item::Str)
}

/// Writing to a `String` cannot fail.
macro_rules! put {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out, $($arg)*);
    }};
}

/// `[name]` with its keys; an empty name writes the keys at the top level.
fn table(out: &mut String, name: &str, pairs: &[(&str, Item<'_>)]) {
    if !name.is_empty() {
        put!(out, "\n[{name}]");
    }
    for (key, item) in pairs {
        match item {
            Item::Unset => put!(out, "# {key} is unset"),
            item => put!(out, "{key} = {}", item.toml()),
        }
    }
}

pub(super) fn render(config: &Config, env: &Env) -> String {
    let mut out = String::new();
    top_level(&mut out, config);
    let p = &config.plaid;
    table(
        &mut out,
        "plaid",
        &[
            ("environment", Item::Str(p.environment.as_str())),
            ("country_codes", Item::Strs(&p.country_codes)),
            ("days_requested", Item::Int(p.days_requested.into())),
            ("webhook_url", Item::Str(&p.webhook_url)),
            ("redirect_uri", Item::Str(&p.redirect_uri)),
            ("refresh_enabled", Item::Bool(p.refresh_enabled)),
        ],
    );
    table(
        &mut out,
        "link",
        &[("port", Item::Int(config.link.port.into()))],
    );
    let a = &config.alerts;
    table(
        &mut out,
        "alerts",
        &[
            ("thresholds", Item::Floats(&a.thresholds)),
            ("single_charge_over", Item::Money(a.single_charge_over)),
        ],
    );
    if !a.category_limits.is_empty() {
        put!(out, "\n[alerts.category_limits]");
        for (name, limit) in &a.category_limits {
            put!(
                out,
                "{} = {}",
                json_string(name),
                Item::Money(*limit).toml()
            );
        }
    }
    let e = &config.email;
    table(
        &mut out,
        "email",
        &[
            ("host", opt(e.host.as_deref())),
            ("port", Item::Int(e.port.into())),
            ("starttls", Item::Bool(e.starttls)),
            (
                "ca_file",
                e.ca_file.as_deref().map_or(Item::Unset, Item::Path),
            ),
            ("username", opt(e.username.as_deref())),
            ("from", opt(e.from.as_deref())),
            ("to", Item::Strs(&e.to)),
        ],
    );
    let s = &config.pubsub;
    table(
        &mut out,
        "pubsub",
        &[
            ("subscription", Item::Str(&s.subscription)),
            ("debounce_seconds", Item::Int(s.debounce_seconds.into())),
            ("max_wait_seconds", Item::Int(s.max_wait_seconds.into())),
        ],
    );
    secrets(&mut out, config, env);
    out
}

fn top_level(out: &mut String, config: &Config) {
    let state = if config.file_found {
        "found"
    } else {
        "not found; defaults"
    };
    put!(out, "# Config file: {} ({state})\n", config.file.display());
    let weekday = usize::try_from(config.week_start.to_monday_zero_offset()).expect("0..7");
    table(
        out,
        "",
        &[
            ("timezone", Item::Str(&config.timezone)),
            ("week_start", Item::Str(WEEKDAYS[weekday])),
            ("database", Item::Path(&config.database)),
        ],
    );
    let sandbox = config.database_for(PlaidEnvironment::Sandbox);
    put!(out, "# sandbox database (derived): {}", sandbox.display());
    table(out, "", &[("token_entry", Item::Str(&config.token_entry))]);
}

/// `[secrets]` when it names pass entries, then each secret's status as a comment.
fn secrets(out: &mut String, config: &Config, env: &Env) {
    if config.secrets.is_empty() {
        put!(out, "\n# Secrets (environment variables only)");
    } else {
        put!(out, "\n[secrets]");
        for (name, entry) in &config.secrets {
            put!(out, "{name} = {}", json_string(&format!("pass:{entry}")));
        }
        put!(out, "\n# Secrets (environment variables, then [secrets])");
    }
    for name in SecretName::ALL {
        let var = name.env_var();
        match (env_value(env, name), config.secrets.get(&name)) {
            (Some(_), _) => put!(out, "# {name}: *** (env {var})"),
            (None, Some(entry)) => put!(out, "# {name}: pass entry {entry} (env {var} unset)"),
            (None, None) => put!(out, "# {name}: unset (env {var})"),
        }
    }
}

/// `text` as a JSON string, which is also a TOML basic string. Escapes what Python's
/// `json.dumps(text, ensure_ascii=False)` escapes, so output matches the Python build.
pub(super) fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
