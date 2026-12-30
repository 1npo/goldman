//! Loading `config.toml` with environment overrides, and rendering it for
//! `goldman config show`.

// The validation cases are one long table, which reads better than many functions.
#![allow(clippy::too_many_lines)]

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use goldman::Error;
use goldman::config::{AutoHours, Config, Env, PlaidEnvironment, Theme};
use goldman::domain::Money;
use jiff::civil::Weekday;

use crate::fakes::MemFs;

/// A home directory in memory and an environment that points at it.
struct Home {
    fs: Arc<MemFs>,
    env: Env,
}

// `home` and `tmp` take `self` so the tests read the same as when they held a real directory.
#[allow(clippy::unused_self)]
impl Home {
    fn new() -> Self {
        let home = Self::root().join("home");
        let mut env = Env::from_pairs([("TZ", "America/New_York")]);
        env.set("HOME", home.to_str().unwrap());
        env.set("USERPROFILE", home.to_str().unwrap());
        env.set("APPDATA", home.join("AppData").to_str().unwrap());
        Self {
            fs: Arc::new(MemFs::new()),
            env,
        }
    }

    /// A directory that exists nowhere.
    fn root() -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            r"C:\goldman-test"
        } else {
            "/goldman-test"
        })
    }

    fn home(&self) -> PathBuf {
        Self::root().join("home")
    }

    fn tmp(&self) -> PathBuf {
        Self::root()
    }

    /// Where goldman looks for `config.toml` when told nothing.
    fn default_config(&self) -> PathBuf {
        if cfg!(windows) {
            self.home().join(r"AppData\goldman\config.toml")
        } else {
            self.home().join(".config/goldman/config.toml")
        }
    }

    fn default_data_dir(&self) -> PathBuf {
        if cfg!(windows) {
            self.home().join(r"AppData\goldman")
        } else {
            self.home().join(".local/share/goldman")
        }
    }

    fn write(&self, text: &str) -> PathBuf {
        let path = self.default_config();
        self.fs.put(&path, text);
        path
    }

    fn load(&self) -> Result<Config, Error> {
        self.load_in(None, "Etc/Zulu")
    }

    fn load_in(&self, path: Option<&Path>, zone: &str) -> Result<Config, Error> {
        Config::load_with(path, &self.env, zone, &*self.fs)
    }
}

fn config_message(result: Result<Config, Error>) -> String {
    match result {
        Err(Error::Config(message)) => message,
        other => panic!("expected a config error, got {other:?}"),
    }
}

fn secret_message(result: Result<Config, Error>) -> String {
    match result {
        Err(Error::Secret(message)) => message,
        other => panic!("expected a secret error, got {other:?}"),
    }
}

#[test]
fn a_missing_default_file_gives_defaults() {
    let h = Home::new();

    let config = h.load().unwrap();

    assert_eq!(config.file, h.default_config());
    assert!(!config.file_found);
    assert_eq!(config.timezone, "Etc/Zulu");
    assert_eq!(config.week_start, Weekday::Monday);
    assert_eq!(config.database, h.default_data_dir().join("goldman.db"));
    assert_eq!(config.token_entry, "goldman/token.json");
    assert_eq!(config.plaid.environment, PlaidEnvironment::Sandbox);
    assert_eq!(config.plaid.country_codes, ["US"]);
    assert_eq!(config.plaid.days_requested, 730);
    assert_eq!(config.plaid.webhook_url, "");
    assert_eq!(config.plaid.redirect_uri, "");
    assert!(!config.plaid.refresh_enabled);
    assert_eq!(config.link.port, 8765);
    assert_eq!(config.alerts.thresholds, [0.5, 0.8, 1.0]);
    assert_eq!(config.alerts.single_charge_over, Money::usd(25_000));
    assert!(config.alerts.category_limits.is_empty());
    assert_eq!(config.email.host, None);
    assert_eq!(config.email.port, 1025);
    assert!(config.email.starttls);
    assert!(config.email.to.is_empty());
    assert_eq!(config.pubsub.subscription, "goldman-plaid");
    assert_eq!(config.pubsub.debounce_seconds, 15);
    assert_eq!(config.pubsub.max_wait_seconds, 60);
    assert!(config.secrets.is_empty());
    assert_eq!(config.server.port, None);
    assert_eq!(config.client.url, None);
    assert_eq!(config.client.theme, Theme::System);
    assert_eq!(config.client.auto_hours, AutoHours::default());
    assert!(config.warnings.is_empty());
}

