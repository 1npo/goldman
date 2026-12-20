//! Reading and validating `config.toml`.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};

use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use toml::{Table, Value};

use super::{
    AlertsConfig, AutoHours, ClientConfig, Config, DEFAULT_TOKEN_ENTRY, EmailConfig, Env,
    LinkConfig, Paths, PlaidConfig, PlaidEnvironment, PubSubConfig, ServerConfig, Theme,
};
use crate::domain::Money;
use crate::error::{Error, Result, quote};
use crate::secrets::SecretName;
use crate::system::Fs;

pub(super) const WEEKDAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];
const SECTIONS: [&str; 9] = [
    "plaid", "link", "alerts", "email", "pubsub", "secrets", "server", "client", "schedule",
];

pub(super) fn load(
    path: Option<&Path>,
    env: &Env,
    system_zone: &str,
    fs: &dyn Fs,
) -> Result<Config> {
    let paths = Paths::from_env(env);
    let file = match path
        .map(Path::to_path_buf)
        .or_else(|| env.get("GOLDMAN_CONFIG").map(PathBuf::from))
    {
        Some(p) => paths.expand(&p.to_string_lossy()),
        None => paths.config_dir.join("config.toml"),
    };
    let data = read_file(fs, &file)?;
    let file_found = data.is_some();
    let data = data.unwrap_or_default();
    let base = file.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut p = Parser {
        place: file.display().to_string(),
        base,
        paths: &paths,
        errors: Vec::new(),
    };

    reject_secrets(&data, "", &p.place)?;
    let secrets = p.secrets(data.get("secrets"))?;

    let mut top = Section::new(&data, "");
    top.used.extend(SECTIONS);
    let timezone = top.get(&mut p, "timezone", None, |_, v| timezone(v).map(Some));
    let timezone = timezone.unwrap_or_else(|| system_zone.to_owned());
    let week_start = top.get(&mut p, "week_start", Weekday::Monday, |_, v| week_start(v));
    let database = top.get(
        &mut p,
        "database",
        paths.data_dir.join("goldman.db"),
        Parser::path,
    );
    let token_entry = top.get(
        &mut p,
        "token_entry",
        DEFAULT_TOKEN_ENTRY.to_owned(),
        |_, v| pass_entry(v),
    );
    top.finish(&mut p);

    let plaid = plaid(&mut p, &data);
    let link = link(&mut p, &data);
    let alerts = alerts(&mut p, &data);
    let email = email(&mut p, &data);
    let pubsub = pubsub(&mut p, &data);
    let server = server(&mut p, &data);
    let client = client(&mut p, &data);
    let schedule = match data.get("schedule") {
        None => Table::new(),
        Some(Value::Table(t)) => t.clone(),
        Some(_) => {
            p.errors.push(format!(
                "{}: schedule must be a table ([schedule])",
                p.place
            ));
            Table::new()
        }
    };

    let mut config = Config {
        file,
        file_found,
        timezone,
        week_start,
        database,
        token_entry,
        plaid,
        link,
        alerts,
        email,
        pubsub,
        secrets,
        server,
        client,
        schedule,
        warnings: Vec::new(),
    };
    env_overrides(&mut p, env, &paths, &mut config);
    check_redirect_uri(&mut p, &mut config);
    if !p.errors.is_empty() {
        return Err(Error::Config(format!(
            "Invalid configuration:\n  {}",
            p.errors.join("\n  ")
        )));
    }
    Ok(config)
}

/// `GOLDMAN_DATABASE`, `GOLDMAN_TOKEN_ENTRY`, and `PLAID_ENV` beat the file.
fn env_overrides(p: &mut Parser<'_>, env: &Env, paths: &Paths, config: &mut Config) {
    if let Some(value) = env.get("GOLDMAN_DATABASE") {
        let cwd = std::env::current_dir().unwrap_or_default();
        config.database = normalize(&cwd.join(paths.expand(value)));
    }
    if let Some(value) = env.get("GOLDMAN_TOKEN_ENTRY") {
        match pass_entry(&Value::String(value.to_owned())) {
            Ok(entry) => config.token_entry = entry,
            Err(e) => p.errors.push(format!("GOLDMAN_TOKEN_ENTRY {e}")),
        }
    }
    if let Some(value) = env.get("PLAID_ENV") {
        match plaid_environment(&Value::String(value.to_owned())) {
            Ok(environment) => config.plaid.environment = environment,
            Err(_) => p
                .errors
                .push("PLAID_ENV must be one of sandbox, production".to_owned()),
        }
    }
}

