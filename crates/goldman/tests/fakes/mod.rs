//! In-memory stand-ins for the system boundaries in `goldman::system`. They touch no
//! disk, lock nothing across processes, and draw no real randomness, so a test that
//! uses them is deterministic. `tests/guard.rs` keeps this folder free of real I/O.

#![allow(dead_code)]

pub mod amazon;
pub mod api;
pub mod host;
pub mod http;
pub mod ops;
pub mod plaid;
pub mod remote;
pub mod services;
pub mod smtp;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use goldman::domain::FixedClock;
use goldman::system::{Fs, LockGuard, Locks, Random, Sleeper};

/// A filesystem in a map. It records the mode each file was asked to have, so a test
/// can check that private data is written privately.
#[derive(Default)]
pub struct MemFs {
    state: Mutex<FsState>,
}

#[derive(Default)]
struct FsState {
    files: HashMap<PathBuf, File>,
    dirs: HashSet<PathBuf>,
    /// Reads fail with this kind of error, whatever the path.
    read_error: Option<io::ErrorKind>,
    /// Writes fail with this kind of error, leaving the old file in place.
    write_error: Option<io::ErrorKind>,
    /// Making a directory fails with this kind of error.
    dir_error: Option<io::ErrorKind>,
    /// Deleting fails with this kind of error, leaving the file in place.
    remove_error: Option<io::ErrorKind>,
}

struct File {
    bytes: Vec<u8>,
    mode: u32,
}

impl MemFs {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts a file there, as if it had always existed.
    pub fn put(&self, path: impl AsRef<Path>, text: &str) {
        self.state.lock().unwrap().files.insert(
            path.as_ref().to_path_buf(),
            File {
                bytes: text.as_bytes().to_vec(),
                mode: 0o644,
            },
        );
    }

    /// Puts a binary file there.
    pub fn put_bytes(&self, path: impl AsRef<Path>, bytes: &[u8]) {
        self.state.lock().unwrap().files.insert(
            path.as_ref().to_path_buf(),
            File {
                bytes: bytes.to_vec(),
                mode: 0o644,
            },
        );
    }

    /// Deletes the file, if it is there.
    pub fn delete(&self, path: impl AsRef<Path>) {
        self.state.lock().unwrap().files.remove(path.as_ref());
    }

    /// The file's text, or `None` when there is no such file.
    pub fn text(&self, path: impl AsRef<Path>) -> Option<String> {
        let state = self.state.lock().unwrap();
        let file = state.files.get(path.as_ref())?;
        Some(String::from_utf8(file.bytes.clone()).expect("a text file"))
    }

    /// The file's bytes, or `None` when there is no such file.
    pub fn bytes(&self, path: impl AsRef<Path>) -> Option<Vec<u8>> {
        let state = self.state.lock().unwrap();
        Some(state.files.get(path.as_ref())?.bytes.clone())
    }

    /// The mode the file was written with.
    pub fn mode(&self, path: impl AsRef<Path>) -> Option<u32> {
        let state = self.state.lock().unwrap();
        state.files.get(path.as_ref()).map(|f| f.mode)
    }

    /// Whether a private directory was made there.
    pub fn has_dir(&self, path: impl AsRef<Path>) -> bool {
        self.state.lock().unwrap().dirs.contains(path.as_ref())
    }

    pub fn fail_reads_with(&self, kind: io::ErrorKind) {
        self.state.lock().unwrap().read_error = Some(kind);
    }

    pub fn fail_writes_with(&self, kind: io::ErrorKind) {
        self.state.lock().unwrap().write_error = Some(kind);
    }

    pub fn fail_dirs_with(&self, kind: io::ErrorKind) {
        self.state.lock().unwrap().dir_error = Some(kind);
    }

    pub fn fail_removes_with(&self, kind: io::ErrorKind) {
        self.state.lock().unwrap().remove_error = Some(kind);
    }
}

