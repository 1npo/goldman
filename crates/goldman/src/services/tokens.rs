//! Plaid access tokens: one JSON document in the `pass` entry `goldman/token.json`.
//!
//! [`TokenStore`] reads, changes, and writes the document under an exclusive lock on a
//! lock file, so concurrent writers never lose each other's changes. The document
//! lives in a [`TokenBackend`]: [`PassBackend`] keeps it encrypted in the password
//! store, writing the new ciphertext beside the entry and renaming it into place, so
//! a crash leaves either the old document or the new one.
//!
//! The Plaid Quickstart's shape (no `version`, no `accounts`) is read as-is and
//! written back as version 1.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::config::{Env, Paths, PlaidEnvironment};
use crate::error::{Error, Result};
use crate::secrets::{Secret, UNLOCK_HINT, redact};
use crate::services::gpg::{self, Gpg, GpgFailure, SystemGpg};
use crate::system::{Fs, LockGuard, Locks, OsFs, OsLocks};

/// The document version this build reads and writes.
pub const VERSION: u64 = 1;
/// The pass entry that holds the document.
pub const ENTRY: &str = "goldman/token.json";

/// An account as Link reported it when the Item was linked.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TokenAccount {
    pub account_id: String,
    pub name: Option<String>,
    pub mask: Option<String>,
    /// Plaid's account `type`.
    pub kind: Option<String>,
    pub subtype: Option<String>,
    pub official_name: Option<String>,
}

/// An account this Item carries on from a removed or replaced one, so that sync hides
/// the history they share.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Resume {
    /// This Item's account.
    pub account_id: String,
    /// The older account it takes over.
    pub takes_over: String,
}

/// One linked Item. `Debug` shows the access token as `Secret(***)`.
#[derive(Clone, Debug, PartialEq)]
pub struct TokenEntry {
    pub item_id: String,
    pub access_token: Secret,
    pub environment: PlaidEnvironment,
    pub institution_id: Option<String>,
    pub institution_name: Option<String>,
    pub accounts: Vec<TokenAccount>,
    pub linked_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    /// Items this one replaced (a duplicate relink), whose accounts sync retires.
    pub replaces: Vec<String>,
    /// The accounts it takes over, recorded when it was linked (empty: none). `None` for
    /// a link made before goldman recorded them, which hides what it replaced by Item.
    pub resumes: Option<Vec<Resume>>,
}

impl TokenEntry {
    /// An entry with only the required fields.
    #[must_use]
    pub fn new(item_id: &str, access_token: Secret, environment: PlaidEnvironment) -> Self {
        Self {
            item_id: item_id.to_owned(),
            access_token,
            environment,
            institution_id: None,
            institution_name: None,
            accounts: Vec::new(),
            linked_at: None,
            updated_at: None,
            replaces: Vec::new(),
            resumes: None,
        }
    }
}

/// Where the token document is kept.
pub trait TokenBackend {
    /// Names `entry` for messages, such as `pass entry goldman/token.json`.
    fn describe(&self, entry: &str) -> String;
    /// The document, or `None` when it doesn't exist.
    fn read(&self, entry: &str) -> Result<Option<String>>;
    /// Replaces the document; on failure the old one is left intact.
    fn write(&self, entry: &str, text: &str) -> Result<()>;
}

/// Reads and writes the token document `entry` in a backend.
pub struct TokenStore<B> {
    entry: String,
    backend: B,
    lock_path: PathBuf,
    fs: Arc<dyn Fs>,
    locks: Arc<dyn Locks>,
}

impl TokenStore<PassBackend<SystemGpg>> {
    /// The real store: `entry` (the config's `token_entry`, [`ENTRY`] by default) in
    /// the password store, locked by `token.lock` in the lock directory.
    #[must_use]
    pub fn open(entry: &str, paths: &Paths, env: &Env) -> Self {
        Self::new(
            entry,
            PassBackend::new(paths.password_store.clone(), env, SystemGpg),
            paths.lock_dir.join("token.lock"),
        )
    }
}

