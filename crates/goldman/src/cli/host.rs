//! [`Host`] on the real machine: programs on `PATH`, a browser, and a web server on
//! the loopback address.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;

use super::Host;
use crate::error::{Error, Result};
use crate::system::{OsRandom, Random as _};

/// This machine.
pub struct OsHost;

/// `program` in a folder on `PATH`.
fn on_path(program: &str) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_owned()
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&name))
        .find(|candidate| candidate.is_file())
}

impl Host for OsHost {
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn sqlite_shell(&self, database: &Path, migrate: &[PathBuf]) -> Result<u8> {
        let Some(sqlite3) = on_path("sqlite3") else {
            return Err(Error::Client(
                "sqlite3 is not installed (on Debian: sudo apt install sqlite3)".to_owned(),
            ));
        };
        for path in migrate {
            crate::storage::open(path)?;
        }
        let status = std::process::Command::new(&sqlite3)
            .arg(database)
            .status()
            .map_err(|e| Error::Client(format!("Cannot run {}: {e}", sqlite3.display())))?;
        Ok(status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .unwrap_or(1))
    }

    fn hostname(&self) -> String {
        crate::server::hostname().unwrap_or_else(|| "this-machine".to_owned())
    }

    fn session_key(&self) -> String {
        let mut bytes = [0u8; 16];
        OsRandom
            .fill(&mut bytes)
            .expect("the system has a random number generator");
        bytes.iter().fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
    }

    fn serve(&self, port: u16, app: axum::Router, ready: &mut dyn FnMut()) -> Result<()> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| Error::Client(format!("Cannot start the page: {e}")))?;
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
                .await
                .map_err(|e| {
                    Error::Client(format!(
                        "Cannot listen on 127.0.0.1:{port}: {}",
                        crate::services::tokens::strerror(&e)
                    ))
                })?;
            ready();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { continue };
                        let service = TowerToHyperService::new(app.clone());
                        tokio::spawn(async move {
                            let _ = hyper::server::conn::http1::Builder::new()
                                .serve_connection(TokioIo::new(stream), service)
                                .await;
                        });
                    }
                    _ = tokio::signal::ctrl_c() => break,
                }
            }
            Ok(())
        })
    }

    fn open_browser(&self, url: &str) -> Result<()> {
        let mut command = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "start", ""]);
            c
        } else {
            std::process::Command::new("xdg-open")
        };
        command
            .arg(url)
            .spawn()
            .map(drop)
            .map_err(|e| Error::Client(e.to_string()))
    }
}
