//! The command line. Each command prints its result to stdout; failures print
//! `error: <message>` to stderr and exit with status 1; usage errors exit with 2.
//!
//! Every command but `server` works through the server's API, as a client. The CLI
//! reaches the outside world only through [`System`] and [`Console`], so unit tests
//! run it in-process against the real router with nothing on disk.

mod connect;
mod output;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};

use crate::client::{Client, PinnedTransport, Transport};
use crate::config::{self, Config, Env, Paths};
use crate::domain::{Account, Item};
use crate::error::{Error, Result};
use crate::mdns::Found;
use crate::server::{self, DeviceStore, ServerOptions};
use crate::system::{Fs, OsFs};

const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (api v", "1", ")");
const _: () = assert!(crate::API_VERSION == 1, "update VERSION's api number");

#[derive(Parser)]
#[command(
    name = "goldman",
    about = "Personal finance: Plaid transactions, budgets, alerts, and reports.",
    version = VERSION,
)]
struct Cli {
    /// Config file (default: ~/.config/goldman/config.toml).
    #[arg(
        long = "config",
        value_name = "PATH",
        env = "GOLDMAN_CONFIG",
        global = true
    )]
    config: Option<PathBuf>,

    /// Log verbosity on stderr [default: WARNING].
    #[arg(
        long,
        value_enum,
        ignore_case = true,
        env = "GOLDMAN_LOG_LEVEL",
        global = true
    )]
    log_level: Option<LogLevel>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "UPPER")]
enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

impl From<LogLevel> for tracing::Level {
    fn from(level: LogLevel) -> Self {
        match level {
            LogLevel::Debug => Self::DEBUG,
            LogLevel::Info => Self::INFO,
            LogLevel::Warning => Self::WARN,
            LogLevel::Error => Self::ERROR,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// List accounts with their ids, institution, and last four digits.
    Accounts,
    /// Inspect the configuration.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Connect this machine to a goldman server: confirm its certificate and give
    /// it a device token.
    Connect {
        /// The server, as https://HOST:PORT (the port defaults to 24443). Without
        /// it, look for servers on the LAN.
        url: Option<String>,
    },
    /// Manage the SQLite database.
    #[command(subcommand)]
    Db(DbCommand),
    /// Run the server, or manage the devices that may call it.
    #[command(alias = "listen")]
    Server(ServerArgs),
}

#[derive(clap::Args)]
struct ServerArgs {
    #[command(subcommand)]
    command: Option<ServerCommand>,
}

#[derive(Subcommand)]
enum ServerCommand {
    /// Manage the device tokens that let a client call the server.
    #[command(subcommand)]
    Token(TokenCommand),
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Make a token for a device and print it. It is shown only this once.
    Add {
        /// A name for the device, such as `laptop`.
        device: String,
    },
    /// List the devices that have a token.
    List,
    /// End a device's token.
    Revoke {
        /// The device's name.
        device: String,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the effective configuration as TOML. Secrets show as *** or unset.
    Show,
}

#[derive(Subcommand)]
enum DbCommand {
    /// Print the database path for the configured Plaid environment.
    Path,
}

/// The terminal: where input comes from and output goes.
pub struct Console<'a> {
    pub stdin: &'a mut dyn BufRead,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
}

/// How the CLI reaches the server: in production over TLS and multicast DNS; in unit
/// tests, the router in-process.
pub trait Remote {
    /// A transport to the server at `url` that trusts only the certificate with the
    /// SHA-256 fingerprint `pin`.
    fn transport(&self, url: &str, pin: &str) -> Result<Box<dyn Transport>>;
    /// The SHA-256 fingerprint of the certificate the server at `url` presents.
    fn probe(&self, url: &str) -> Result<String>;
    /// The servers that answer on the LAN.
    fn browse(&self) -> Result<Vec<Found>>;
}

/// The real network.
pub struct NetworkRemote;

/// How long `connect` listens for servers on the LAN.
const BROWSE_WAIT: Duration = Duration::from_secs(3);

impl Remote for NetworkRemote {
    fn transport(&self, url: &str, pin: &str) -> Result<Box<dyn Transport>> {
        Ok(Box::new(PinnedTransport::new(url, pin)?))
    }

    fn probe(&self, url: &str) -> Result<String> {
        crate::client::probe(url)
    }

    fn browse(&self) -> Result<Vec<Found>> {
        crate::mdns::browse(BROWSE_WAIT)
    }
}

/// What the CLI uses besides the terminal.
pub struct System<'a> {
    pub fs: &'a dyn Fs,
    pub remote: &'a dyn Remote,
    /// The time zone when the config file names none.
    pub system_zone: String,
}

/// Runs the command line in `args` and returns the process's exit code.
pub fn run(args: impl IntoIterator<Item = std::ffi::OsString>, env: &Env) -> ExitCode {
    let system = System {
        fs: &OsFs,
        remote: &NetworkRemote,
        system_zone: config::system_timezone(env, Path::new("/etc/localtime")),
    };
    // Unlocked handles: holding stderr's lock for the whole run would block every other
    // thread that logs, and `goldman server` waits for those threads to stop.
    let mut console = Console {
        stdin: &mut std::io::BufReader::new(std::io::stdin()),
        stdout: &mut std::io::stdout(),
        stderr: &mut std::io::stderr(),
    };
    ExitCode::from(run_with(args, env, &system, &mut console))
}

/// [`run`] with the system and terminal given; returns the exit status.
pub fn run_with(
    args: impl IntoIterator<Item = std::ffi::OsString>,
    env: &Env,
    system: &System<'_>,
    console: &mut Console<'_>,
) -> u8 {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            let text = e.render().to_string();
            let stream = if e.use_stderr() {
                &mut *console.stderr
            } else {
                &mut *console.stdout
            };
            let _ = stream.write_all(text.as_bytes());
            return u8::try_from(e.exit_code()).unwrap_or(2);
        }
    };
    crate::logging::init(cli.log_level.unwrap_or(LogLevel::Warning).into(), env);
    let Some(command) = cli.command else {
        // Bare `goldman`: the UI will open here once the build has one.
        let help = Cli::command().render_help().to_string();
        let _ = console.stdout.write_all(help.as_bytes());
        return 0;
    };
    let mut ctx = Ctx {
        env,
        system,
        console,
        config_path: cli.config.as_deref(),
    };
    match dispatch(&command, &mut ctx) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(ctx.console.stderr, "error: {e}");
            1
        }
    }
}

