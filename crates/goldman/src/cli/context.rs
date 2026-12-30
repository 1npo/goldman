//! The terminal and the system the CLI is given, and what a command runs with: its
//! configuration and its client for the server.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use crate::client::{Client, Remote};
use crate::config::{self, Config, Env};
use crate::error::{Error, Result};
use crate::system::Fs;

/// The terminal: where input comes from and output goes.
pub struct Console<'a> {
    /// Whether stdin is a terminal a person types at.
    pub interactive: bool,
    pub stdin: &'a mut dyn BufRead,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
}

/// What the CLI does on this machine besides reading and writing files.
pub trait Host {
    /// Whether `path` is a file here.
    fn is_file(&self, path: &Path) -> bool;
    /// Migrates `migrate` (creating them if needed), then opens `database` in the
    /// `sqlite3` shell on this terminal; answers its exit status.
    fn sqlite_shell(&self, database: &Path, migrate: &[PathBuf]) -> Result<u8>;
    /// This machine's name.
    fn hostname(&self) -> String;
    /// A new random key for a web page's session.
    fn session_key(&self) -> String;
    /// Serves `app` on `127.0.0.1:port` until Ctrl-C; calls `ready` once it listens.
    fn serve(&self, port: u16, app: axum::Router, ready: &mut dyn FnMut()) -> Result<()>;
    /// Opens `url` in a browser.
    fn open_browser(&self, url: &str) -> Result<()>;
    /// Reads a secret typed on this terminal, shown as `*` until Tab shows it (Tab
    /// again hides it). `None` when the user gives up (Ctrl-C, or Ctrl-D on an empty
    /// line).
    fn read_secret(&self, prompt: &str) -> Result<Option<String>>;
    /// Opens the desktop app with this configuration; returns when it closes. Only
    /// called in a build with the `ui` feature.
    fn open_ui(&self, config_path: Option<&Path>, env: &Env, system_zone: &str) -> Result<()>;
}

/// What the CLI uses besides the terminal.
pub struct System<'a> {
    pub fs: &'a dyn Fs,
    pub remote: &'a dyn Remote,
    pub host: &'a dyn Host,
    /// The time zone when the config file names none.
    pub system_zone: String,
}

/// What a command runs with.
pub(super) struct Ctx<'a, 'b> {
    pub(super) env: &'a Env,
    pub(super) system: &'a System<'a>,
    pub(super) console: &'a mut Console<'b>,
    pub(super) config_path: Option<&'a Path>,
    /// Set by a command that has said why it failed and wants exit status 1.
    pub(super) failed: bool,
}

impl Ctx<'_, '_> {
    pub(super) fn config(&self) -> Result<Config> {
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
    pub(super) fn print(&mut self, text: &str) {
        let _ = self.console.stdout.write_all(text.as_bytes());
    }

    /// The device token in `client-token`, if there is one.
    pub(super) fn token(&self, config: &Config) -> Result<Option<String>> {
        config::client::read_token(self.system.fs, config)
    }

    /// A client for the server this machine is connected to.
    pub(super) fn client(&self, config: &Config) -> Result<Client> {
        let (Some(url), Some(pin)) = (&config.client.url, &config.client.fingerprint) else {
            return Err(not_connected());
        };
        let token = self.token(config)?.ok_or_else(not_connected)?;
        Ok(Client::new(self.system.remote.transport(url, pin)?, token))
    }

    /// Runs `work` with a client, then says what differs between the versions, if
    /// anything does.
    pub(super) fn with_client<T>(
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