#[test]
fn a_missing_explicit_file_gives_defaults() {
    let h = Home::new();
    let path = h.tmp().join("nonexistent.toml");

    let config = h.load_in(Some(&path), "UTC").unwrap();

    assert_eq!(config.file, path);
    assert!(!config.file_found);
}

#[cfg(unix)]
#[test]
fn xdg_dirs_move_the_default_paths() {
    let mut h = Home::new();
    let tmp = h.tmp();
    h.env
        .set("XDG_CONFIG_HOME", tmp.join("cfg").to_str().unwrap());
    h.env
        .set("XDG_DATA_HOME", tmp.join("data").to_str().unwrap());

    let config = h.load().unwrap();

    assert_eq!(config.file, tmp.join("cfg/goldman/config.toml"));
    assert_eq!(config.database, tmp.join("data/goldman/goldman.db"));
}

#[test]
fn goldman_config_names_the_file() {
    let mut h = Home::new();
    let path = h.tmp().join("elsewhere.toml");
    h.fs.put(&path, "[link]\nport = 9000\n");
    h.env.set("GOLDMAN_CONFIG", path.to_str().unwrap());

    let config = h.load().unwrap();

    assert_eq!(config.file, path);
    assert_eq!(config.link.port, 9000);
}

#[test]
fn an_explicit_path_beats_goldman_config() {
    let mut h = Home::new();
    h.fs.put(h.tmp().join("a.toml"), "[link]\nport = 9001\n");
    h.fs.put(h.tmp().join("b.toml"), "[link]\nport = 9002\n");
    let b = h.tmp().join("b.toml");
    h.env.set("GOLDMAN_CONFIG", b.to_str().unwrap());

    let config = h.load_in(Some(&h.tmp().join("a.toml")), "UTC").unwrap();

    assert_eq!(config.link.port, 9001);
}

const FULL: &str = r#"
timezone = "Europe/London"
week_start = "Sunday"
database = "~/data/g.db"
token_entry = "money/tokens.json"

[plaid]
environment = "production"
country_codes = ["US", "CA"]
days_requested = 365
webhook_url = "https://relay.example.com/plaid"
redirect_uri = "https://host.example.ts.net/oauth-return"
refresh_enabled = true

[link]
port = 9999

[alerts]
thresholds = [1.0, 0.75]
single_charge_over = "1,000.00"

[alerts.category_limits]
dining = "50.00"
"Eating Out" = "75"

[email]
host = "192.168.1.10"
port = 1026
starttls = false
ca_file = "bridge-cert.pem"
username = "me@example.com"
from = "goldman@example.com"
to = ["me@example.com", "partner@example.com"]

[pubsub]
subscription = "goldman-sub"
debounce_seconds = 5
max_wait_seconds = 30

[secrets]
plaid-secret = "pass:plaid/secret"
smtp-password = "pass:mail/bridge"

[server]
bind = "127.0.0.1"
port = 8443

[client]
url = "https://nas.local:8443"
fingerprint = "AB:CD"
theme = "dark"

[schedule]
anything = "until phase 4 defines it"
"#;