/// What a command runs with.
struct Ctx<'a, 'b> {
    env: &'a Env,
    system: &'a System<'a>,
    console: &'a mut Console<'b>,
    config_path: Option<&'a Path>,
}

impl Ctx<'_, '_> {
    fn config(&self) -> Result<Config> {
        let config = Config::load_with(
            self.config_path,
            self.env,
            &self.system.system_zone,
            self.system.fs,
        )?;
        for warning in &config.warnings {
            tracing::warn!("{warning}");
        }
        Ok(config)
    }

    /// Writes to stdout, ignoring a closed pipe (`goldman config show | head`).
    fn print(&mut self, text: &str) {
        let _ = self.console.stdout.write_all(text.as_bytes());
    }

    /// The device token in `client-token`, if there is one.
    fn token(&self, config: &Config) -> Result<Option<String>> {
        let path = config::client::token_path(config);
        match self.system.fs.read_to_string(&path) {
            Ok(text) => Ok(Some(text.trim().to_owned()).filter(|t| !t.is_empty())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::Client(format!(
                "Cannot read the device token {}: {e}",
                path.display()
            ))),
        }
    }

    /// A client for the server this machine is connected to.
    fn client(&self, config: &Config) -> Result<Client> {
        let (Some(url), Some(pin)) = (&config.client.url, &config.client.fingerprint) else {
            return Err(not_connected());
        };
        let token = self.token(config)?.ok_or_else(not_connected)?;
        Ok(Client::new(self.system.remote.transport(url, pin)?, token))
    }

    /// Runs `work` with a client, then says what differs between the versions, if
    /// anything does.
    fn with_client<T>(
        &mut self,
        config: &Config,
        work: impl FnOnce(&mut Self, &Client) -> Result<T>,
    ) -> Result<T> {
        let client = self.client(config)?;
        let result = work(self, &client);
        if let Some(notice) = client.take_notice() {
            let _ = writeln!(self.console.stderr, "{notice}");
        }
        result
    }
}

fn not_connected() -> Error {
    Error::Client(
        "This machine is not connected to a goldman server. Run goldman connect.".to_owned(),
    )
}

fn dispatch(command: &Command, ctx: &mut Ctx<'_, '_>) -> Result<()> {
    match command {
        Command::Accounts => accounts(ctx),
        Command::Config(ConfigCommand::Show) => config_show(ctx),
        Command::Connect { url } => connect::run(ctx, url.as_deref()),
        Command::Db(DbCommand::Path) => {
            let config = ctx.config()?;
            ctx.with_client(&config, |ctx, client| {
                let found: PathAnswer = client.get("/db/path")?;
                ctx.print(&format!("{}\n", found.path.display()));
                Ok(())
            })
        }
        Command::Server(args) => {
            let config = ctx.config()?;
            let data_dir = Paths::from_env(ctx.env).data_dir;
            match &args.command {
                None => run_server(&config, ctx.env, data_dir),
                Some(ServerCommand::Token(token)) => {
                    token_command(ctx, token, &DeviceStore::new(&data_dir))
                }
            }
        }
    }
}

