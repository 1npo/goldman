//! The real filesystem under `Config::load` and `system_timezone`: a file whose mode
//! refuses a read, and the `localtime` symlink. What the loader makes of the text is tested
//! in `tests/unit/config/load.rs` over an in-memory filesystem. Unix only: both tests use
//! Unix file modes and symlinks.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};

use goldman::Error;
use goldman::config::{Config, Env};

#[test]
fn an_unreadable_file_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, "").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&path).is_ok() {
        return; // running as a user who can read mode-000 files
    }

    let message = match Config::load_in(Some(&path), &Env::default(), "UTC") {
        Err(Error::Config(message)) => message,
        other => panic!("expected a config error, got {other:?}"),
    };

    assert_eq!(
        message,
        format!(
            "Cannot read config file {}: Permission denied",
            path.display()
        )
    );
}

mod system_zone {
    use super::*;
    use goldman::config::system_timezone;

    fn link_to(dir: &Path, zone: &str) -> PathBuf {
        let target = dir.join("usr/share/zoneinfo").join(zone);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"").unwrap();
        let link = dir.join("localtime");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        link
    }

    #[test]
    fn tz_wins() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::from_pairs([("TZ", "Asia/Tokyo")]);
        assert_eq!(
            system_timezone(&env, &dir.path().join("none")),
            "Asia/Tokyo"
        );
        let env = Env::from_pairs([("TZ", ":Asia/Tokyo")]);
        assert_eq!(
            system_timezone(&env, &dir.path().join("none")),
            "Asia/Tokyo"
        );
    }

    #[test]
    fn the_localtime_link_names_the_zone() {
        let dir = tempfile::tempdir().unwrap();
        let link = link_to(dir.path(), "America/Chicago");

        assert_eq!(system_timezone(&Env::default(), &link), "America/Chicago");
        let env = Env::from_pairs([("TZ", ":/etc/localtime")]);
        assert_eq!(system_timezone(&env, &link), "America/Chicago");
    }

    #[test]
    fn no_tz_and_no_link_gives_utc() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            system_timezone(&Env::default(), &dir.path().join("missing")),
            "UTC"
        );
    }
}