#[test]
fn a_full_file_is_loaded() {
    let h = Home::new();
    let path = h.write(FULL);

    let config = h.load().unwrap();

    assert!(config.file_found);
    assert_eq!(config.timezone, "Europe/London");
    assert_eq!(config.week_start, Weekday::Sunday);
    assert_eq!(config.database, h.home().join("data").join("g.db"));
    assert_eq!(config.token_entry, "money/tokens.json");
    assert_eq!(config.plaid.environment, PlaidEnvironment::Production);
    assert_eq!(config.plaid.country_codes, ["US", "CA"]);
    assert_eq!(config.plaid.days_requested, 365);
    assert_eq!(config.plaid.webhook_url, "https://relay.example.com/plaid");
    assert_eq!(
        config.plaid.redirect_uri,
        "https://host.example.ts.net/oauth-return"
    );
    assert!(config.plaid.refresh_enabled);
    assert_eq!(config.link.port, 9999);
    assert_eq!(config.alerts.thresholds, [0.75, 1.0]);
    assert_eq!(config.alerts.single_charge_over, Money::usd(100_000));
    assert_eq!(
        config.alerts.category_limits.iter().collect::<Vec<_>>(),
        [
            (&"dining".to_owned(), &Money::usd(5000)),
            (&"eating out".to_owned(), &Money::usd(7500))
        ]
    );
    assert_eq!(config.email.host.as_deref(), Some("192.168.1.10"));
    assert_eq!(config.email.port, 1026);
    assert!(!config.email.starttls);
    assert_eq!(
        config.email.ca_file,
        Some(path.parent().unwrap().join("bridge-cert.pem"))
    );
    assert_eq!(config.email.username.as_deref(), Some("me@example.com"));
    assert_eq!(config.email.from.as_deref(), Some("goldman@example.com"));
    assert_eq!(config.email.to, ["me@example.com", "partner@example.com"]);
    assert_eq!(config.pubsub.subscription, "goldman-sub");
    assert_eq!(config.pubsub.debounce_seconds, 5);
    assert_eq!(config.pubsub.max_wait_seconds, 30);
    assert_eq!(
        config
            .secrets
            .iter()
            .map(|(n, e)| (n.as_str(), e.as_str()))
            .collect::<Vec<_>>(),
        [
            ("plaid-secret", "plaid/secret"),
            ("smtp-password", "mail/bridge")
        ]
    );
    assert_eq!(config.server.bind, Some("127.0.0.1".parse().unwrap()));
    assert_eq!(config.server.port, Some(8443));
    assert_eq!(config.client.url.as_deref(), Some("https://nas.local:8443"));
    assert_eq!(config.client.fingerprint.as_deref(), Some("AB:CD"));
    assert_eq!(config.client.theme, Theme::Night);
}

#[test]
fn an_unused_redirect_uri_is_accepted_with_a_warning() {
    let h = Home::new();
    h.write("[plaid]\nredirect_uri = \"https://host.example.ts.net/oauth-return\"\n");

    let config = h.load().unwrap();

    assert_eq!(config.warnings.len(), 1);
    assert!(config.warnings[0].contains("plaid.redirect_uri is no longer used"));
}

/// CONFIG-B001.
#[test]
fn environment_overrides_beat_the_file() {
    let mut h = Home::new();
    h.write(
        "database = \"/from/file.db\"\ntoken_entry = \"from/file.json\"\n\
         [plaid]\nenvironment = \"sandbox\"\n",
    );
    let db = h.tmp().join("env.db");
    h.env.set("GOLDMAN_DATABASE", db.to_str().unwrap());
    h.env.set("GOLDMAN_TOKEN_ENTRY", "from/env.json");
    h.env.set("PLAID_ENV", "Production");

    let config = h.load().unwrap();

    assert_eq!(config.database, db);
    assert_eq!(config.token_entry, "from/env.json");
    assert_eq!(config.plaid.environment, PlaidEnvironment::Production);
}

#[test]
fn a_tilde_in_an_override_uses_home() {
    let mut h = Home::new();
    h.env.set("GOLDMAN_DATABASE", "~/money/g.db");

    let config = h.load().unwrap();

    assert_eq!(config.database, h.home().join("money").join("g.db"));
}

#[test]
fn an_empty_override_is_ignored() {
    let mut h = Home::new();
    h.write("[plaid]\nenvironment = \"production\"\n");
    h.env.set("PLAID_ENV", "");

    let config = h.load().unwrap();

    assert_eq!(config.plaid.environment, PlaidEnvironment::Production);
}

