//! Device tokens: who may call the API. `goldman server token add <device>` makes one.
//!
//! A token is 256 random bits as 64 hex digits, shown once. Only its SHA-256 hash is
//! stored, in `devices.json` in the server's data directory. The file is read on every
//! check, so `token revoke` takes effect in a running server without any signal.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::domain::{Clock, SystemClock};
use crate::error::{Error, Result};
use crate::system::{Fs, Locks, OsFs, OsLocks, OsRandom, Random};

const FILE: &str = "devices.json";
const LOCK: &str = "devices.lock";
const VERSION: u64 = 1;

/// A device that holds a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub created_at: Timestamp,
}

#[derive(Serialize, Deserialize)]
struct Document {
    version: u64,
    devices: Vec<Stored>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    name: String,
    /// SHA-256 of the token, as hex.
    hash: String,
    /// RFC 3339.
    created_at: String,
}

/// The device tokens kept in a data directory.
#[derive(Clone)]
pub struct DeviceStore {
    dir: PathBuf,
    fs: Arc<dyn Fs>,
    locks: Arc<dyn Locks>,
    clock: Arc<dyn Clock>,
    random: Arc<dyn Random>,
}

impl std::fmt::Debug for DeviceStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceStore")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl DeviceStore {
    /// The store in `dir`, on the real filesystem, locks, clock, and randomness.
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        Self::with_system(
            dir,
            Arc::new(OsFs),
            Arc::new(OsLocks),
            Arc::new(SystemClock::new(TimeZone::UTC)),
            Arc::new(OsRandom),
        )
    }

    /// The store in `dir`, with the system boundaries given (fakes, in unit tests).
    #[must_use]
    pub fn with_system(
        dir: &Path,
        fs: Arc<dyn Fs>,
        locks: Arc<dyn Locks>,
        clock: Arc<dyn Clock>,
        random: Arc<dyn Random>,
    ) -> Self {
        Self {
            dir: dir.to_path_buf(),
            fs,
            locks,
            clock,
            random,
        }
    }

    /// Gives `name` a new token and returns it. This is the only time it is seen.
    pub fn add(&self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("A device needs a name".to_owned()));
        }
        let mut bytes = [0_u8; 32];
        self.random
            .fill(&mut bytes)
            .map_err(|e| self.fail(&format!("Cannot get random bytes: {e}")))?;
        let token = hex(&bytes);
        self.change(|devices| {
            if devices.iter().any(|d| d.name == name) {
                return Err(Error::Duplicate(format!(
                    "Device '{name}' already has a token"
                )));
            }
            devices.push(Stored {
                name: name.to_owned(),
                hash: hash(&token),
                created_at: self.clock.now().timestamp().to_string(),
            });
            Ok(())
        })?;
        Ok(token)
    }

    /// The devices, in the order they were added.
    pub fn list(&self) -> Result<Vec<Device>> {
        self.read()?
            .into_iter()
            .map(|d| {
                let created_at = d
                    .created_at
                    .parse()
                    .map_err(|_| self.fail(&format!("has a bad time for '{}'", d.name)))?;
                Ok(Device {
                    name: d.name,
                    created_at,
                })
            })
            .collect()
    }

    /// Ends `name`'s token.
    pub fn revoke(&self, name: &str) -> Result<()> {
        self.change(|devices| {
            let before = devices.len();
            devices.retain(|d| d.name != name);
            if devices.len() == before {
                return Err(Error::NotFound(format!("No device named '{name}'")));
            }
            Ok(())
        })
    }

    /// Ends `token`, and no other: how a device disconnects itself. A token that is
    /// already gone is not an error.
    pub fn revoke_token(&self, token: &str) -> Result<()> {
        let gone = hash(token);
        self.change(|devices| {
            devices.retain(|d| d.hash != gone);
            Ok(())
        })
    }

    /// The name of the device that holds `token`, if any.
    pub fn verify(&self, token: &str) -> Result<Option<String>> {
        let wanted = hash(token);
        Ok(self
            .read()?
            .into_iter()
            .find(|d| d.hash == wanted)
            .map(|d| d.name))
    }

    fn path(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    fn fail(&self, what: &str) -> Error {
        Error::Server(format!("{}: {what}", self.path().display()))
    }

    fn read(&self) -> Result<Vec<Stored>> {
        let text = match self.fs.read_to_string(&self.path()) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(self.fail(&format!("cannot read ({e})"))),
        };
        let document: Document =
            serde_json::from_str(&text).map_err(|_| self.fail("is not a device token file"))?;
        if document.version != VERSION {
            return Err(self.fail(&format!(
                "has version {}, but this build reads version {VERSION}",
                document.version
            )));
        }
        Ok(document.devices)
    }

    /// Applies `edit` to the stored devices under an exclusive lock, and writes them
    /// back unless it refuses.
    fn change(&self, edit: impl FnOnce(&mut Vec<Stored>) -> Result<()>) -> Result<()> {
        self.fs
            .create_private_dir(&self.dir)
            .map_err(|e| self.fail(&format!("cannot create ({e})")))?;
        let _lock = self
            .locks
            .lock(&self.dir.join(LOCK))
            .map_err(|e| self.fail(&format!("cannot lock ({e})")))?;
        let mut devices = self.read()?;
        edit(&mut devices)?;
        let text = serde_json::to_string_pretty(&Document {
            version: VERSION,
            devices,
        })
        .expect("a device list serializes");
        self.fs
            .write_private(&self.path(), text.as_bytes())
            .map_err(|e| self.fail(&format!("cannot write ({e})")))
    }
}

fn hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}