impl<B: TokenBackend> TokenStore<B> {
    #[must_use]
    pub fn new(entry: &str, backend: B, lock_path: PathBuf) -> Self {
        Self::with_system(entry, backend, lock_path, Arc::new(OsFs), Arc::new(OsLocks))
    }

    /// Like [`TokenStore::new`], making the lock folder through `fs` and locking
    /// through `locks` (fakes, in unit tests).
    #[must_use]
    pub fn with_system(
        entry: &str,
        backend: B,
        lock_path: PathBuf,
        fs: Arc<dyn Fs>,
        locks: Arc<dyn Locks>,
    ) -> Self {
        Self {
            entry: entry.to_owned(),
            backend,
            lock_path,
            fs,
            locks,
        }
    }

    /// Where the tokens live, for messages (`pass entry goldman/token.json`).
    #[must_use]
    pub fn location(&self) -> String {
        self.backend.describe(&self.entry)
    }

    /// Every entry, in document order; empty when the document doesn't exist yet.
    pub fn load(&self) -> Result<Vec<TokenEntry>> {
        match self.backend.read(&self.entry)? {
            None => Ok(Vec::new()),
            Some(text) => parse(&text, &self.location()),
        }
    }

    /// The entries for one Plaid environment, in document order.
    pub fn items(&self, environment: PlaidEnvironment) -> Result<Vec<TokenEntry>> {
        let mut entries = self.load()?;
        entries.retain(|e| e.environment == environment);
        Ok(entries)
    }

    pub fn get(&self, item_id: &str) -> Result<Option<TokenEntry>> {
        Ok(self.load()?.into_iter().find(|e| e.item_id == item_id))
    }

    /// Adds `entry`, or replaces the one with the same `item_id` in its place.
    pub fn upsert(&self, entry: TokenEntry) -> Result<()> {
        self.modify(
            |entries| match entries.iter_mut().find(|e| e.item_id == entry.item_id) {
                Some(stored) => *stored = entry,
                None => entries.push(entry),
            },
        )
    }

    /// Deletes the entry for `item_id` and returns it; `None` if there was none.
    pub fn remove(&self, item_id: &str) -> Result<Option<TokenEntry>> {
        let mut removed = None;
        self.modify(|entries| {
            if let Some(at) = entries.iter().position(|e| e.item_id == item_id) {
                removed = Some(entries.remove(at));
            }
        })?;
        Ok(removed)
    }

    fn modify(&self, change: impl FnOnce(&mut Vec<TokenEntry>)) -> Result<()> {
        let _lock = self.lock()?;
        let mut entries = self.load()?;
        change(&mut entries);
        self.backend.write(&self.entry, &dump(&entries))?;
        tracing::debug!("Wrote {} Items to {}", entries.len(), self.location());
        Ok(())
    }

    /// The lock file, locked exclusively until it is dropped.
    fn lock(&self) -> Result<LockGuard> {
        let fail = |e: &io::Error| {
            Error::TokenStore(format!(
                "Cannot open the lock file {}: {}",
                self.lock_path.display(),
                strerror(e)
            ))
        };
        if let Some(parent) = self.lock_path.parent() {
            self.fs.create_private_dir(parent).map_err(|e| fail(&e))?;
        }
        self.locks.lock(&self.lock_path).map_err(|e| fail(&e))
    }
}

// --- The document -----------------------------------------------------------------

/// The entries of a token document (goldman's, or the Plaid Quickstart's
/// `tokens.json`), in document order. `location` names it in error messages.
pub fn parse_document(text: &str, location: &str) -> Result<Vec<TokenEntry>> {
    parse(text, location)
}

