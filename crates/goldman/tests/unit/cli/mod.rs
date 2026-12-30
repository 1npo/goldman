//! The CLI run in-process as a client of the real router over `MemoryDb`: arguments,
//! output, exit codes, and what it asks of the API. Files live in memory.

mod accounts;
mod connect;
mod db;
mod doctor;
mod link;
mod read;
mod review;
mod server_info;
mod show;
#[cfg(feature = "ui")]
mod ui;
mod write;

use std::path::PathBuf;

use goldman::cli::{Console, System, run_with};
use goldman::config::Env;

use crate::fakes::MemFs;
use crate::fakes::api::Api;
use crate::fakes::host::FakeHost;
use crate::fakes::remote::{FINGERPRINT, RouterRemote, URL};

/// A machine with goldman's config in memory, and a server to talk to.
pub struct Machine {
    pub fs: MemFs,
    pub remote: RouterRemote,
    pub host: FakeHost,
    pub env: Env,
    /// Whether stdin is a terminal (off: input comes from a pipe).
    pub interactive: bool,
}

/// What a run printed and how it ended.
#[derive(Debug)]
pub struct Run {
    pub code: u8,
    pub stdout: String,
    pub stderr: String,
}

impl Machine {
    /// A root that exists nowhere.
    pub fn root() -> PathBuf {
        PathBuf::from(if cfg!(windows) { r"C:\m" } else { "/m" })
    }

    pub fn config_file() -> PathBuf {
        Self::root().join("config.toml")
    }

    pub fn token_file() -> PathBuf {
        Self::root().join("client-token")
    }

    /// Not yet connected: no config file at all.
    pub fn new() -> Self {
        Self::with_api(Api::start())
    }

    fn with_api(api: Api) -> Self {
        let home = Self::root().join("home");
        let mut env = Env::from_pairs([("TZ", "UTC")]);
        for name in ["HOME", "USERPROFILE"] {
            env.set(name, home.to_str().unwrap());
        }
        env.set("APPDATA", home.join("AppData").to_str().unwrap());
        env.set("GOLDMAN_CONFIG", Self::config_file().to_str().unwrap());
        Self {
            fs: MemFs::new(),
            remote: RouterRemote::new(api),
            host: FakeHost::default(),
            env,
            interactive: false,
        }
    }

    /// Connected to the fake server with a token it accepts.
    pub fn connected() -> Self {
        Self::connect(Self::new())
    }

    /// Connected to a server whose operations are `ops`.
    pub fn connected_with(ops: std::sync::Arc<dyn goldman::server::services::Operations>) -> Self {
        Self::connect(Self::with_api(Api::start_with(Some(ops))))
    }

    fn connect(machine: Self) -> Self {
        machine.fs.put(
            Self::config_file(),
            &format!("[client]\nurl = \"{URL}\"\nfingerprint = \"{FINGERPRINT}\"\n"),
        );
        let token = machine.remote.api.token.clone();
        machine.fs.put(Self::token_file(), &format!("{token}\n"));
        machine
    }

    pub fn api(&self) -> &Api {
        &self.remote.api
    }

    pub fn run(&self, args: &[&str]) -> Run {
        self.run_with_input(args, "")
    }

    pub fn run_with_input(&self, args: &[&str], input: &str) -> Run {
        let system = System {
            fs: &self.fs,
            remote: &self.remote,
            host: &self.host,
            system_zone: "UTC".to_owned(),
        };
        let (mut stdin, mut stdout, mut stderr) = (input.as_bytes(), Vec::new(), Vec::new());
        let mut console = Console {
            interactive: self.interactive,
            stdin: &mut stdin,
            stdout: &mut stdout,
            stderr: &mut stderr,
        };
        let command_line = std::iter::once("goldman").chain(args.iter().copied());
        let code = run_with(
            command_line.map(Into::into),
            &self.env,
            &system,
            &mut console,
        );
        Run {
            code,
            stdout: String::from_utf8(stdout).unwrap(),
            stderr: String::from_utf8(stderr).unwrap(),
        }
    }
}

mod not_connected {
    use super::*;

    const MESSAGE: &str =
        "error: This machine is not connected to a goldman server. Run goldman connect.\n";

    /// CLI-B001.
    #[test]
    fn a_command_without_a_server_says_to_connect() {
        let run = Machine::new().run(&["accounts"]);

        assert_eq!((run.code, run.stdout.as_str()), (1, ""));
        assert_eq!(run.stderr, MESSAGE);
    }

    /// CLI-B001.
    #[test]
    fn a_missing_token_file_means_not_connected() {
        let machine = Machine::connected();
        machine.fs.delete(Machine::token_file());

        let run = machine.run(&["db", "path"]);

        assert_eq!((run.code, run.stderr.as_str()), (1, MESSAGE));
    }

    #[test]
    fn a_wrong_pin_fails_without_output() {
        let machine = Machine::connected();
        machine.fs.put(
            Machine::config_file(),
            &format!("[client]\nurl = \"{URL}\"\nfingerprint = \"00\"\n"),
        );

        let run = machine.run(&["db", "path"]);

        assert_eq!((run.code, run.stdout.as_str()), (1, ""));
        assert_eq!(
            run.stderr,
            "error: The server presented a certificate that does not match\n"
        );
    }

    #[test]
    fn a_revoked_token_is_reported_as_the_server_words_it() {
        let machine = Machine::connected();
        machine.fs.put(Machine::token_file(), "not-a-token\n");

        let run = machine.run(&["accounts"]);

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (1, "error: A valid device token is required\n")
        );
    }
}
