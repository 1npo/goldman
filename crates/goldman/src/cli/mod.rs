//! The command line. Each command prints its result to stdout; failures print
//! `error: <message>` to stderr and exit with status 1; usage errors exit with 2.
//!
//! Every command but `server` works through the server's API, as a client. The CLI
//! reaches the outside world only through [`System`] and [`Console`], so unit tests
//! run it in-process against the real router with nothing on disk.

mod admin;
mod args;
mod conditions;
mod connect;
mod context;
mod dispatch;
mod host;
mod link;
mod output;
mod read;
mod review;
mod serve;
mod server_info;
mod write;

pub use context::{Console, Host, System};
pub use link::page_router;

use std::path::Path;
use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use args::{Cli, Command, LogLevel, ServerArgs};
use context::Ctx;
use dispatch::dispatch;

use crate::client::NetworkRemote;
use crate::config::{self, Env};
use crate::error::{Error, Result};
use crate::system::OsFs;

/// Runs the command line in `args` and returns the process's exit code.
pub fn run(args: impl IntoIterator<Item = std::ffi::OsString>, env: &Env) -> ExitCode {
    let system = System {
        fs: &OsFs,
        remote: &NetworkRemote("cli"),
        host: &host::OsHost,
        system_zone: config::system_timezone(env, Path::new("/etc/localtime")),
    };
    // Unlocked handles: holding stderr's lock for the whole run would block every other
    // thread that logs, and `goldman server` waits for those threads to stop.
    let mut console = Console {
        interactive: std::io::IsTerminal::is_terminal(&std::io::stdin()),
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
    let serving = matches!(
        &cli.command,
        Some(Command::Server(ServerArgs { command: None }))
    );
    // The app shows its own log on its System page.
    let app = matches!(&cli.command, None | Some(Command::Ui));
    let default_level = if serving || app {
        LogLevel::Info
    } else {
        LogLevel::Warning
    };
    crate::logging::init(cli.log_level.unwrap_or(default_level).into(), env);
    let mut ctx = Ctx {
        env,
        system,
        console,
        config_path: cli.config.as_deref(),
        failed: false,
    };
    let Some(command) = cli.command else {
        // Bare `goldman` opens the app where it can show one, and prints help elsewhere.
        if cfg!(feature = "ui") && has_display(env) {
            return match open_ui(&mut ctx) {
                Ok(()) => 0,
                Err(e) => {
                    let _ = writeln!(ctx.console.stderr, "error: {e}");
                    1
                }
            };
        }
        let help = Cli::command().render_help().to_string();
        let _ = ctx.console.stdout.write_all(help.as_bytes());
        return 0;
    };
    match dispatch(&command, &mut ctx) {
        Ok(()) => u8::from(ctx.failed),
        Err(e) => {
            let _ = writeln!(ctx.console.stderr, "error: {e}");
            1
        }
    }
}

/// Whether this session can show a window: always on Windows; on Linux and the other
/// Unixes, when there is an X or Wayland display.
fn has_display(env: &Env) -> bool {
    cfg!(windows)
        || ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .any(|name| env.get(name).is_some_and(|v| !v.is_empty()))
}

/// `goldman ui`, and bare `goldman` with a display.
fn open_ui(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    if !cfg!(feature = "ui") {
        return Err(Error::Client(
            "This build of goldman has no UI; install the goldman build with the UI \
             (the goldman package, not goldman-headless)."
                .to_owned(),
        ));
    }
    ctx.system
        .host
        .open_ui(ctx.config_path, ctx.env, &ctx.system.system_zone)
}