#[derive(serde::Deserialize)]
struct PathAnswer {
    path: PathBuf,
}

#[derive(serde::Deserialize)]
struct ConfigAnswer {
    text: String,
}

/// `config show`: the local file as the Python build printed it, or, once connected,
/// the server's configuration and then this client's.
fn config_show(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let Some(url) = config.client.url.clone() else {
        let text = config.render(ctx.env);
        ctx.print(&text);
        return Ok(());
    };
    let server: ConfigAnswer = ctx.with_client(&config, |_, client| client.get("/config"))?;
    let token_found = ctx.token(&config)?.is_some();
    let text = format!(
        "# Server: {url}\n{}{}",
        server.text,
        config::client::render(&config, token_found)
    );
    ctx.print(&text);
    Ok(())
}

/// `accounts`: every stored account, with its Item's institution.
fn accounts(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let (items, found) = ctx.with_client(&config, |_, client| {
        let items: Vec<Item> = client.get("/items")?;
        let accounts: Vec<Account> = client.get("/accounts")?;
        Ok((items, accounts))
    })?;
    if found.is_empty() {
        ctx.print("No accounts. Run goldman sync.\n");
        return Ok(());
    }
    let institution = |item_id: &str| {
        or_dash(
            items
                .iter()
                .find(|i| i.item_id == item_id)
                .and_then(|i| i.institution_name.as_deref()),
        )
    };
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|a| {
            vec![
                a.account_id.clone(),
                institution(&a.item_id),
                a.name.clone(),
                or_dash(a.mask.as_deref()),
                a.subtype
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| a.kind.clone()),
                a.item_id.clone(),
            ]
        })
        .collect();
    let text = output::table(
        &["ACCOUNT ID", "INSTITUTION", "NAME", "MASK", "TYPE", "ITEM"],
        &rows,
        &[],
    );
    ctx.print(&text);
    Ok(())
}

/// `text`, or `-` when it is missing or empty (Python's `x or '-'`).
fn or_dash(text: Option<&str>) -> String {
    text.filter(|t| !t.is_empty()).unwrap_or("-").to_owned()
}

fn run_server(config: &Config, env: &Env, data_dir: PathBuf) -> Result<()> {
    use crate::server::listener::Timing;
    use crate::server::services::{LazyPubSub, Services, SystemBackend};
    let clock: std::sync::Arc<dyn crate::domain::Clock> =
        std::sync::Arc::new(crate::domain::SystemClock::new(config.zone()?));
    let events = server::Bus::new();
    let database = config.active_database();
    let services = std::sync::Arc::new(Services::new(
        SystemBackend::new(config.clone(), env.clone()),
        crate::storage::SqliteDb::open(&database)?,
        clock.clone(),
        server::services::Settings::from_config(config),
        events.clone(),
    ));
    let source = std::sync::Arc::new(LazyPubSub::new(config.clone(), env.clone()));
    server::run(&ServerOptions {
        data_dir,
        database,
        clock,
        week_start: config.week_start,
        schedule: server::schedule::Schedule::from_table(&config.schedule)?,
        jobs: Some(services.clone()),
        ops: Some(services.clone()),
        poll: std::time::Duration::from_secs(5),
        events,
        listen: Some(server::Listen {
            source,
            handler: services,
            environment: config.plaid.environment.to_string(),
            timing: Timing::new(
                config.pubsub.debounce_seconds,
                config.pubsub.max_wait_seconds,
            ),
        }),
        bind: config.server.bind.unwrap_or(server::DEFAULT_BIND),
        port: config.server.port.unwrap_or(server::DEFAULT_PORT),
        config_text: Some(config.render(env)),
    })
}

fn token_command(
    ctx: &mut Ctx<'_, '_>,
    command: &TokenCommand,
    devices: &DeviceStore,
) -> Result<()> {
    match command {
        TokenCommand::Add { device } => {
            let token = devices.add(device)?;
            let _ = writeln!(
                ctx.console.stderr,
                "Token for '{}' (shown only once):",
                device.trim()
            );
            ctx.print(&format!("{token}\n"));
        }
        TokenCommand::List => {
            let list = devices.list()?;
            if list.is_empty() {
                ctx.print("No devices have a token\n");
            }
            let width = list.iter().map(|d| d.name.len()).max().unwrap_or(0);
            for device in list {
                ctx.print(&format!(
                    "{:<width$} {}\n",
                    device.name,
                    device.created_at.strftime("%Y-%m-%d %H:%M UTC")
                ));
            }
        }
        TokenCommand::Revoke { device } => {
            devices.revoke(device)?;
            ctx.print(&format!("Revoked '{device}'\n"));
        }
    }
    Ok(())
}