#[test]
fn bad_overrides_are_refused() {
    let mut h = Home::new();
    h.env.set("GOLDMAN_TOKEN_ENTRY", "a/../b");
    h.env.set("PLAID_ENV", "development");

    let message = config_message(h.load());

    assert!(
        message.contains("GOLDMAN_TOKEN_ENTRY must be a pass entry name"),
        "{message}"
    );
    assert!(
        message.contains("PLAID_ENV must be one of sandbox, production"),
        "{message}"
    );
}

#[test]
fn invalid_toml_is_refused_naming_the_file() {
    let h = Home::new();
    let path = h.write("timezone = \n");

    let message = config_message(h.load());

    assert!(
        message.starts_with(&format!("{}: invalid TOML: ", path.display())),
        "{message}"
    );
}

#[test]
fn an_unreadable_file_is_refused() {
    let h = Home::new();
    let path = h.write("");
    h.fs.fail_reads_with(ErrorKind::PermissionDenied);

    let message = config_message(h.load());

    assert_eq!(
        message,
        format!(
            "Cannot read config file {}: {}",
            path.display(),
            io::Error::from(ErrorKind::PermissionDenied)
        )
    );
}

#[test]
fn invalid_values_are_refused_naming_the_key_and_file() {
    let cases = [
        ("nonsense = 1\n", "unknown key nonsense"),
        ("[plaid]\nclientid = \"x\"\n", "unknown key plaid.clientid"),
        ("[bogus]\nx = 1\n", "unknown key bogus"),
        (
            "timezone = \"Mars/Olympus\"\n",
            "timezone is not a known IANA time zone: 'Mars/Olympus'",
        ),
        (
            "week_start = \"funday\"\n",
            "week_start must be one of monday, tuesday,",
        ),
        ("database = \"\"\n", "database must be a non-empty string"),
        ("database = 5\n", "database must be a non-empty string"),
        (
            "[plaid]\nenvironment = \"development\"\n",
            "plaid.environment must be one of sandbox, production",
        ),
        (
            "[plaid]\ncountry_codes = []\n",
            "plaid.country_codes must not be empty",
        ),
        (
            "[plaid]\ncountry_codes = [\"usa\"]\n",
            "plaid.country_codes has values that are not ISO codes: usa",
        ),
        (
            "[plaid]\ndays_requested = 731\n",
            "plaid.days_requested must be between 1 and 730 (got 731)",
        ),
        (
            "[plaid]\ndays_requested = \"30\"\n",
            "plaid.days_requested must be an integer",
        ),
        (
            "[plaid]\nwebhook_url = \"http://x.example.com\"\n",
            "plaid.webhook_url must start with https://",
        ),
        (
            "[plaid]\nredirect_uri = \"http://x.example.com/r\"\n",
            "plaid.redirect_uri must start with https://",
        ),
        (
            "[plaid]\nrefresh_enabled = \"yes\"\n",
            "plaid.refresh_enabled must be true or false",
        ),
        (
            "[link]\nport = 0\n",
            "link.port must be between 1 and 65535 (got 0)",
        ),
        ("[link]\nport = true\n", "link.port must be an integer"),
        ("[link]\nport = 80.5\n", "link.port must be an integer"),
        (
            "[alerts]\nthresholds = []\n",
            "alerts.thresholds must be a non-empty list of numbers",
        ),
        (
            "[alerts]\nthresholds = [0, 0.5]\n",
            "alerts.thresholds must hold only numbers greater than 0",
        ),
        (
            "[alerts]\nsingle_charge_over = 250.0\n",
            "alerts.single_charge_over must be a string such as \"250.00\"",
        ),
        (
            "[alerts]\nsingle_charge_over = \"2.505\"\n",
            "alerts.single_charge_over is not an amount of money: '2.505'",
        ),
        (
            "[alerts]\nsingle_charge_over = \"-5\"\n",
            "alerts.single_charge_over must be greater than 0",
        ),
        (
            "[alerts.category_limits]\nDining = 50\n",
            "alerts.category_limits 'Dining' must be a string",
        ),
        (
            "[alerts.category_limits]\nDining = \"0\"\n",
            "alerts.category_limits 'Dining' must be greater than 0",
        ),
        (
            "[alerts]\ncategory_limits = \"x\"\n",
            "alerts.category_limits must be a table",
        ),
        (
            "[email]\nto = \"me@example.com\"\n",
            "email.to must be a list of strings",
        ),
        (
            "[email]\nto = [\"not-an-address\"]\n",
            "email.to has values that are not email addresses: not-an-address",
        ),
        (
            "[pubsub]\ndebounce_seconds = -1\n",
            "pubsub.debounce_seconds must be at least 0 (got -1)",
        ),
        (
            "[pubsub]\ndebounce_seconds = 30\nmax_wait_seconds = 10\n",
            "pubsub.max_wait_seconds must be at least pubsub.debounce_seconds",
        ),
        ("plaid = 5\n", "plaid must be a table ([plaid])"),
        (
            "token_entry = \"../token.json\"\n",
            "token_entry must be a pass entry name",
        ),
        (
            "token_entry = \"\"\n",
            "token_entry must be a non-empty string",
        ),
        (
            "[secrets]\nnot-a-secret = \"pass:x/y\"\n",
            "unknown key secrets.not-a-secret",
        ),
        (
            "[secrets]\nplaid-secret = \"pass:../y\"\n",
            "secrets.plaid-secret must name a pass entry",
        ),
        (
            "[server]\nbind = \"nas.local\"\n",
            "server.bind must be an IP address",
        ),
        (
            "[server]\nport = 70000\n",
            "server.port must be between 1 and 65535 (got 70000)",
        ),
        ("[server]\nnope = 1\n", "unknown key server.nope"),
        (
            "[client]\nurl = \"http://nas.local\"\n",
            "client.url must start with https://",
        ),
        (
            "[client]\ntheme = \"blue\"\n",
            "client.theme must be one of system, day, dusk, night, auto",
        ),
        (
            "[client]\nauto_day_from = \"7am\"\n",
            "client.auto_day_from must be a time of day as HH:MM",
        ),
        (
            "[client]\nauto_night_from = \"25:00\"\n",
            "client.auto_night_from must be a time of day as HH:MM",
        ),
        (
            "[client]\nauto_dusk_from = \"07:00\"\n",
            "client.auto_day_from, client.auto_dusk_from, and client.auto_night_from must be strictly increasing",
        ),
        (
            "[client]\nauto_day_from = \"08:00\"\nauto_dusk_from = \"20:00\"\nauto_night_from = \"20:00\"\n",
            "client.auto_day_from, client.auto_dusk_from, and client.auto_night_from must be strictly increasing",
        ),
        ("schedule = 5\n", "schedule must be a table ([schedule])"),
    ];
    for (text, expected) in cases {
        let h = Home::new();
        let path = h.write(text);

        let message = config_message(h.load());

        assert!(
            message.starts_with("Invalid configuration:\n  "),
            "{message}"
        );
        assert!(
            message.contains(&format!("{}: {expected}", path.display())),
            "{text:?} gave {message:?}"
        );
    }
}

