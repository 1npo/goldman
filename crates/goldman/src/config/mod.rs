//! `config.toml`, environment overrides, and where files live.
//!
//! Environment overrides beat the file, which beats the built-in defaults. A missing
//! file is fine: every key has a default. Validation collects every problem and
//! reports them together. Secret values are refused anywhere in the file; `[secrets]`
//! may only name `pass` entries.

pub mod client;
pub mod edit;
mod env;
mod load;
mod paths;
mod render;

use std::collections::BTreeMap;
use std::fmt;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use jiff::civil::Weekday;
use jiff::tz::TimeZone;

pub use env::Env;
pub use paths::{APP_NAME, Paths};

use crate::domain::Money;
use crate::error::{Error, Result};
use crate::secrets::SecretName;
use crate::system::{Fs, OsFs};

/// The pass entry that holds Plaid access tokens, unless configured otherwise.
pub const DEFAULT_TOKEN_ENTRY: &str = "goldman/token.json";

/// The effective configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The file that was read, or would have been.
    pub file: PathBuf,
    pub file_found: bool,
    /// An IANA time zone name.
    pub timezone: String,
    pub week_start: Weekday,
    /// The production database; the sandbox one sits beside it ([`Config::database_for`]).
    pub database: PathBuf,
    pub token_entry: String,
    pub plaid: PlaidConfig,
    pub link: LinkConfig,
    pub alerts: AlertsConfig,
    pub email: EmailConfig,
    pub pubsub: PubSubConfig,
    /// The pass entry named for each secret in `[secrets]`.
    pub secrets: BTreeMap<SecretName, String>,
    pub server: ServerConfig,
    pub client: ClientConfig,
    /// `[schedule]`, kept as written until the server reads it.
    pub schedule: toml::Table,
    /// Problems that don't stop goldman, such as keys that are no longer used.
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaidEnvironment {
    Sandbox,
    Production,
}

impl PlaidEnvironment {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::Production => "production",
        }
    }
}

impl fmt::Display for PlaidEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaidConfig {
    pub environment: PlaidEnvironment,
    pub country_codes: Vec<String>,
    pub days_requested: u16,
    pub webhook_url: String,
    /// No longer used (OAuth redirects are not supported); kept so old files load.
    pub redirect_uri: String,
    pub refresh_enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkConfig {
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AlertsConfig {
    /// Sorted, without duplicates.
    pub thresholds: Vec<f64>,
    pub single_charge_over: Money,
    /// Single-charge limits by lower-cased category name; each replaces the default.
    pub category_limits: BTreeMap<String, Money>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EmailConfig {
    pub host: Option<String>,
    pub port: u16,
    pub starttls: bool,
    pub ca_file: Option<PathBuf>,
    pub username: Option<String>,
    pub from: Option<String>,
    pub to: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PubSubConfig {
    pub subscription: String,
    pub debounce_seconds: u32,
    pub max_wait_seconds: u32,
}

/// `[server]`: read now, used once `goldman server` exists.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ServerConfig {
    pub bind: Option<IpAddr>,
    pub port: Option<u16>,
}

/// `[client]`: read now, used once the client connects to a server.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ClientConfig {
    pub url: Option<String>,
    pub fingerprint: Option<String>,
    pub theme: Theme,
    pub auto_hours: AutoHours,
}

/// What the UI is themed as. `System` follows the desktop (day or night); `Auto` follows
/// the time of day ([`AutoHours`]). The config also reads `light` as `Day` and `dark` as
/// `Night`, the words from before the themes were renamed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    #[default]
    System,
    Day,
    Dusk,
    Night,
    Auto,
}

impl Theme {
    /// Every word `[client] theme` is written as, in the order the UI lists them.
    pub const NAMES: [&'static str; 5] = ["system", "day", "dusk", "night", "auto"];

    /// The word `[client] theme` takes.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Day => "day",
            Self::Dusk => "dusk",
            Self::Night => "night",
            Self::Auto => "auto",
        }
    }

    /// The theme a word names: the five current words, and the old `light` and `dark`.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        let word = word.to_ascii_lowercase();
        Some(match word.as_str() {
            "system" => Self::System,
            "day" | "light" => Self::Day,
            "dusk" => Self::Dusk,
            "night" | "dark" => Self::Night,
            "auto" => Self::Auto,
            _ => return None,
        })
    }
}

/// When `auto` switches theme: day from `day`, dusk from `dusk`, night from `night`, and
/// back to day at `day` (night wraps midnight). Strictly increasing within one day.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AutoHours {
    pub day: jiff::civil::Time,
    pub dusk: jiff::civil::Time,
    pub night: jiff::civil::Time,
}

impl Default for AutoHours {
    fn default() -> Self {
        Self {
            day: jiff::civil::time(7, 0, 0, 0),
            dusk: jiff::civil::time(18, 0, 0, 0),
            night: jiff::civil::time(21, 0, 0, 0),
        }
    }
}

