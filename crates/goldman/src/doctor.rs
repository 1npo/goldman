//! `goldman doctor`: checks that everything goldman needs is in place.
//!
//! Each check returns a [`Check`] and never fails: a problem becomes a `Fail` or `Warn`
//! with something to do about it. The functions here read nothing themselves; the
//! server gathers the facts (which secrets are set, what the token store holds, what
//! an SMTP login did) and passes them in, so these are tested without any of it.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::domain::{Item, ItemSource, ItemStatus};
use crate::secrets::SecretName;

/// The secrets Plaid needs; the others matter only for the feature that uses them.
const REQUIRED_SECRETS: [SecretName; 2] = [SecretName::PlaidClientId, SecretName::PlaidSecret];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Warn,
    Fail,
    Skip,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Warn => "WARN",
            Self::Fail => "FAIL",
            Self::Skip => "SKIP",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub status: Status,
    pub detail: String,
}

impl Check {
    #[must_use]
    pub fn new(name: &str, status: Status, detail: impl Into<String>) -> Self {
        Self {
            name: name.to_owned(),
            status,
            detail: detail.into(),
        }
    }
}

/// `OK    name: detail`, one line per check.
impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:<5} {}: {}",
            self.status.label(),
            self.name,
            self.detail
        )
    }
}

/// The server's webhook loop: running, retrying, or stopped.
#[must_use]
pub fn webhook_loop(state: &crate::server::runtime::WebhookState) -> Check {
    use crate::server::runtime::WebhookState as W;
    const NAME: &str = "webhook loop";
    match state {
        W::Off => Check::new(NAME, Status::Skip, "the server runs no webhook loop"),
        W::Starting => Check::new(NAME, Status::Ok, "starting; no pull has answered yet"),
        W::Running { since } => Check::new(NAME, Status::Ok, format!("pulling since {since}")),
        W::Retrying {
            message,
            failures,
            since,
        } => Check::new(
            NAME,
            if *failures >= 3 {
                Status::Fail
            } else {
                Status::Warn
            },
            format!("{failures} failed pulls since {since}: {message}"),
        ),
        W::Stopped { message, since } => Check::new(
            NAME,
            Status::Fail,
            format!("stopped at {since}: {message}; restart the server after fixing it"),
        ),
    }
}

/// True when no check failed (warnings and skips are fine).
#[must_use]
pub fn all_passed(checks: &[Check]) -> bool {
    checks.iter().all(|c| c.status != Status::Fail)
}

fn use_of(name: SecretName) -> &'static str {
    match name {
        SecretName::PlaidClientId | SecretName::PlaidSecret => "syncing and linking",
        SecretName::SmtpPassword => "email reports and alerts",
        SecretName::TypesafeApiKey => "decision model classification (Jev)",
        SecretName::GcpHomeKey => "the webhook listener",
    }
}

/// The configuration file: found, or defaults in use.
#[must_use]
pub fn check_config(file: &str, found: bool) -> Check {
    if found {
        Check::new("config", Status::Ok, file)
    } else {
        Check::new(
            "config",
            Status::Warn,
            format!("{file} not found; using defaults"),
        )
    }
}

/// One check per secret: whether it can be found. Values are never read into the result.
#[must_use]
pub fn check_secrets(is_set: impl Fn(SecretName) -> bool) -> Vec<Check> {
    SecretName::ALL
        .into_iter()
        .map(|name| {
            if is_set(name) {
                Check::new(name.as_str(), Status::Ok, "is set")
            } else {
                let status = if REQUIRED_SECRETS.contains(&name) {
                    Status::Fail
                } else {
                    Status::Warn
                };
                Check::new(
                    name.as_str(),
                    status,
                    format!("is not set (needed for {})", use_of(name)),
                )
            }
        })
        .collect()
}

/// The token store: `count` linked Items in `environment`, or why it can't be read.
#[must_use]
pub fn check_tokens(items: Result<usize, String>, location: &str, environment: &str) -> Check {
    match items {
        Err(e) => Check::new("token store", Status::Fail, e),
        Ok(0) => Check::new(
            "token store",
            Status::Warn,
            format!("{location} holds no {environment} Items (link one)"),
        ),
        Ok(n) => Check::new(
            "token store",
            Status::Ok,
            format!("{n} {environment} Item(s) in {location}"),
        ),
    }
}

/// The database: opened and read, or why not.
#[must_use]
pub fn check_database(opened: Result<(), String>, location: &str) -> Check {
    match opened {
        Ok(()) => Check::new(
            "database",
            Status::Ok,
            format!("{location} opens and reads"),
        ),
        Err(e) => Check::new(
            "database",
            Status::Fail,
            format!("cannot read {location}: {e}"),
        ),
    }
}

/// The linked Items in the database: any that need the user's attention.
#[must_use]
pub fn check_items(items: &[Item]) -> Check {
    let live: Vec<&Item> = items
        .iter()
        .filter(|i| i.status != ItemStatus::Removed && i.source == ItemSource::Plaid)
        .collect();
    if live.is_empty() {
        return Check::new("items", Status::Warn, "no linked Items in the database");
    }
    let bad: Vec<String> = live
        .iter()
        .filter(|i| i.status != ItemStatus::Ok)
        .map(|i| {
            format!(
                "{} ({})",
                i.institution_name.as_deref().unwrap_or(&i.item_id),
                i.status
            )
        })
        .collect();
    if bad.is_empty() {
        Check::new(
            "items",
            Status::Ok,
            format!("{} Item(s), all ok", live.len()),
        )
    } else {
        Check::new(
            "items",
            Status::Warn,
            format!("needs attention: {}", bad.join(", ")),
        )
    }
}

/// A service check: the result of trying it, or `None` when it isn't set up (skipped
/// with `skipped` as the reason).
#[must_use]
pub fn check_service(name: &str, tried: Option<Result<String, String>>, skipped: &str) -> Check {
    match tried {
        None => Check::new(name, Status::Skip, skipped),
        Some(Ok(detail)) => Check::new(name, Status::Ok, detail),
        Some(Err(e)) => Check::new(name, Status::Fail, e),
    }
}