/// `plaid.redirect_uri` is unused now, but a localhost one is still refused outside
/// sandbox, as before, so a file that failed to load still fails.
fn check_redirect_uri(p: &mut Parser<'_>, config: &mut Config) {
    let plaid = &config.plaid;
    if plaid.environment != PlaidEnvironment::Sandbox && is_local_http(&plaid.redirect_uri) {
        p.errors.push(format!(
            "{}: plaid.redirect_uri must be https:// in {} (http://localhost is sandbox-only)",
            p.place, plaid.environment
        ));
    } else if !plaid.redirect_uri.is_empty() {
        config.warnings.push(format!(
            "{}: plaid.redirect_uri is no longer used: OAuth redirects are not supported. \
             Remove it.",
            p.place
        ));
    }
}

/// `[plaid]`.
fn plaid(p: &mut Parser<'_>, data: &Table) -> PlaidConfig {
    let mut t = p.section(data, "plaid");
    let value = PlaidConfig {
        environment: t.get(p, "environment", PlaidEnvironment::Sandbox, |_, v| {
            plaid_environment(v)
        }),
        country_codes: t.get(p, "country_codes", vec!["US".to_owned()], |_, v| {
            nonempty(str_list(
                v,
                |c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase()),
                "ISO codes",
            )?)
        }),
        days_requested: t.get(p, "days_requested", 730, |_, v| int(v, 1, Some(730))),
        webhook_url: t.get(p, "webhook_url", String::new(), |_, v| https_url(v)),
        redirect_uri: t.get(p, "redirect_uri", String::new(), |_, v| redirect_uri(v)),
        refresh_enabled: t.get(p, "refresh_enabled", false, |_, v| boolean(v)),
    };
    t.finish(p);
    value
}

/// `[link]`.
fn link(p: &mut Parser<'_>, data: &Table) -> LinkConfig {
    let mut t = p.section(data, "link");
    let value = LinkConfig {
        port: t.get(p, "port", 8765, |_, v| int(v, 1, Some(65535))),
    };
    t.finish(p);
    value
}

/// `[alerts]`.
fn alerts(p: &mut Parser<'_>, data: &Table) -> AlertsConfig {
    let mut t = p.section(data, "alerts");
    let value = AlertsConfig {
        thresholds: t.get(p, "thresholds", vec![0.5, 0.8, 1.0], |_, v| thresholds(v)),
        single_charge_over: t.get(p, "single_charge_over", Money::usd(25_000), |_, v| {
            positive_money(v)
        }),
        category_limits: t.get(p, "category_limits", BTreeMap::new(), |_, v| {
            category_limits(v)
        }),
    };
    t.finish(p);
    value
}

/// `[email]`.
fn email(p: &mut Parser<'_>, data: &Table) -> EmailConfig {
    let mut t = p.section(data, "email");
    let value = EmailConfig {
        host: t.get(p, "host", None, |_, v| string(v).map(Some)),
        port: t.get(p, "port", 1025, |_, v| int(v, 1, Some(65535))),
        starttls: t.get(p, "starttls", true, |_, v| boolean(v)),
        ca_file: t.get(p, "ca_file", None, |p, v| p.path(v).map(Some)),
        username: t.get(p, "username", None, |_, v| string(v).map(Some)),
        from: t.get(p, "from", None, |_, v| string(v).map(Some)),
        to: t.get(p, "to", Vec::new(), |_, v| {
            str_list(v, |a| a.contains('@'), "email addresses")
        }),
    };
    t.finish(p);
    value
}

/// `[pubsub]`.
fn pubsub(p: &mut Parser<'_>, data: &Table) -> PubSubConfig {
    let mut t = p.section(data, "pubsub");
    let value = PubSubConfig {
        subscription: t.get(p, "subscription", "goldman-plaid".to_owned(), |_, v| {
            string(v)
        }),
        debounce_seconds: t.get(p, "debounce_seconds", 15, |_, v| int(v, 0, None)),
        max_wait_seconds: t.get(p, "max_wait_seconds", 60, |_, v| int(v, 0, None)),
    };
    if value.max_wait_seconds < value.debounce_seconds {
        t.error(
            p,
            "max_wait_seconds",
            "must be at least pubsub.debounce_seconds",
        );
    }
    t.finish(p);
    value
}

/// `[server]`.
fn server(p: &mut Parser<'_>, data: &Table) -> ServerConfig {
    let mut t = p.section(data, "server");
    let value = ServerConfig {
        bind: t.get(p, "bind", None, |_, v| ip_addr(v).map(Some)),
        port: t.get(p, "port", None, |_, v| int(v, 1, Some(65535)).map(Some)),
    };
    t.finish(p);
    value
}