fn parse(text: &str, location: &str) -> Result<Vec<TokenEntry>> {
    let fail = Error::TokenStore;
    let data: Value =
        serde_json::from_str(text).map_err(|_| fail(format!("{location} is not valid JSON")))?;
    let Value::Object(data) = data else {
        return Err(fail(format!("{location} must hold a JSON object")));
    };
    if let Some(version) = data.get("version")
        && version.as_u64() != Some(VERSION)
    {
        let shown = version
            .as_str()
            .map_or_else(|| version.to_string(), str::to_owned);
        return Err(fail(format!(
            "{location} has version {shown}; this goldman reads version {VERSION}"
        )));
    }
    let empty = Map::new();
    let items = match data.get("items") {
        None => &empty,
        Some(Value::Object(items)) => items,
        Some(_) => {
            return Err(fail(format!(
                "{location}: items must be an object keyed by item_id"
            )));
        }
    };
    items
        .iter()
        .map(|(item_id, raw)| {
            entry(item_id, raw).map_err(|why| fail(format!("{location}: item {item_id} {why}")))
        })
        .collect()
}

/// Why an entry is malformed, worded as the end of a sentence about it.
type Malformed = String;

fn entry(item_id: &str, data: &Value) -> Result<TokenEntry, Malformed> {
    let Value::Object(data) = data else {
        return Err("must be an object".to_owned());
    };
    let token = match data.get("access_token") {
        Some(Value::String(token)) if !token.is_empty() => token.clone(),
        _ => return Err("has no access_token".to_owned()),
    };
    let environment = match data.get("environment").and_then(Value::as_str) {
        Some("sandbox") => PlaidEnvironment::Sandbox,
        Some("production") => PlaidEnvironment::Production,
        _ => return Err("environment must be one of sandbox, production".to_owned()),
    };
    let accounts = match data.get("accounts") {
        None => &[][..],
        Some(Value::Array(accounts)) => accounts.as_slice(),
        Some(_) => return Err("accounts must be a list".to_owned()),
    };
    let not_ids = || "replaces must be a list of item ids".to_owned();
    let replaces = match data.get("replaces") {
        None => Vec::new(),
        Some(Value::Array(ids)) => ids
            .iter()
            .map(|id| id.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(not_ids)?,
        Some(_) => return Err(not_ids()),
    };
    let resumes = match data.get("resumes") {
        None | Some(Value::Null) => None,
        Some(Value::Array(pairs)) => Some(pairs.iter().map(resume).collect::<Result<_, _>>()?),
        Some(_) => return Err(not_resumes()),
    };
    Ok(TokenEntry {
        item_id: item_id.to_owned(),
        access_token: Secret::new(token),
        environment,
        institution_id: opt_str(data, "institution_id")?,
        institution_name: opt_str(data, "institution_name")?,
        accounts: accounts.iter().map(account).collect::<Result<_, _>>()?,
        linked_at: timestamp(data, "linked_at")?,
        updated_at: timestamp(data, "updated_at")?,
        replaces,
        resumes,
    })
}

fn not_resumes() -> Malformed {
    "resumes must be a list of account_id and takes_over".to_owned()
}

fn resume(data: &Value) -> Result<Resume, Malformed> {
    let id = |key: &str| data.get(key).and_then(Value::as_str).map(str::to_owned);
    match (id("account_id"), id("takes_over")) {
        (Some(account_id), Some(takes_over)) => Ok(Resume {
            account_id,
            takes_over,
        }),
        _ => Err(not_resumes()),
    }
}

fn account(data: &Value) -> Result<TokenAccount, Malformed> {
    let missing = || "every account needs an account_id".to_owned();
    let Value::Object(data) = data else {
        return Err(missing());
    };
    let Some(Value::String(account_id)) = data.get("account_id") else {
        return Err(missing());
    };
    Ok(TokenAccount {
        account_id: account_id.clone(),
        name: opt_str(data, "name")?,
        mask: opt_str(data, "mask")?,
        kind: opt_str(data, "type")?,
        subtype: opt_str(data, "subtype")?,
        official_name: opt_str(data, "official_name")?,
    })
}

fn opt_str(data: &Map<String, Value>, key: &str) -> Result<Option<String>, Malformed> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

/// An ISO timestamp with a UTC offset, as Python's `datetime.fromisoformat` read it.
fn timestamp(data: &Map<String, Value>, key: &str) -> Result<Option<Timestamp>, Malformed> {
    let Some(text) = opt_str(data, key)? else {
        return Ok(None);
    };
    if let Ok(at) = text.parse::<Timestamp>() {
        return Ok(Some(at));
    }
    if text.parse::<jiff::civil::DateTime>().is_ok() {
        return Err(format!("{key} has no time zone"));
    }
    Err(format!("{key} is not an ISO timestamp"))
}

#[derive(Serialize)]
struct Document {
    version: u64,
    items: Map<String, Value>,
}

#[derive(Serialize)]
struct EntryOut<'a> {
    access_token: &'a str,
    environment: &'static str,
    institution_id: Option<&'a str>,
    institution_name: Option<&'a str>,
    accounts: Vec<AccountOut<'a>>,
    linked_at: Option<String>,
    updated_at: Option<String>,
    replaces: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    resumes: Option<&'a [Resume]>,
}

