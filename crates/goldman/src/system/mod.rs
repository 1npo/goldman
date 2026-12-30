//! The operating system as injected dependencies: files, locks, randomness, sleeping,
//! and HTTP.
//!
//! Code that needs one takes a trait object, so unit tests give it a fake that keeps
//! everything in memory (`tests/fakes/`) and integration tests give it the real thing.
//! Time is the same idea, in [`crate::domain::clock`]. The traits grow as code moves
//! behind them; each method is here because something calls it.

pub mod browser;
pub mod gpg;
mod http;
mod smtp;

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::Path;
use std::time::Duration;

pub use http::{HttpRequest, HttpResponse, HttpTransport, NetworkError, ReqwestTransport, reason};
pub use smtp::{LettreSmtp, SmtpClient, SmtpSettings, SmtpTls};

/// This machine's name, if it says.
#[must_use]
pub fn hostname() -> Option<String> {
    let from_env = ["HOSTNAME", "COMPUTERNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok());
    from_env
        .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
}

/// What a held lock is: dropping it releases the lock.
pub type LockGuard = Box<dyn Send>;

/// Files, as the code that keeps private data needs them.
pub trait Fs: Send + Sync {
    /// The whole file. A missing file is an error of kind `NotFound`.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// The whole file as text. A missing file is an error of kind `NotFound`.
    fn read_to_string(&self, path: &Path) -> io::Result<String>;

    /// Makes `dir` and any missing parents, readable by the owner only.
    fn create_private_dir(&self, dir: &Path) -> io::Result<()>;

    /// Replaces `path` with `bytes` through a temporary file and a rename, so a crash
    /// leaves the old file or the new one. The file is readable by the owner only.
    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Deletes the file. A missing file is an error of kind `NotFound`.
    fn remove(&self, path: &Path) -> io::Result<()>;
}

/// Exclusive locks on a path, held across processes.
pub trait Locks: Send + Sync {
    /// Waits for the lock on `path` and returns it; drop the guard to release it.
    fn lock(&self, path: &Path) -> io::Result<LockGuard>;
}

/// Random bytes.
pub trait Random: Send + Sync {
    fn fill(&self, bytes: &mut [u8]) -> io::Result<()>;
}

/// Waiting. With a fake clock it advances the clock instead of waiting.
pub trait Sleeper: Send + Sync {
    fn sleep(&self, duration: Duration);
}

/// The real filesystem.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsFs;

impl Fs for OsFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        fs::read_to_string(path)
    }

    fn create_private_dir(&self, dir: &Path) -> io::Result<()> {
        create_private_dir(dir)
    }

    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_private(path, bytes)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }
}

/// Advisory file locks (`flock`): the lock file is created if it doesn't exist, readable
/// by the owner only.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsLocks;

impl Locks for OsLocks {
    fn lock(&self, path: &Path) -> io::Result<LockGuard> {
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(path)?;
        file.lock()?;
        Ok(Box::new(file))
    }
}

/// The operating system's random number generator.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsRandom;

impl Random for OsRandom {
    fn fill(&self, bytes: &mut [u8]) -> io::Result<()> {
        getrandom::fill(bytes).map_err(|e| io::Error::other(e.to_string()))
    }
}

/// Sleeps the calling thread.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsSleeper;

impl Sleeper for OsSleeper {
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

#[cfg(unix)]
pub(crate) fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
pub(crate) fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// Writes `bytes` to `path` through a temporary file and a rename, so a crash leaves
/// the old file or the new one. The file is mode 0600.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)
}