/// `[client]`.
fn client(p: &mut Parser<'_>, data: &Table) -> ClientConfig {
    let mut t = p.section(data, "client");
    let mut value = ClientConfig {
        url: t.get(p, "url", None, |_, v| {
            https_url(v).map(|u| Some(u).filter(|u| !u.is_empty()))
        }),
        fingerprint: t.get(p, "fingerprint", None, |_, v| string(v).map(Some)),
        theme: t.get(p, "theme", Theme::System, |_, v| theme(v)),
        auto_hours: AutoHours::default(),
    };
    let default = AutoHours::default();
    let before = p.errors.len();
    let [day, dusk, night] = AutoHours::KEYS;
    let day = t.get(p, day, default.day, |_, v| time_of_day(v));
    let dusk = t.get(p, dusk, default.dusk, |_, v| time_of_day(v));
    let night = t.get(p, night, default.night, |_, v| time_of_day(v));
    // Only judge the order when every time parsed: a bad time is already reported.
    if p.errors.len() == before {
        match AutoHours::new(day, dusk, night) {
            Ok(hours) => value.auto_hours = hours,
            Err(message) => p.errors.push(format!("{}: {message}", p.place)),
        }
    }
    t.finish(p);
    value
}

/// The file's table, `None` when it doesn't exist.
fn read_file(fs: &dyn Fs, path: &Path) -> Result<Option<Table>> {
    let bytes = match fs.read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(Error::Config(format!(
                "Cannot read config file {}: {}",
                path.display(),
                os_message(&e)
            )));
        }
    };
    let invalid = |e: &dyn std::fmt::Display| {
        Error::Config(format!(
            "{}: invalid TOML: {}",
            path.display(),
            e.to_string().trim_end()
        ))
    };
    let text = String::from_utf8(bytes).map_err(|e| invalid(&e))?;
    text.parse::<Table>().map(Some).map_err(|e| invalid(&e))
}

/// The OS's description of an I/O error without Rust's ` (os error N)` suffix, as
/// Python's `strerror` gives it.
fn os_message(e: &io::Error) -> String {
    let text = e.to_string();
    match text.find(" (os error ") {
        Some(i) => text[..i].to_owned(),
        None => text,
    }
}

/// Collects problems across the whole file.
struct Parser<'a> {
    /// The file, as messages name it.
    place: String,
    /// Relative paths in the file are relative to this directory.
    base: PathBuf,
    paths: &'a Paths,
    errors: Vec<String>,
}

impl Parser<'_> {
    fn section<'t>(&mut self, data: &'t Table, name: &'static str) -> Section<'t> {
        static EMPTY: std::sync::LazyLock<Table> = std::sync::LazyLock::new(Table::new);
        match data.get(name) {
            None => Section::new(&EMPTY, name),
            Some(Value::Table(t)) => Section::new(t, name),
            Some(_) => {
                self.errors
                    .push(format!("{}: {name} must be a table ([{name}])", self.place));
                Section::new(&EMPTY, name)
            }
        }
    }

    fn path(&mut self, value: &Value) -> Result<PathBuf, String> {
        let path = self.paths.expand(&string(value)?);
        Ok(normalize(&if path.is_absolute() {
            path
        } else {
            self.base.join(path)
        }))
    }

    /// `[secrets]`: each known secret name may name a pass entry as `"pass:<entry>"`.
    /// Anything else could be a secret value, so it is refused without echoing it.
    fn secrets(&mut self, value: Option<&Value>) -> Result<BTreeMap<SecretName, String>> {
        let mut found = BTreeMap::new();
        let Some(Value::Table(table)) = value else {
            return Ok(found);
        };
        for (key, value) in table {
            let Some(entry) = value.as_str().and_then(|v| v.strip_prefix("pass:")) else {
                return Err(secret_in_file(&self.place, &format!("secrets.{key}")));
            };
            let Ok(name) = key.parse::<SecretName>() else {
                self.errors
                    .push(format!("{}: unknown key secrets.{key}", self.place));
                continue;
            };
            match pass_entry(&Value::String(entry.to_owned())) {
                Ok(entry) => {
                    found.insert(name, entry);
                }
                Err(_) => self.errors.push(format!(
                    "{}: secrets.{key} must name a pass entry, such as \"pass:goldman/{key}\"",
                    self.place
                )),
            }
        }
        Ok(found)
    }
}

/// One table being read: typed getters that record errors, then unknown keys.
struct Section<'t> {
    data: &'t Table,
    /// `""` for the top level, else the table's name.
    name: &'static str,
    used: HashSet<&'static str>,
}

