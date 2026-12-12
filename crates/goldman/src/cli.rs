//! The command line. Each command prints its result to stdout; failures print
//! `error: <message>` to stderr and exit with status 1; usage errors exit with 2.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};

use crate::config::{Config, Env, Paths};
use crate::error::Result;
use crate::server::{self, DeviceStore, ServerOptions};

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
    /// Inspect the configuration.
    #[command(subcommand)]
    Config(ConfigCommand),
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

/// Runs the command line in `args` and returns the process's exit code.
pub fn run(args: impl IntoIterator<Item = std::ffi::OsString>, env: &Env) -> ExitCode {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return ExitCode::from(u8::try_from(e.exit_code()).unwrap_or(2));
        }
    };
    crate::logging::init(cli.log_level.unwrap_or(LogLevel::Warning).into(), env);
    let Some(command) = cli.command else {
        // Bare `goldman`: the UI will open here once the build has one.
        let _ = Cli::command().print_help();
        return ExitCode::SUCCESS;
    };
    match dispatch(&command, cli.config.as_deref(), env) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(command: &Command, config_path: Option<&std::path::Path>, env: &Env) -> Result<()> {
    match command {
        Command::Config(ConfigCommand::Show) => {
            let config = load_config(config_path, env)?;
            print(&config.render(env));
        }
        Command::Server(args) => {
            let config = load_config(config_path, env)?;
            let data_dir = Paths::from_env(env).data_dir;
            match &args.command {
                None => run_server(&config, env, data_dir)?,
                Some(ServerCommand::Token(token)) => {
                    token_command(token, &DeviceStore::new(&data_dir))?;
                }
            }
        }
    }
    Ok(())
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
    })
}

fn token_command(command: &TokenCommand, devices: &DeviceStore) -> Result<()> {
    match command {
        TokenCommand::Add { device } => {
            let token = devices.add(device)?;
            eprintln!("Token for '{}' (shown only once):", device.trim());
            print(&format!("{token}\n"));
        }
        TokenCommand::List => {
            let list = devices.list()?;
            if list.is_empty() {
                print("No devices have a token\n");
            }
            let width = list.iter().map(|d| d.name.len()).max().unwrap_or(0);
            for device in list {
                print(&format!(
                    "{:<width$} {}\n",
                    device.name,
                    device.created_at.strftime("%Y-%m-%d %H:%M UTC")
                ));
            }
        }
        TokenCommand::Revoke { device } => {
            devices.revoke(device)?;
            print(&format!("Revoked '{device}'\n"));
        }
    }
    Ok(())
}

fn load_config(path: Option<&std::path::Path>, env: &Env) -> Result<Config> {
    let config = Config::load(path, env)?;
    for warning in &config.warnings {
        tracing::warn!("{warning}");
    }
    Ok(config)
}

/// Writes to stdout, ignoring a closed pipe (`goldman config show | head`).
fn print(text: &str) {
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
}