impl AutoHours {
    /// The `[client]` keys, in day, dusk, night order.
    pub const KEYS: [&'static str; 3] = ["auto_day_from", "auto_dusk_from", "auto_night_from"];

    /// The three times, refused unless `day < dusk < night`. The message names the keys.
    pub fn new(
        day: jiff::civil::Time,
        dusk: jiff::civil::Time,
        night: jiff::civil::Time,
    ) -> Result<Self, String> {
        if day < dusk && dusk < night {
            Ok(Self { day, dusk, night })
        } else {
            Err(format!(
                "client.{}, client.{}, and client.{} must be strictly increasing (day, then \
                 dusk, then night, within one day)",
                Self::KEYS[0],
                Self::KEYS[1],
                Self::KEYS[2]
            ))
        }
    }

    /// The three times as `"HH:MM"` strings, in day, dusk, night order.
    #[must_use]
    pub fn to_strings(self) -> [String; 3] {
        [self.day, self.dusk, self.night].map(format_time)
    }

    /// Parses three `"HH:MM"` strings and checks their order.
    pub fn parse(day: &str, dusk: &str, night: &str) -> Result<Self, String> {
        let time = |t: &str| parse_time(t).map_err(|m| format!("A time {m}"));
        Self::new(time(day)?, time(dusk)?, time(night)?)
    }
}

/// `"HH:MM"`, 24-hour: two digits, a colon, two digits.
pub fn parse_time(text: &str) -> Result<jiff::civil::Time, String> {
    let bad = || format!("must be a time of day as HH:MM, 00:00 to 23:59 (got {text:?})");
    let b = text.as_bytes();
    if b.len() != 5 || b[2] != b':' || ![0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit()) {
        return Err(bad());
    }
    let hour: i8 = text[..2].parse().map_err(|_| bad())?;
    let minute: i8 = text[3..].parse().map_err(|_| bad())?;
    if hour > 23 || minute > 59 {
        return Err(bad());
    }
    Ok(jiff::civil::time(hour, minute, 0, 0))
}

fn format_time(t: jiff::civil::Time) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

impl Config {
    /// Loads the configuration. `path` beats `$GOLDMAN_CONFIG`, which beats
    /// `<config dir>/config.toml`. Without a `timezone` key, the system's zone is used.
    pub fn load(path: Option<&Path>, env: &Env) -> Result<Self> {
        Self::load_in(
            path,
            env,
            &system_timezone(env, Path::new("/etc/localtime")),
        )
    }

    /// [`Config::load`] with `system_zone` as the zone when the file names none.
    pub fn load_in(path: Option<&Path>, env: &Env, system_zone: &str) -> Result<Self> {
        Self::load_with(path, env, system_zone, &OsFs)
    }

    /// [`Config::load_in`], reading the file through `fs` (a fake, in unit tests).
    pub fn load_with(
        path: Option<&Path>,
        env: &Env,
        system_zone: &str,
        fs: &dyn Fs,
    ) -> Result<Self> {
        load::load(path, env, system_zone, fs)
    }

    /// The database for a Plaid environment: production uses `database`; sandbox uses
    /// the same name with `-sandbox` before the extension, beside it.
    #[must_use]
    pub fn database_for(&self, environment: PlaidEnvironment) -> PathBuf {
        match environment {
            PlaidEnvironment::Production => self.database.clone(),
            PlaidEnvironment::Sandbox => {
                let stem = self
                    .database
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy();
                let name = match self.database.extension() {
                    Some(ext) => format!("{stem}-sandbox.{}", ext.to_string_lossy()),
                    None => format!("{stem}-sandbox"),
                };
                self.database.with_file_name(name)
            }
        }
    }

    /// The database for the configured Plaid environment.
    #[must_use]
    pub fn active_database(&self) -> PathBuf {
        self.database_for(self.plaid.environment)
    }

    pub fn zone(&self) -> Result<TimeZone> {
        TimeZone::get(&self.timezone)
            .map_err(|e| Error::Config(format!("Cannot load the time zone {}: {e}", self.timezone)))
    }

    /// The effective configuration as TOML that loads back to the same settings, for
    /// `goldman config show`. Unset values and secret status are comments; secret
    /// values never appear.
    #[must_use]
    pub fn render(&self, env: &Env) -> String {
        render::render(self, env)
    }
}

/// The system's IANA zone name: `$TZ` (unless it is a path), else the name the
/// `localtime` symlink points at under `zoneinfo/`, else `UTC`.
#[must_use]
pub fn system_timezone(env: &Env, localtime: &Path) -> String {
    if let Some(tz) = env.get("TZ").map(|tz| tz.strip_prefix(':').unwrap_or(tz))
        && !tz.is_empty()
        && !tz.starts_with('/')
    {
        return tz.to_owned();
    }
    if cfg!(windows) {
        return TimeZone::try_system()
            .ok()
            .and_then(|tz| tz.iana_name().map(str::to_owned))
            .unwrap_or_else(|| "UTC".to_owned());
    }
    let Ok(target) = localtime.canonicalize() else {
        return "UTC".to_owned();
    };
    let target = target.to_string_lossy();
    match target.split_once("zoneinfo/") {
        Some((_, name)) if !name.is_empty() => name.to_owned(),
        _ => "UTC".to_owned(),
    }
}