impl<'t> Section<'t> {
    fn new(data: &'t Table, name: &'static str) -> Self {
        Self {
            data,
            name,
            used: HashSet::new(),
        }
    }

    fn key(&self, key: &str) -> String {
        if self.name.is_empty() {
            key.to_owned()
        } else {
            format!("{}.{key}", self.name)
        }
    }

    fn error(&self, p: &mut Parser<'_>, key: &str, message: &str) {
        p.errors
            .push(format!("{}: {} {message}", p.place, self.key(key)));
    }

    fn get<'p, T>(
        &mut self,
        p: &mut Parser<'p>,
        key: &'static str,
        default: T,
        convert: impl FnOnce(&mut Parser<'p>, &Value) -> Result<T, String>,
    ) -> T {
        self.used.insert(key);
        let Some(value) = self.data.get(key) else {
            return default;
        };
        match convert(p, value) {
            Ok(v) => v,
            Err(message) => {
                self.error(p, key, &message);
                default
            }
        }
    }

    fn finish(self, p: &mut Parser<'_>) {
        for key in self.data.keys() {
            if !self.used.contains(key.as_str()) {
                p.errors
                    .push(format!("{}: unknown key {}", p.place, self.key(key)));
            }
        }
    }
}

// --- Secrets in the file ------------------------------------------------------------

fn looks_secret(key: &str) -> bool {
    let key = key.to_lowercase();
    let secretish = [
        "secret",
        "password",
        "passwd",
        "apikey",
        "api_key",
        "token",
        "private_key",
        "credential",
    ]
    .iter()
    .any(|word| key.contains(word));
    secretish && !key.ends_with("_file") && !key.ends_with("_entry")
}

fn secret_in_file(place: &str, key: &str) -> Error {
    let vars: Vec<_> = SecretName::ALL.iter().map(|n| n.env_var()).collect();
    Error::Secret(format!(
        "{place}: {key} looks like a secret. Secrets never go in config.toml; set its \
         environment variable ({}) or name a pass entry for it in [secrets], such as \
         plaid-secret = \"pass:goldman/plaid-secret\".",
        vars.join(", ")
    ))
}

/// Refuses any key that looks like it holds a secret value, outside `[secrets]`.
fn reject_secrets(data: &Table, prefix: &str, place: &str) -> Result<()> {
    for (key, value) in data {
        if prefix.is_empty() && key == "secrets" && value.is_table() {
            continue;
        }
        if let Value::Table(table) = value {
            reject_secrets(table, &format!("{prefix}{key}."), place)?;
        } else if looks_secret(key) {
            return Err(secret_in_file(place, &format!("{prefix}{key}")));
        }
    }
    Ok(())
}

// --- Converters -------------------------------------------------------------------

fn string(value: &Value) -> Result<String, String> {
    match value.as_str() {
        Some(s) if !s.is_empty() => Ok(s.to_owned()),
        _ => Err("must be a non-empty string".to_owned()),
    }
}

fn string_or_empty(value: &Value) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "must be a string".to_owned())
}

fn timezone(value: &Value) -> Result<String, String> {
    let name = string(value)?;
    match TimeZone::get(&name) {
        Ok(_) => Ok(name),
        Err(_) => Err(format!("is not a known IANA time zone: {}", quote(&name))),
    }
}

fn pass_entry(value: &Value) -> Result<String, String> {
    let name = string(value)?;
    let name = name.trim_matches('/');
    if name.is_empty() || name.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err("must be a pass entry name such as \"goldman/token.json\"".to_owned());
    }
    Ok(name.to_owned())
}

fn int<T: TryFrom<i64>>(value: &Value, low: i64, high: Option<i64>) -> Result<T, String> {
    let Value::Integer(n) = *value else {
        return Err("must be an integer".to_owned());
    };
    if n < low || high.is_some_and(|h| n > h) {
        let bounds = match high {
            Some(h) => format!("between {low} and {h}"),
            None => format!("at least {low}"),
        };
        return Err(format!("must be {bounds} (got {n})"));
    }
    T::try_from(n).map_err(|_| format!("is too large (got {n})"))
}

fn boolean(value: &Value) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| "must be true or false".to_owned())
}

fn choice<'o>(value: &Value, options: &[&'o str]) -> Result<&'o str, String> {
    value
        .as_str()
        .and_then(|v| options.iter().find(|o| o.eq_ignore_ascii_case(v)).copied())
        .ok_or_else(|| format!("must be one of {}", options.join(", ")))
}

fn plaid_environment(value: &Value) -> Result<PlaidEnvironment, String> {
    Ok(match choice(value, &["sandbox", "production"])? {
        "sandbox" => PlaidEnvironment::Sandbox,
        _ => PlaidEnvironment::Production,
    })
}

