//! The machine the CLI runs on, in memory: files it says exist, and records of the
//! shells, pages, and browsers it was asked for. `serve` keeps the page's router, so a
//! test can call the page afterwards, and returns at once as if Ctrl-C came.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use goldman::cli::Host;

pub const SESSION_KEY: &str = "0123456789abcdef0123456789abcdef";

#[derive(Default)]
pub struct FakeHost {
    /// Paths `is_file` says exist.
    pub files: Mutex<Vec<PathBuf>>,
    /// `(database, migrated)` for each `sqlite_shell`.
    pub shells: Mutex<Vec<(PathBuf, Vec<PathBuf>)>>,
    /// What `sqlite_shell` answers.
    pub shell_status: Mutex<u8>,
    /// The ports `serve` was asked for.
    pub served: Mutex<Vec<u16>>,
    /// The last router `serve` was given.
    pub page: Mutex<Option<axum::Router>>,
    /// The URLs `open_browser` was asked for.
    pub opened: Mutex<Vec<String>>,
    /// `serve` fails as if the port were taken.
    pub port_taken: Mutex<bool>,
    /// What `read_secret` answers, in order; `None` once they run out.
    pub secrets: Mutex<Vec<Option<String>>>,
    /// The prompts `read_secret` was given.
    pub secret_prompts: Mutex<Vec<String>>,
    /// The config file each `open_ui` was given.
    pub uis: Mutex<Vec<Option<PathBuf>>>,
}

impl FakeHost {
    pub fn add_file(&self, path: impl Into<PathBuf>) {
        self.files.lock().unwrap().push(path.into());
    }

    pub fn page(&self) -> axum::Router {
        self.page
            .lock()
            .unwrap()
            .clone()
            .expect("a page was served")
    }
}

impl Host for FakeHost {
    fn is_file(&self, path: &Path) -> bool {
        self.files.lock().unwrap().iter().any(|p| p == path)
    }

    fn sqlite_shell(&self, database: &Path, migrate: &[PathBuf]) -> goldman::Result<u8> {
        self.shells
            .lock()
            .unwrap()
            .push((database.to_path_buf(), migrate.to_vec()));
        Ok(*self.shell_status.lock().unwrap())
    }

    fn hostname(&self) -> String {
        "server-box".to_owned()
    }

    fn session_key(&self) -> String {
        SESSION_KEY.to_owned()
    }

    fn serve(&self, port: u16, app: axum::Router, ready: &mut dyn FnMut()) -> goldman::Result<()> {
        if *self.port_taken.lock().unwrap() {
            return Err(goldman::Error::Client(format!(
                "Cannot listen on 127.0.0.1:{port}: Address already in use"
            )));
        }
        self.served.lock().unwrap().push(port);
        *self.page.lock().unwrap() = Some(app);
        ready();
        Ok(())
    }

    fn open_browser(&self, url: &str) -> goldman::Result<()> {
        self.opened.lock().unwrap().push(url.to_owned());
        Ok(())
    }

    fn read_secret(&self, prompt: &str) -> goldman::Result<Option<String>> {
        self.secret_prompts.lock().unwrap().push(prompt.to_owned());
        let mut secrets = self.secrets.lock().unwrap();
        Ok(if secrets.is_empty() {
            None
        } else {
            secrets.remove(0)
        })
    }

    fn open_ui(
        &self,
        config_path: Option<&Path>,
        _env: &goldman::config::Env,
        _system_zone: &str,
    ) -> goldman::Result<()> {
        self.uis
            .lock()
            .unwrap()
            .push(config_path.map(Path::to_path_buf));
        Ok(())
    }
}
