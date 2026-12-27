//! `goldman server`: the HTTPS API, the scheduler, and the webhook loop in one process.
//!
//! TLS is 1.3 only, with a self-signed certificate the clients pin. Every request
//! needs a device token (see [`DeviceStore`]). [`RunningServer`] runs the server on
//! its own thread so tests, and the CLI, can start and stop it.

mod api;
pub mod clients;
mod devices;
pub mod link;
pub mod listener;
pub mod runtime;
pub mod schedule;
pub mod services;
mod tls;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hyper_util::rt::TokioIo;
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::sync::oneshot;
use tokio_rustls::TlsAcceptor;

pub use api::{
    API_VERSION_HEADER, AppState, BackedUp, Bus, Event, Maintenance, Migrated, SqliteMaintenance,
    Store, VERSION_HEADER, WARNING_HEADER, router,
};

pub use devices::{Device, DeviceStore};
pub(crate) use tls::hostname;
pub use tls::{Identity, fingerprint_line, fingerprint_of_pem};

use crate::domain::Clock;
use crate::error::{Error, Result};
use crate::services::pubsub::MessageSource;
use crate::storage::SqliteDb;
use crate::system::{create_private_dir, write_private};

/// The port `[server] port` defaults to: not a well-known one, and below the range
/// the operating system hands out to outgoing connections.
pub const DEFAULT_PORT: u16 = 24443;
/// The address `[server] bind` defaults to.
pub const DEFAULT_BIND: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
/// How long a stopping server lets in-flight requests finish.
const DRAIN: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct ServerOptions {
    /// Holds the certificate, its key, and the device tokens.
    pub data_dir: PathBuf,
    pub bind: IpAddr,
    /// 0 picks a free port.
    pub port: u16,
    /// The SQLite database the API reads and writes.
    pub database: PathBuf,
    /// Every environment's database (`(environment, path)`), for `db migrate` and
    /// `db backup`; empty means only `database`.
    pub databases: Vec<(String, PathBuf)>,
    pub clock: Arc<dyn Clock>,
    pub week_start: jiff::civil::Weekday,
    pub schedule: schedule::Schedule,
    /// Runs the scheduled jobs; without one the scheduler does not start.
    pub jobs: Option<Arc<dyn schedule::JobRunner>>,
    /// How often the scheduler looks at the clock.
    pub poll: Duration,
    /// Where the API announces changes. Share it with whatever else announces (the
    /// services behind the jobs).
    pub events: Bus,
    /// The webhook loop; without one it does not start.
    pub listen: Option<Listen>,
    /// The calls that need secrets and the outside world.
    pub ops: Option<Arc<dyn services::Operations>>,
    /// The configuration as `config show` prints it, secrets redacted.
    pub config_text: Option<String>,
    /// The configuration file and `[schedule]` as loaded, so clients can change the
    /// schedule; without it they can only read it.
    pub schedule_file: Option<(Arc<dyn crate::system::Fs>, PathBuf)>,
    pub schedule_table: toml::Table,
    /// Where the job history and the log are kept; `None` keeps them in memory only.
    pub keep: Option<Arc<dyn crate::system::Fs>>,
}

/// What the webhook loop needs.
#[derive(Clone)]
pub struct Listen {
    pub source: Arc<dyn MessageSource + Send + Sync>,
    pub handler: Arc<dyn listener::ListenHandler + Send + Sync>,
    /// Webhooks for any other Plaid environment are ignored.
    pub environment: String,
    pub timing: listener::Timing,
}

/// A server running on its own thread. Dropping it stops it.
pub struct RunningServer {
    addr: SocketAddr,
    fingerprint: String,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    listener_stop: listener::StopFlag,
    listener: Option<std::thread::JoinHandle<()>>,
}

/// What the server keeps about itself: with `options.keep`, the job history in
/// `jobs.json` and the log in `logs/` under the data directory (the log book also takes
/// this process's log); otherwise both in memory only.
fn runtime_for(options: &ServerOptions, addr: SocketAddr) -> runtime::Runtime {
    let runtime = runtime::Runtime {
        history: options
            .keep
            .clone()
            .map_or_else(schedule::History::default, |fs| {
                schedule::History::open(fs, options.data_dir.join("jobs.json"))
            }),
        health: runtime::Health::default(),
        schedule: runtime::ScheduleControl::new(
            options.schedule_table.clone(),
            options.clock.now().time_zone().clone(),
            options.schedule_file.clone(),
        ),
        log: options.keep.as_ref().map(|_| {
            Arc::new(runtime::LogBook::new(Box::new(runtime::FileLog::new(
                options.data_dir.join("logs"),
                runtime::FileLog::DEFAULT_MAX_BYTES,
            ))))
        }),
        clients: clients::Clients::default(),
        facts: Arc::new(runtime::ServerFacts {
            hostname: tls::hostname(),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            pid: std::process::id(),
            started_at: Some(options.clock.now().timestamp()),
            time_zone: options
                .clock
                .now()
                .time_zone()
                .iana_name()
                .map(str::to_owned),
            address: Some(addr),
            data_dir: options.data_dir.clone(),
            log_file: options
                .keep
                .as_ref()
                .map(|_| options.data_dir.join("logs").join("server.jsonl")),
        }),
    };
    if let Some(book) = &runtime.log {
        crate::logging::keep_in(Arc::clone(book));
    }
    runtime
}

