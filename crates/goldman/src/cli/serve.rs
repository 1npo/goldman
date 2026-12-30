//! `goldman server`: builds the server's parts and runs it, prints its certificate's
//! fingerprint, and manages the device tokens.

use std::path::PathBuf;

use super::Ctx;
use super::args::{ServerArgs, ServerCommand, TokenCommand};
use crate::config::{Config, Env, Paths, PlaidEnvironment};
use crate::error::Result;
use crate::server::{self, DeviceStore, ServerOptions};
use crate::system::OsFs;

pub(super) fn server_command(ctx: &mut Ctx<'_, '_>, args: &ServerArgs) -> Result<()> {
    let config = ctx.config()?;
    let data_dir = Paths::from_env(ctx.env).data_dir;
    match &args.command {
        None => run_server(&config, ctx.env, data_dir),
        Some(ServerCommand::Fingerprint) => {
            let fingerprint = server::Identity::existing_fingerprint(&data_dir)?;
            ctx.print(&format!("{}\n", server::fingerprint_line(&fingerprint)));
            Ok(())
        }
        Some(ServerCommand::Token(token)) => {
            token_command(ctx, token, &DeviceStore::new(&data_dir))
        }
    }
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
        databases: [PlaidEnvironment::Production, PlaidEnvironment::Sandbox]
            .into_iter()
            .map(|e| (e.to_string(), config.database_for(e)))
            .collect(),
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
        port: config.server.port.unwrap_or(crate::protocol::DEFAULT_PORT),
        config_text: Some(config.render(env)),
        schedule_file: Some((std::sync::Arc::new(OsFs), config.file.clone())),
        schedule_table: config.schedule.clone(),
        keep: Some(std::sync::Arc::new(OsFs)),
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