fn theme(value: &Value) -> Result<Theme, String> {
    value
        .as_str()
        .and_then(Theme::parse)
        .ok_or_else(|| format!("must be one of {}", Theme::NAMES.join(", ")))
}

fn time_of_day(value: &Value) -> Result<jiff::civil::Time, String> {
    super::parse_time(&string(value)?)
}

fn week_start(value: &Value) -> Result<Weekday, String> {
    let name = choice(value, &WEEKDAYS)?;
    let index = WEEKDAYS
        .iter()
        .position(|d| *d == name)
        .expect("a listed day");
    Ok(Weekday::Monday.wrapping_add(i64::try_from(index).expect("small")))
}

fn str_list(
    value: &Value,
    valid: impl Fn(&str) -> bool,
    what: &str,
) -> Result<Vec<String>, String> {
    let items: Option<Vec<String>> = value
        .as_array()
        .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect());
    let items = items.ok_or_else(|| "must be a list of strings".to_owned())?;
    let bad: Vec<&str> = items
        .iter()
        .map(String::as_str)
        .filter(|v| !valid(v))
        .collect();
    if !bad.is_empty() {
        return Err(format!(
            "has values that are not {what}: {}",
            bad.join(", ")
        ));
    }
    Ok(items)
}

fn nonempty(items: Vec<String>) -> Result<Vec<String>, String> {
    if items.is_empty() {
        Err("must not be empty".to_owned())
    } else {
        Ok(items)
    }
}

#[allow(clippy::cast_precision_loss)]
fn thresholds(value: &Value) -> Result<Vec<f64>, String> {
    let items = value.as_array().filter(|a| !a.is_empty());
    let items = items.ok_or_else(|| "must be a non-empty list of numbers".to_owned())?;
    let mut numbers = Vec::with_capacity(items.len());
    for item in items {
        let n = match *item {
            Value::Integer(i) => i as f64,
            Value::Float(f) => f,
            _ => f64::NAN,
        };
        if n.is_nan() || n <= 0.0 {
            return Err("must hold only numbers greater than 0, such as 0.8 for 80%".to_owned());
        }
        numbers.push(n);
    }
    numbers.sort_by(f64::total_cmp);
    numbers.dedup();
    Ok(numbers)
}

fn positive_money(value: &Value) -> Result<Money, String> {
    let Some(text) = value.as_str() else {
        return Err("must be a string such as \"250.00\" (not a TOML number)".to_owned());
    };
    let money =
        Money::parse(text).map_err(|_| format!("is not an amount of money: {}", quote(text)))?;
    if money.cents() <= 0 {
        return Err("must be greater than 0".to_owned());
    }
    Ok(money)
}

fn category_limits(value: &Value) -> Result<BTreeMap<String, Money>, String> {
    let Some(table) = value.as_table() else {
        return Err("must be a table of category name = \"amount\" pairs".to_owned());
    };
    let mut limits = BTreeMap::new();
    for (name, amount) in table {
        let money = positive_money(amount).map_err(|e| format!("{} {e}", quote(name)))?;
        limits.insert(name.trim().to_lowercase(), money);
    }
    Ok(limits)
}

fn https_url(value: &Value) -> Result<String, String> {
    let url = string_or_empty(value)?;
    if !url.is_empty() && !url.starts_with("https://") {
        return Err("must start with https://".to_owned());
    }
    Ok(url)
}

/// `http://localhost` or `http://127.0.0.1`, with an optional port, then `/` or the end.
fn is_local_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let Some(rest) = rest
        .strip_prefix("localhost")
        .or_else(|| rest.strip_prefix("127.0.0.1"))
    else {
        return false;
    };
    let rest = match rest.strip_prefix(':') {
        Some(port) => {
            let digits = port.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return false;
            }
            &port[digits..]
        }
        None => rest,
    };
    rest.is_empty() || rest.starts_with('/')
}

fn redirect_uri(value: &Value) -> Result<String, String> {
    let url = string_or_empty(value)?;
    if !url.is_empty() && !url.starts_with("https://") && !is_local_http(&url) {
        return Err("must start with https:// (http://localhost only in sandbox)".to_owned());
    }
    Ok(url)
}

fn ip_addr(value: &Value) -> Result<IpAddr, String> {
    value
        .as_str()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| "must be an IP address, such as \"0.0.0.0\"".to_owned())
}

/// `path` with repeated separators and `.` parts removed, as Python's `pathlib` shows
/// paths. `..` stays.
fn normalize(path: &Path) -> PathBuf {
    let out: PathBuf = path
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect();
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}
