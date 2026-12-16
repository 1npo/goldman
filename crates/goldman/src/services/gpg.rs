//! Running `gpg`, for the password store: [`Gpg`] is the seam the tests fake, and
//! [`SystemGpg`] runs the real program with no shell and a timeout.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_mins(2);

/// Why gpg gave nothing. Never carries gpg's output, which may hold secrets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpgFailure {
    NotInstalled,
    TimedOut,
    /// gpg exited with an error, or could not be run (usually a locked key).
    Failed,
}

/// Runs gpg with `args` (everything after the program name), feeding it `input` when
/// given, and returns its standard output.
pub trait Gpg {
    fn run(&self, args: &[String], input: Option<&str>) -> Result<String, GpgFailure>;
}

/// The `gpg` on `PATH` (Gpg4win's `gpg.exe` on Windows). stderr is discarded.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemGpg;

impl Gpg for SystemGpg {
    fn run(&self, args: &[String], input: Option<&str>) -> Result<String, GpgFailure> {
        let mut child = Command::new("gpg")
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => GpgFailure::NotInstalled,
                _ => GpgFailure::Failed,
            })?;
        // Write and read on threads, so a gpg waiting on pinentry can't block the
        // timeout.
        let writer = child.stdin.take().map(|mut stdin| {
            let input = input.unwrap_or_default().to_owned();
            std::thread::spawn(move || stdin.write_all(input.as_bytes()))
        });
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let reader = std::thread::spawn(move || {
            let mut text = String::new();
            stdout.read_to_string(&mut text).map(|_| text)
        });
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|_| GpgFailure::Failed)? {
                break status;
            }
            if started.elapsed() > TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GpgFailure::TimedOut);
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let wrote = writer.is_none_or(|w| w.join().is_ok_and(|r| r.is_ok()));
        let text = reader.join().ok().and_then(Result::ok);
        match text {
            Some(text) if status.success() && wrote => Ok(text),
            _ => Err(GpgFailure::Failed),
        }
    }
}

/// The options every gpg call for the password store starts with:
/// `PASSWORD_STORE_GPG_OPTS` (split on whitespace), then the ones `pass` uses.
#[must_use]
pub fn pass_args(gpg_opts: Option<&str>) -> Vec<String> {
    gpg_opts
        .unwrap_or_default()
        .split_whitespace()
        .chain([
            "--quiet",
            "--yes",
            "--compress-algo=none",
            "--no-encrypt-to",
        ])
        .map(str::to_owned)
        .collect()
}
