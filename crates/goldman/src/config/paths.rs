//! Where goldman keeps its files.
//!
//! Linux (and other Unix) follows the XDG base directories exactly as the Python build
//! did; Windows keeps config, data, and locks in `%APPDATA%\goldman`.

use std::path::{Path, PathBuf};

use super::Env;

pub const APP_NAME: &str = "goldman";

/// The directories goldman reads and writes, resolved from one [`Env`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    /// Holds `config.toml` and the client's files.
    pub config_dir: PathBuf,
    /// Holds the database by default.
    pub data_dir: PathBuf,
    /// Holds lock files, such as the token store's.
    pub lock_dir: PathBuf,
    /// The `pass` store: `$PASSWORD_STORE_DIR`, else `~/.password-store`.
    pub password_store: PathBuf,
}

impl Paths {
    #[must_use]
    pub fn from_env(env: &Env) -> Self {
        let home = home(env);
        let password_store = env
            .get("PASSWORD_STORE_DIR")
            .map_or_else(|| home.join(".password-store"), PathBuf::from);
        let (config_dir, data_dir, lock_dir) = dirs(env, &home);
        Self {
            home,
            config_dir,
            data_dir,
            lock_dir,
            password_store,
        }
    }

    /// `text` as a path, with a leading `~` replaced by the home directory.
    #[must_use]
    pub fn expand(&self, text: &str) -> PathBuf {
        if text == "~" {
            return self.home.clone();
        }
        match text
            .strip_prefix("~/")
            .or_else(|| text.strip_prefix("~\\").filter(|_| cfg!(windows)))
        {
            Some(rest) => self.home.join(rest),
            None => PathBuf::from(text),
        }
    }
}

#[cfg(not(windows))]
fn home(env: &Env) -> PathBuf {
    env.get("HOME")
        .map(PathBuf::from)
        .or_else(std::env::home_dir)
        .unwrap_or_default()
}

#[cfg(windows)]
fn home(env: &Env) -> PathBuf {
    env.get("USERPROFILE")
        .map(PathBuf::from)
        .or_else(std::env::home_dir)
        .unwrap_or_default()
}

/// `(config, data, lock)` directories.
#[cfg(not(windows))]
fn dirs(env: &Env, home: &Path) -> (PathBuf, PathBuf, PathBuf) {
    // `$XDG_*` only counts when absolute, per the XDG spec.
    let xdg = |var: &str| env.get(var).map(Path::new).filter(|p| p.is_absolute());
    let config = xdg("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), Path::to_path_buf);
    let data = xdg("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), Path::to_path_buf);
    let lock = xdg("XDG_RUNTIME_DIR").map_or_else(|| home.join(".local/state"), Path::to_path_buf);
    (
        config.join(APP_NAME),
        data.join(APP_NAME),
        lock.join(APP_NAME),
    )
}

#[cfg(windows)]
fn dirs(env: &Env, home: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let appdata = env
        .get("APPDATA")
        .map_or_else(|| home.join("AppData").join("Roaming"), PathBuf::from)
        .join(APP_NAME);
    (appdata.clone(), appdata.clone(), appdata)
}