impl Fs for MemFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let state = self.state.lock().unwrap();
        if let Some(kind) = state.read_error {
            return Err(io::Error::from(kind));
        }
        state
            .files
            .get(path)
            .map(|file| file.bytes.clone())
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        let state = self.state.lock().unwrap();
        if let Some(kind) = state.read_error {
            return Err(io::Error::new(kind, "read failed"));
        }
        let file = state
            .files
            .get(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))?;
        String::from_utf8(file.bytes.clone())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    fn create_private_dir(&self, dir: &Path) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if let Some(kind) = state.dir_error {
            return Err(io::Error::new(kind, "cannot make the directory"));
        }
        state.dirs.insert(dir.to_path_buf());
        Ok(())
    }

    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if let Some(kind) = state.write_error {
            return Err(io::Error::new(kind, "write failed"));
        }
        state.files.insert(
            path.to_path_buf(),
            File {
                bytes: bytes.to_vec(),
                mode: 0o600,
            },
        );
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if let Some(kind) = state.remove_error {
            return Err(io::Error::new(kind, "remove failed"));
        }
        state
            .files
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))
    }
}

/// Locks in memory. A lock that is already held makes the next `lock` fail at once
/// instead of waiting, so a test sees contention without a second thread.
#[derive(Default)]
pub struct MemLocks {
    held: std::sync::Arc<Mutex<HashSet<PathBuf>>>,
    refuse: Mutex<Option<io::ErrorKind>>,
}

impl MemLocks {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many locks are held now.
    pub fn held(&self) -> usize {
        self.held.lock().unwrap().len()
    }

    /// Every later `lock` fails with this kind of error.
    pub fn refuse_with(&self, kind: io::ErrorKind) {
        *self.refuse.lock().unwrap() = Some(kind);
    }
}

struct Held {
    path: PathBuf,
    held: std::sync::Arc<Mutex<HashSet<PathBuf>>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.held.lock().unwrap().remove(&self.path);
    }
}

impl Locks for MemLocks {
    fn lock(&self, path: &Path) -> io::Result<LockGuard> {
        if let Some(kind) = *self.refuse.lock().unwrap() {
            return Err(io::Error::new(kind, "lock refused"));
        }
        if !self.held.lock().unwrap().insert(path.to_path_buf()) {
            return Err(io::Error::new(io::ErrorKind::WouldBlock, "already locked"));
        }
        Ok(Box::new(Held {
            path: path.to_path_buf(),
            held: self.held.clone(),
        }))
    }
}

/// Bytes that count up: the first call fills `0, 1, 2, …`, the next carries on from
/// where it stopped. It can be made to fail.
#[derive(Default)]
pub struct SeqRandom {
    next: Mutex<u8>,
    fail: Mutex<bool>,
}

impl SeqRandom {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fail(&self) {
        *self.fail.lock().unwrap() = true;
    }
}

impl Random for SeqRandom {
    fn fill(&self, bytes: &mut [u8]) -> io::Result<()> {
        if *self.fail.lock().unwrap() {
            return Err(io::Error::other("no entropy"));
        }
        let mut next = self.next.lock().unwrap();
        for byte in bytes {
            *byte = *next;
            *next = next.wrapping_add(1);
        }
        Ok(())
    }
}

/// A sleeper that does not wait: it moves a [`FixedClock`] forward by the time asked
/// for, and remembers each wait, so a test sees the backoff without waiting for it.
pub struct FakeSleeper {
    clock: Arc<FixedClock>,
    slept: Mutex<Vec<Duration>>,
}

impl FakeSleeper {
    #[must_use]
    pub fn new(clock: Arc<FixedClock>) -> Self {
        Self {
            clock,
            slept: Mutex::default(),
        }
    }

    /// Every wait, in order.
    pub fn slept(&self) -> Vec<Duration> {
        self.slept.lock().unwrap().clone()
    }
}

impl Sleeper for FakeSleeper {
    fn sleep(&self, duration: Duration) {
        self.slept.lock().unwrap().push(duration);
        self.clock
            .advance(jiff::SignedDuration::try_from(duration).expect("a wait in range"));
    }
}
