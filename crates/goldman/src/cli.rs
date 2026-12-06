//! The command line. Each command prints its result to stdout; failures print
//! `error: <message>` to stderr and exit with status 1; usage errors exit with 2.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};

use crate::config::{Config, Env};
use crate::error::Result;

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