impl RunningServer {
    /// Binds the port and starts serving; returns once it is listening.
    pub fn start(options: &ServerOptions) -> Result<Self> {
        create_private_dir(&options.data_dir).map_err(|e| {
            Error::Server(format!("Cannot create {}: {e}", options.data_dir.display()))
        })?;
        let identity = tls::Identity::load_or_create(&options.data_dir)?;
        let acceptor = TlsAcceptor::from(identity.server_config()?);
        let listener = std::net::TcpListener::bind((options.bind, options.port))
            .and_then(|l| l.set_nonblocking(true).map(|()| l))
            .map_err(|e| {
                Error::Server(format!(
                    "Cannot listen on {}:{}: {e}",
                    options.bind, options.port
                ))
            })?;
        let addr = listener
            .local_addr()
            .map_err(|e| Error::Server(format!("Cannot read the listening address: {e}")))?;
        let events = options.events.clone();
        let runtime = runtime_for(options, addr);
        let history = runtime.history.clone();
        let control = runtime.schedule.clone();
        let scheduler = options.jobs.clone().map(|runner| {
            (
                schedule::Scheduler::new(
                    options.schedule.clone(),
                    options.clock.now().time_zone().clone(),
                    options.clock.now().timestamp(),
                ),
                runner,
            )
        });
        let router = api::router(api::AppState {
            devices: DeviceStore::new(&options.data_dir),
            db: SqliteDb::open(&options.database)?,
            maintenance: Arc::new(api::SqliteMaintenance {
                active: options.database.clone(),
                databases: if options.databases.is_empty() {
                    vec![(String::new(), options.database.clone())]
                } else {
                    options.databases.clone()
                },
            }),
            clock: Arc::clone(&options.clock),
            week_start: options.week_start,
            events: events.clone(),
            runtime: runtime.clone(),
            ops: options.ops.clone(),
            config_text: options.config_text.as_deref().map(Arc::from),
        });
        let (stop, stopped) = oneshot::channel();
        let clock = Arc::clone(&options.clock);
        let poll = options.poll;
        let thread = std::thread::Builder::new()
            .name("goldman-server".to_owned())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("a tokio runtime");
                runtime.block_on(async {
                    if let Some((scheduler, runner)) = scheduler {
                        tokio::spawn(run_scheduler(
                            scheduler, runner, clock, history, control, events, poll,
                        ));
                    }
                    serve(listener, acceptor, router, stopped).await;
                });
            })
            .map_err(|e| Error::Server(format!("Cannot start the server thread: {e}")))?;
        let listener_stop = listener::StopFlag::default();
        let listener = options.listen.clone().map(|listen| {
            let (stop, clock) = (listener_stop.clone(), Arc::clone(&options.clock));
            let health = runtime.health.clone();
            health.set(runtime::WebhookState::Starting);
            std::thread::Builder::new()
                .name("goldman-webhooks".to_owned())
                .spawn(move || run_listener(&listen, clock.as_ref(), stop, &health))
        });
        let listener = listener
            .transpose()
            .map_err(|e| Error::Server(format!("Cannot start the webhook loop: {e}")))?;
        Ok(Self {
            addr,
            fingerprint: identity.fingerprint,
            stop: Some(stop),
            thread: Some(thread),
            listener_stop,
            listener,
        })
    }

    /// The address it listens on (with the real port when 0 was asked for).
    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The certificate's SHA-256 fingerprint, as 64 lowercase hex digits.
    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Stops accepting connections, lets requests in flight finish, and returns.
    pub fn stop(mut self) {
        self.shut_down();
    }

    fn shut_down(&mut self) {
        // The loop finishes its sync and hands held messages back before the API stops.
        self.listener_stop.stop();
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.shut_down();
    }
}

fn run_listener(
    listen: &Listen,
    clock: &dyn Clock,
    stop: listener::StopFlag,
    health: &runtime::Health,
) {
    tracing::info!(
        "listening on {} for {} webhooks",
        listen.source.describe(),
        listen.environment
    );
    let flag = stop.clone();
    let sleep = move |d: Duration| listener::sleep_unless_stopped(&flag, d);
    let mut loop_ = listener::Listener::new(
        listen.source.as_ref(),
        listen.handler.as_ref(),
        clock,
        &listen.environment,
        listen.timing,
        &sleep,
        stop,
    )
    .with_health(health.clone());
    match loop_.run() {
        Ok(()) => health.set(runtime::WebhookState::Off),
        Err(e) => {
            tracing::error!(
                "The webhook loop stopped: {e}. Webhooks are not received until the server \
                 restarts; scheduled syncs still run"
            );
            health.set(runtime::WebhookState::Stopped {
                message: e.to_string(),
                since: clock.now().timestamp(),
            });
        }
    }
}