#[derive(Serialize)]
struct AccountOut<'a> {
    account_id: &'a str,
    name: Option<&'a str>,
    official_name: Option<&'a str>,
    mask: Option<&'a str>,
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    subtype: Option<&'a str>,
}

/// The document as version 1, in the key order the Python build wrote.
fn dump(entries: &[TokenEntry]) -> String {
    let items = entries
        .iter()
        .map(|e| {
            let out = EntryOut {
                access_token: e.access_token.expose(),
                environment: e.environment.as_str(),
                institution_id: e.institution_id.as_deref(),
                institution_name: e.institution_name.as_deref(),
                accounts: e
                    .accounts
                    .iter()
                    .map(|a| AccountOut {
                        account_id: &a.account_id,
                        name: a.name.as_deref(),
                        official_name: a.official_name.as_deref(),
                        mask: a.mask.as_deref(),
                        kind: a.kind.as_deref(),
                        subtype: a.subtype.as_deref(),
                    })
                    .collect(),
                linked_at: e.linked_at.map(isoformat),
                updated_at: e.updated_at.map(isoformat),
                replaces: &e.replaces,
                resumes: e.resumes.as_deref(),
            };
            let value = serde_json::to_value(out).expect("an entry serializes");
            (e.item_id.clone(), value)
        })
        .collect();
    let document = Document {
        version: VERSION,
        items,
    };
    let mut text = serde_json::to_string_pretty(&document).expect("the document serializes");
    text.push('\n');
    text
}

/// `at` in UTC as Python's `datetime.isoformat()` writes it: microseconds only when
/// there are any.
fn isoformat(at: Timestamp) -> String {
    let utc = at.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let base = utc.strftime("%Y-%m-%dT%H:%M:%S");
    match utc.subsec_nanosecond() / 1000 {
        0 => format!("{base}+00:00"),
        micros => format!("{base}.{micros:06}+00:00"),
    }
}

// --- The password store -----------------------------------------------------------

/// A `pass` entry, read and written with gpg directly. Honours `PASSWORD_STORE_KEY`
/// and `PASSWORD_STORE_GPG_OPTS` as `pass` does. `pass insert` writes straight over
/// the entry, so writes go to `<entry>.gpg.tmp` first and are renamed into place.
pub struct PassBackend<G> {
    store_dir: PathBuf,
    gpg_args: Vec<String>,
    keys: Option<Vec<String>>,
    gpg: G,
}

impl<G: Gpg> PassBackend<G> {
    #[must_use]
    pub fn new(store_dir: PathBuf, env: &Env, gpg: G) -> Self {
        Self {
            store_dir,
            gpg_args: gpg::pass_args(env.get("PASSWORD_STORE_GPG_OPTS")),
            keys: env
                .get("PASSWORD_STORE_KEY")
                .filter(|k| !k.trim().is_empty())
                .map(|k| k.split_whitespace().map(str::to_owned).collect()),
            gpg,
        }
    }

    /// The entry's file: `<store>/<entry>.gpg`.
    #[must_use]
    pub fn path(&self, entry: &str) -> PathBuf {
        self.store_dir.join(format!("{entry}.gpg"))
    }