/// CONFIG-B002.
#[test]
fn every_error_is_reported_at_once() {
    let h = Home::new();
    let path = h.write("[link]\nport = 0\n[pubsub]\ndebounce_seconds = -1\n");

    let message = config_message(h.load());

    let p = path.display();
    assert_eq!(
        message,
        format!(
            "Invalid configuration:\n  \
             {p}: link.port must be between 1 and 65535 (got 0)\n  \
             {p}: pubsub.debounce_seconds must be at least 0 (got -1)"
        )
    );
}

#[test]
fn sandbox_allows_a_localhost_redirect() {
    let h = Home::new();
    h.write("[plaid]\nredirect_uri = \"http://localhost:8765/oauth-return\"\n");

    let config = h.load().unwrap();

    assert_eq!(
        config.plaid.redirect_uri,
        "http://localhost:8765/oauth-return"
    );
}

#[test]
fn production_refuses_a_localhost_redirect() {
    let h = Home::new();
    h.write(
        "[plaid]\nenvironment = \"production\"\n\
         redirect_uri = \"http://localhost:8765/oauth-return\"\n",
    );

    let message = config_message(h.load());

    assert!(
        message.contains(
            "plaid.redirect_uri must be https:// in production (http://localhost is sandbox-only)"
        ),
        "{message}"
    );
}