/// Runs the server until the process is asked to stop (Ctrl-C or SIGTERM).
pub fn run(options: &ServerOptions) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Server(format!("Cannot wait for a stop signal: {e}")))?;
    // Handle the stop signals before saying the server is up: whoever reads that
    // line may signal at once, and an unhandled SIGTERM would kill the process.
    let stop = {
        let _enter = runtime.enter();
        stop_signal()
    };
    let server = RunningServer::start(options)?;
    println!("goldman server listening on https://{}", server.addr());
    println!("{}", tls::fingerprint_line(server.fingerprint()));
    println!("(goldman server fingerprint prints it again.)");
    // Clients on the LAN find the server by this; without it they type the URL.
    let _advertisement = (!options.bind.is_loopback())
        .then(|| {
            let name = tls::hostname().unwrap_or_else(|| "goldman".to_owned());
            crate::mdns::Advertisement::start(&name, server.addr().port())
        })
        .transpose()
        .unwrap_or_else(|e| {
            tracing::warn!("{e}; clients must be given the server's URL");
            None
        });
    runtime.block_on(stop);
    tracing::info!("Stopping the server");
    server.stop();
    Ok(())
}

/// Starts listening for Ctrl-C and SIGTERM now (it needs a runtime context); the
/// future finishes when one arrives.
// Off Unix the body is a bare `async` block, which this lint would have be an `async fn`;
// on Unix the handlers must be registered before the future is first polled.
#[cfg_attr(not(unix), allow(clippy::manual_async_fn))]
fn stop_signal() -> impl std::future::Future<Output = ()> {
    #[cfg(unix)]
    let signals = {
        use tokio::signal::unix::{SignalKind, signal};
        signal(SignalKind::terminate())
            .ok()
            .zip(signal(SignalKind::interrupt()).ok())
    };
    async move {
        #[cfg(unix)]
        if let Some((mut term, mut int)) = signals {
            tokio::select! {
                _ = term.recv() => {}
                _ = int.recv() => {}
            }
            return;
        }
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Polls the clock every `every` and runs what is due, one job at a time, on a
/// blocking thread. Stops with the runtime.
async fn run_scheduler(
    mut scheduler: schedule::Scheduler,
    runner: Arc<dyn schedule::JobRunner>,
    clock: Arc<dyn Clock>,
    history: schedule::History,
    control: runtime::ScheduleControl,
    events: api::Bus,
    every: Duration,
) {
    let mut poll = tokio::time::interval(every);
    loop {
        poll.tick().await;
        let (c, r, h) = (Arc::clone(&clock), Arc::clone(&runner), history.clone());
        let pending = control.take_pending();
        let joined = tokio::task::spawn_blocking(move || {
            if let Some(schedule) = pending {
                scheduler.replace(schedule, c.now().timestamp());
            }
            r.poll();
            let runs = scheduler.tick(&|| c.now().timestamp(), r.as_ref(), &h);
            (scheduler, runs)
        })
        .await;
        match joined {
            Ok((back, runs)) => {
                scheduler = back;
                for _ in runs {
                    events.send(api::Event::JobFinished);
                }
            }
            Err(e) => {
                tracing::error!("The scheduler stopped: {e}");
                return;
            }
        }
    }
}

async fn serve(
    listener: std::net::TcpListener,
    acceptor: TlsAcceptor,
    router: axum::Router,
    mut stopped: oneshot::Receiver<()>,
) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        tracing::error!("Cannot use the listening socket");
        return;
    };
    let graceful = GracefulShutdown::new();
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(connection) => connection,
                Err(e) => {
                    tracing::warn!("Cannot accept a connection: {e}");
                    continue;
                }
            },
            _ = &mut stopped => break,
        };
        let acceptor = acceptor.clone();
        let service =
            TowerToHyperService::new(router.clone().layer(axum::Extension(api::Peer(peer.ip()))));
        let watcher = graceful.watcher();
        tokio::spawn(async move {
            let tls = match acceptor.accept(stream).await {
                Ok(tls) => tls,
                Err(e) => {
                    tracing::debug!("TLS handshake with {peer} failed: {e}");
                    return;
                }
            };
            let connection = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(tls), service);
            if let Err(e) = watcher.watch(connection).await {
                tracing::debug!("Connection with {peer} ended: {e}");
            }
        });
    }
    drop(listener);
    if tokio::time::timeout(DRAIN, graceful.shutdown())
        .await
        .is_err()
    {
        tracing::warn!("Some requests did not finish in {DRAIN:?}");
    }
}
