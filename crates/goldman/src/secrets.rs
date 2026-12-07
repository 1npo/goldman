//! Secrets: API keys, passwords, and the Plaid client ID.
//!
//! A secret comes from its environment variable, else from the `pass` entry that
//! `[secrets]` in `config.toml` names for it, decrypted with `gpg`. Secret values never
//! appear in `config.toml`, in `Debug` output, or in logs: every [`Secret`] registers
//! its value, and the log writer passes each line through [`redact`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};

use crate::config::Env;
use crate::error::{Error, Result};
use crate::services::gpg::{self, Gpg, GpgFailure, SystemGpg};

/// The secrets goldman uses.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum SecretName {
    PlaidClientId,
    PlaidSecret,
    SmtpPassword,
    TypesafeApiKey,
    GcpHomeKey,
}

impl SecretName {
    pub const ALL: [Self; 5] = [
        Self::PlaidClientId,
        Self::PlaidSecret,
        Self::SmtpPassword,
        Self::TypesafeApiKey,
        Self::GcpHomeKey,
    ];

    /// The name used in messages and as the key in `[secrets]`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlaidClientId => "plaid-client-id",
            Self::PlaidSecret => "plaid-secret",
            Self::SmtpPassword => "smtp-password",
            Self::TypesafeApiKey => "typesafe-api-key",
            Self::GcpHomeKey => "gcp-home-key",
        }
    }

    /// The environment variable that holds it.
    #[must_use]
    pub const fn env_var(self) -> &'static str {
        match self {
            Self::PlaidClientId => "PLAID_CLIENT_ID",
            Self::PlaidSecret => "PLAID_SECRET",
            Self::SmtpPassword => "SMTP_PASSWORD",
            Self::TypesafeApiKey => "TYPESAFE_API_KEY",
            Self::GcpHomeKey => "GCP_HOME_KEY",
        }
    }

    /// Whether the value spans lines (a JSON key file). For the others, only the first
    /// line of a pass entry counts, as `pass` itself treats it.
    const fn is_multiline(self) -> bool {
        matches!(self, Self::GcpHomeKey)
    }
}

impl fmt::Display for SecretName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Refused: text that names no [`SecretName`].
#[derive(Debug, PartialEq, Eq)]
pub struct UnknownSecret;

impl FromStr for SecretName {
    type Err = UnknownSecret;

    fn from_str(s: &str) -> Result<Self, UnknownSecret> {
        Self::ALL
            .into_iter()
            .find(|n| n.as_str() == s)
            .ok_or(UnknownSecret)
    }
}

// --- The wrapper and redaction ----------------------------------------------------

/// Values shorter than this are not redacted, so unrelated text isn't mangled.
const MIN_REDACT_CHARS: usize = 6;

/// Every secret value created so far, longest first.
static REGISTERED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// `text` with every registered secret value replaced by `***`.
#[must_use]
pub fn redact(text: &str) -> String {
    let registered = REGISTERED.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out = text.to_owned();
    for value in registered.iter() {
        if out.contains(value.as_str()) {
            out = out.replace(value.as_str(), "***");
        }
    }
    out
}

/// A secret string. `Debug` prints `Secret(***)`; [`Secret::expose`] gives the value.
/// There is deliberately no `Display`.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn new(value: String) -> Self {
        if value.chars().count() >= MIN_REDACT_CHARS {
            let mut registered = REGISTERED.lock().unwrap_or_else(PoisonError::into_inner);
            if !registered.contains(&value) {
                registered.push(value.clone());
                registered.sort_by_key(|v| std::cmp::Reverse(v.len()));
            }
        }
        Self(value)
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Compares in time that depends only on the lengths, not on where values differ.
impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0.as_bytes(), other.0.as_bytes());
        a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
    }
}

impl Eq for Secret {}

// --- Resolution -------------------------------------------------------------------

/// A `pass` password store.
pub trait PassStore {
    /// The decrypted text of `entry`, or `None` when it does not exist.
    fn read(&self, entry: &str) -> Result<Option<String>>;
}

/// Resolves secrets: the environment first, then the configured pass entries.
pub struct Secrets<'a> {
    env: &'a Env,
    entries: &'a BTreeMap<SecretName, String>,
    store: &'a dyn PassStore,
}

impl<'a> Secrets<'a> {
    #[must_use]
    pub fn new(
        env: &'a Env,
        entries: &'a BTreeMap<SecretName, String>,
        store: &'a dyn PassStore,
    ) -> Self {
        Self {
            env,
            entries,
            store,
        }
    }

    pub fn resolve(&self, name: SecretName) -> Result<Secret> {
        if let Some(value) = env_value(self.env, name) {
            return Ok(Secret::new(value.to_owned()));
        }
        let Some(entry) = self.entries.get(&name) else {
            return Err(Error::Secret(format!(
                "{name} is not set. Set the environment variable {}, \
                 or name a pass entry for it in [secrets].",
                name.env_var()
            )));
        };
        let Some(text) = self.store.read(entry)? else {
            return Err(Error::Secret(format!(
                "{name}: the pass entry {entry} does not exist."
            )));
        };
        let value = if name.is_multiline() {
            text.trim()
        } else {
            text.lines().next().unwrap_or("").trim()
        };
        if value.is_empty() {
            return Err(Error::Secret(format!(
                "{name}: the pass entry {entry} is empty."
            )));
        }
        Ok(Secret::new(value.to_owned()))
    }
}

/// The secret's environment variable, trimmed, when it holds a value.
#[must_use]
pub fn env_value(env: &Env, name: SecretName) -> Option<&str> {
    env.get(name.env_var())
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// Shown when gpg fails: usually the agent has no unlocked key.
pub const UNLOCK_HINT: &str =
    "If the password store is locked, run `encamp secrets unlock` and try again.";

/// The real store: `<store>/<entry>.gpg`, decrypted by running `gpg`. Honours
/// `PASSWORD_STORE_GPG_OPTS` as `pass` does.
pub struct GpgPass {
    store_dir: PathBuf,
    gpg_args: Vec<String>,
}

impl GpgPass {
    #[must_use]
    pub fn new(store_dir: PathBuf, env: &Env) -> Self {
        Self {
            store_dir,
            gpg_args: gpg::pass_args(env.get("PASSWORD_STORE_GPG_OPTS")),
        }
    }
}

impl PassStore for GpgPass {
    fn read(&self, entry: &str) -> Result<Option<String>> {
        let path = self.store_dir.join(format!("{entry}.gpg"));
        if !path.exists() {
            return Ok(None);
        }
        let mut args = self.gpg_args.clone();
        args.push("--decrypt".to_owned());
        args.push(path.to_string_lossy().into_owned());
        SystemGpg.run(&args, None).map(Some).map_err(|failure| {
            Error::Secret(match failure {
                GpgFailure::NotInstalled => {
                    format!("Cannot read the pass entry {entry}: gpg is not installed")
                }
                GpgFailure::TimedOut => {
                    format!("Timed out trying to read the pass entry {entry}. {UNLOCK_HINT}")
                }
                GpgFailure::Failed => format!("Cannot read the pass entry {entry}. {UNLOCK_HINT}"),
            })
        })
    }
}