/// CONFIG-B003.
#[test]
fn secret_values_in_the_file_are_refused_without_echoing_them() {
    let cases = [
        "[plaid]\nsecret = \"hunter2-value\"\n",
        "plaid_secret = \"hunter2-value\"\n",
        "[email]\npassword = \"hunter2-value\"\n",
        "[email]\nsmtp_password = \"hunter2-value\"\n",
        "typesafe_api_key = \"hunter2-value\"\n",
        "[plaid]\naccess_token = \"hunter2-value\"\n",
        "[secrets]\nplaid_secret = \"hunter2-value\"\n",
        "[secrets]\nplaid-secret = \"hunter2-value\"\n",
        "[secrets]\nplaid-secret = 12345678\n",
    ];
    for text in cases {
        let h = Home::new();
        h.write(text);

        let message = secret_message(h.load());

        assert!(
            !message.contains("hunter2-value") && !message.contains("12345678"),
            "{message}"
        );
        assert!(message.contains("never go in config.toml"), "{message}");
    }
}

#[test]
fn a_secret_command_is_refused_naming_the_key_and_variables() {
    let h = Home::new();
    h.write("[secrets]\nplaid_secret_command = \"pass show plaid\"\n");

    let message = secret_message(h.load());

    assert!(
        message.contains("secrets.plaid_secret_command"),
        "{message}"
    );
    assert!(message.contains("PLAID_SECRET"), "{message}");
}

#[test]
fn file_and_entry_keys_are_not_secrets() {
    let h = Home::new();
    h.write("token_entry = \"a/b.json\"\n[email]\nca_file = \"x.pem\"\n");

    assert!(h.load().is_ok());
}

#[test]
fn the_sandbox_database_sits_beside_production() {
    let mut h = Home::new();
    let config = h.load().unwrap();
    let data = h.default_data_dir();

    assert_eq!(
        config.database_for(PlaidEnvironment::Production),
        data.join("goldman.db")
    );
    assert_eq!(
        config.database_for(PlaidEnvironment::Sandbox),
        data.join("goldman-sandbox.db")
    );

    h.env.set("GOLDMAN_DATABASE", "~/money/ledger");
    let config = h.load().unwrap();
    assert_eq!(
        config.database_for(PlaidEnvironment::Sandbox),
        h.home().join("money").join("ledger-sandbox")
    );
}

#[test]
fn the_active_database_follows_the_plaid_environment() {
    for (plaid_env, name) in [
        ("sandbox", "goldman-sandbox.db"),
        ("production", "goldman.db"),
    ] {
        let mut h = Home::new();
        h.env.set("PLAID_ENV", plaid_env);

        let config = h.load().unwrap();

        assert_eq!(config.active_database(), h.default_data_dir().join(name));
    }
}

#[test]
fn the_zone_is_usable() {
    let h = Home::new();
    h.write("timezone = \"America/Chicago\"\n");

    let config = h.load().unwrap();

    assert_eq!(config.zone().unwrap().iana_name(), Some("America/Chicago"));
}

// --- config show ---------------------------------------------------------------

#[cfg(unix)]
#[test]
fn render_matches_the_python_output_for_defaults() {
    let mut h = Home::new();
    h.env.set("PLAID_SECRET", "hunter2-render");
    let config = h.load().unwrap();
    let home = h.home();
    let home = home.display();

    let text = config.render(&h.env);

    assert_eq!(
        text,
        format!(
            r#"# Config file: {home}/.config/goldman/config.toml (not found; defaults)

timezone = "Etc/Zulu"
week_start = "monday"
database = "{home}/.local/share/goldman/goldman.db"
# sandbox database (derived): {home}/.local/share/goldman/goldman-sandbox.db
token_entry = "goldman/token.json"

[plaid]
environment = "sandbox"
country_codes = ["US"]
days_requested = 730
webhook_url = ""
redirect_uri = ""
refresh_enabled = false

[link]
port = 8765

[alerts]
thresholds = [0.5, 0.8, 1.0]
single_charge_over = "250.00"

[email]
# host is unset
port = 1025
starttls = true
# ca_file is unset
# username is unset
# from is unset
to = []

[pubsub]
subscription = "goldman-plaid"
debounce_seconds = 15
max_wait_seconds = 60

# Secrets (environment variables only)
# plaid-client-id: unset (env PLAID_CLIENT_ID)
# plaid-secret: *** (env PLAID_SECRET)
# smtp-password: unset (env SMTP_PASSWORD)
# typesafe-api-key: unset (env TYPESAFE_API_KEY)
# gcp-home-key: unset (env GCP_HOME_KEY)
"#
        )
    );
}