    /// `PASSWORD_STORE_KEY`, else the ids in the `.gpg-id` nearest the entry.
    fn recipients(&self, entry: &str) -> Result<Vec<String>> {
        if let Some(keys) = &self.keys {
            return Ok(keys.clone());
        }
        let path = self.path(entry);
        let mut directory = path.parent();
        while let Some(dir) = directory {
            if let Ok(text) = fs::read_to_string(dir.join(".gpg-id")) {
                let ids: Vec<String> = text
                    .lines()
                    .map(|line| line.split('#').next().unwrap_or_default().trim())
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
                    .collect();
                if !ids.is_empty() {
                    return Ok(ids);
                }
            }
            if dir == self.store_dir {
                break;
            }
            directory = dir.parent();
        }
        Err(Error::TokenStore(format!(
            "No .gpg-id found for the pass entry {entry} in {}. \
             Run `pass init <gpg-id>` first.",
            self.store_dir.display()
        )))
    }

    fn run(&self, args: &[String], input: Option<&str>, entry: &str, verb: &str) -> Result<String> {
        self.gpg.run(args, input).map_err(|failure| {
            Error::TokenStore(match failure {
                GpgFailure::NotInstalled => {
                    format!("Cannot {verb} the pass entry {entry}: gpg is not installed")
                }
                GpgFailure::TimedOut => {
                    format!("Timed out trying to {verb} the pass entry {entry}. {UNLOCK_HINT}")
                }
                GpgFailure::Failed => {
                    format!("Cannot {verb} the pass entry {entry}. {UNLOCK_HINT}")
                }
            })
        })
    }

    fn encrypt_into_place(&self, entry: &str, text: &str, path: &Path, tmp: &Path) -> Result<()> {
        let failed = |e: &io::Error| {
            Error::TokenStore(format!(
                "Cannot write the pass entry {entry}: {}",
                redact(&strerror(e))
            ))
        };
        if let Some(parent) = path.parent() {
            private_dir(parent).map_err(|e| failed(&e))?;
        }
        if let Err(e) = fs::remove_file(tmp)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(failed(&e));
        }
        let mut args = self.gpg_args.clone();
        args.push("--encrypt".to_owned());
        for recipient in self.recipients(entry)? {
            args.push("-r".to_owned());
            args.push(recipient);
        }
        args.push("--output".to_owned());
        args.push(tmp.to_string_lossy().into_owned());
        self.run(&args, Some(text), entry, "write")?;
        // Opened for writing, because Windows refuses to sync a read-only handle.
        let written = OpenOptions::new()
            .write(true)
            .open(tmp)
            .map_err(|e| failed(&e))?;
        make_private(&written).map_err(|e| failed(&e))?;
        written.sync_all().map_err(|e| failed(&e))?;
        drop(written);
        fs::rename(tmp, path).map_err(|e| failed(&e))
    }
}

impl<G: Gpg> TokenBackend for PassBackend<G> {
    fn describe(&self, entry: &str) -> String {
        format!("pass entry {entry}")
    }

    fn read(&self, entry: &str) -> Result<Option<String>> {
        let path = self.path(entry);
        if !path.exists() {
            return Ok(None);
        }
        let mut args = self.gpg_args.clone();
        args.push("--decrypt".to_owned());
        args.push(path.to_string_lossy().into_owned());
        self.run(&args, None, entry, "read").map(Some)
    }

    fn write(&self, entry: &str, text: &str) -> Result<()> {
        let path = self.path(entry);
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let result = self.encrypt_into_place(entry, text, &path, &tmp);
        let _ = fs::remove_file(&tmp);
        result
    }
}

// --- Files ------------------------------------------------------------------------

/// The OS's description of `error`, without Rust's `(os error N)` suffix.
pub(crate) fn strerror(error: &io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(at) => text[..at].to_owned(),
        None => text,
    }
}

/// Creates `dir` and its missing parents, readable only by the user.
fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Makes `file` readable only by the user, as `pass` does with its umask 077.
#[cfg(unix)]
fn make_private(file: &File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(fs::Permissions::from_mode(0o600))
}

/// Windows has no mode bits; a new file takes its directory's permissions.
#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)] // The Unix version can fail.
fn make_private(_file: &File) -> io::Result<()> {
    Ok(())
}