#[test]
fn render_lists_category_limits_and_pass_entries() {
    let mut h = Home::new();
    h.write(FULL);
    h.env.set("SMTP_PASSWORD", "from-the-env");
    let config = h.load().unwrap();

    let text = config.render(&h.env);

    assert!(
        text.contains(
            "single_charge_over = \"1000.00\"\n\n[alerts.category_limits]\n\
             \"dining\" = \"50.00\"\n\"eating out\" = \"75.00\"\n\n[email]\n"
        ),
        "{text}"
    );
    assert!(
        text.ends_with(
            "[secrets]\nplaid-secret = \"pass:plaid/secret\"\nsmtp-password = \"pass:mail/bridge\"\n\n\
             # Secrets (environment variables, then [secrets])\n\
             # plaid-client-id: unset (env PLAID_CLIENT_ID)\n\
             # plaid-secret: pass entry plaid/secret (env PLAID_SECRET unset)\n\
             # smtp-password: *** (env SMTP_PASSWORD)\n\
             # typesafe-api-key: unset (env TYPESAFE_API_KEY)\n\
             # gcp-home-key: unset (env GCP_HOME_KEY)\n"
        ),
        "{text}"
    );
    assert!(!text.contains("from-the-env"));
}

#[test]
fn rendered_config_loads_back_to_the_same_settings() {
    let h = Home::new();
    h.write(
        "week_start = \"sunday\"\ndatabase = \"/srv/\\\"q\\\"/g.db\"\n\
         [alerts]\nsingle_charge_over = \"99.50\"\n\
         [alerts.category_limits]\n\"Eating Out\" = \"40.00\"\n\
         [email]\nfrom = \"g@example.com\"\n\
         [secrets]\ngcp-home-key = \"pass:gcp/key\"\n",
    );
    let config = h.load().unwrap();
    let out = h.tmp().join("out.toml");
    h.fs.put(&out, &config.render(&h.env));

    let mut reloaded = h.load_in(Some(&out), "UTC").unwrap();

    reloaded.file.clone_from(&config.file);
    reloaded.file_found = config.file_found;
    assert_eq!(reloaded, config);
}

#[test]
fn every_theme_word_loads_and_the_old_words_still_do() {
    for (word, expected) in [
        ("system", Theme::System),
        ("day", Theme::Day),
        ("dusk", Theme::Dusk),
        ("night", Theme::Night),
        ("auto", Theme::Auto),
        ("light", Theme::Day),
        ("dark", Theme::Night),
        ("Dusk", Theme::Dusk),
    ] {
        let h = Home::new();
        h.write(&format!("[client]\ntheme = \"{word}\"\n"));

        assert_eq!(h.load().unwrap().client.theme, expected, "{word}");
    }
}

#[test]
fn the_auto_hours_load_from_the_client_table() {
    let h = Home::new();
    h.write(
        "[client]\nauto_day_from = \"06:30\"\nauto_dusk_from = \"19:15\"\n\
         auto_night_from = \"22:45\"\n",
    );

    let hours = h.load().unwrap().client.auto_hours;

    assert_eq!(hours.to_strings(), ["06:30", "19:15", "22:45"]);
}

#[test]
fn a_missing_auto_hour_takes_its_default() {
    let h = Home::new();
    h.write("[client]\nauto_dusk_from = \"17:00\"\n");

    let hours = h.load().unwrap().client.auto_hours;

    assert_eq!(hours.to_strings(), ["07:00", "17:00", "21:00"]);
}
