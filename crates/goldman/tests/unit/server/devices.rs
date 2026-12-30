//! Device tokens, over an in-memory filesystem, lock table, clock, and random source.
//! The real file's mode, the real lock, and `server::start` live in the integration tests.

use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;

use goldman::Error;
use goldman::domain::FixedClock;
use goldman::server::DeviceStore;
use goldman::system::Locks;
use jiff::tz::TimeZone;

use crate::fakes::{MemFs, MemLocks, SeqRandom};
use crate::support::t0;

const DIR: &str = "/data";
const FILE: &str = "/data/devices.json";
const LOCK: &str = "/data/devices.lock";

struct Rig {
    store: DeviceStore,
    fs: Arc<MemFs>,
    locks: Arc<MemLocks>,
    random: Arc<SeqRandom>,
}

fn rig() -> Rig {
    let fs = Arc::new(MemFs::new());
    let locks = Arc::new(MemLocks::new());
    let random = Arc::new(SeqRandom::new());
    let clock = Arc::new(FixedClock::new(t0(), TimeZone::UTC));
    let store = DeviceStore::with_system(
        Path::new(DIR),
        fs.clone(),
        locks.clone(),
        clock,
        random.clone(),
    );
    Rig {
        store,
        fs,
        locks,
        random,
    }
}

fn names(store: &DeviceStore) -> Vec<String> {
    store.list().unwrap().into_iter().map(|d| d.name).collect()
}

mod add {
    use super::*;

    #[test]
    fn the_token_is_the_random_bytes_as_64_hex_digits() {
        let rig = rig();

        let token = rig.store.add("laptop").unwrap();

        assert_eq!(
            token,
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"
        );
    }

    #[test]
    fn each_device_gets_a_different_token() {
        let rig = rig();

        let first = rig.store.add("laptop").unwrap();
        let second = rig.store.add("phone").unwrap();

        assert_ne!(first, second);
    }

    /// SERVER-B002.
    #[test]
    fn the_token_is_never_stored_only_its_hash() {
        let rig = rig();

        let token = rig.store.add("laptop").unwrap();

        let stored = rig.fs.text(FILE).unwrap();
        assert!(!stored.contains(&token));
        assert!(stored.contains("\"hash\""));
    }

    #[test]
    fn the_file_and_its_folder_are_written_as_private() {
        let rig = rig();

        rig.store.add("laptop").unwrap();

        assert_eq!(rig.fs.mode(FILE), Some(0o600));
        assert!(rig.fs.has_dir(DIR));
    }

    #[test]
    fn the_creation_time_comes_from_the_clock() {
        let rig = rig();

        rig.store.add("laptop").unwrap();

        assert_eq!(rig.store.list().unwrap()[0].created_at, t0());
    }

    #[test]
    fn a_blank_name_is_refused_and_nothing_is_written() {
        let rig = rig();

        let err = rig.store.add("  ").unwrap_err();

        assert_eq!(err.to_string(), "A device needs a name");
        assert_eq!(rig.fs.text(FILE), None);
    }

    #[test]
    fn the_name_is_trimmed() {
        let rig = rig();

        rig.store.add("  laptop ").unwrap();

        assert_eq!(names(&rig.store), ["laptop"]);
    }

    #[test]
    fn a_name_in_use_is_refused() {
        let rig = rig();
        rig.store.add("laptop").unwrap();

        let err = rig.store.add("laptop").unwrap_err();

        assert!(matches!(err, Error::Duplicate(_)));
        assert_eq!(err.to_string(), "Device 'laptop' already has a token");
        assert_eq!(names(&rig.store), ["laptop"]);
    }

    #[test]
    fn no_randomness_means_no_token_and_no_file() {
        let rig = rig();
        rig.random.fail();

        let err = rig.store.add("laptop").unwrap_err();

        assert!(
            err.to_string()
                .contains("Cannot get random bytes: no entropy")
        );
        assert_eq!(rig.fs.text(FILE), None);
    }

    #[test]
    fn a_failed_write_is_reported_and_keeps_the_old_devices() {
        let rig = rig();
        rig.store.add("laptop").unwrap();
        rig.fs.fail_writes_with(ErrorKind::StorageFull);

        let err = rig.store.add("phone").unwrap_err();

        assert!(err.to_string().contains("cannot write"));
        assert_eq!(names(&rig.store), ["laptop"]);
    }
}

mod list {
    use super::*;

    #[test]
    fn a_store_with_no_file_has_no_devices() {
        let rig = rig();

        assert!(rig.store.list().unwrap().is_empty());
    }

    #[test]
    fn devices_come_in_the_order_they_were_added() {
        let rig = rig();
        rig.store.add("phone").unwrap();
        rig.store.add("laptop").unwrap();

        assert_eq!(names(&rig.store), ["phone", "laptop"]);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_reported() {
        let rig = rig();
        rig.fs.fail_reads_with(ErrorKind::PermissionDenied);

        let err = rig.store.list().unwrap_err();

        assert!(err.to_string().contains("cannot read"));
    }

    #[test]
    fn a_file_that_is_not_a_device_file_is_reported() {
        let rig = rig();
        rig.fs.put(FILE, "not json");

        let err = rig.store.list().unwrap_err();

        assert!(err.to_string().contains("is not a device token file"));
    }

    #[test]
    fn a_file_of_another_version_is_reported() {
        let rig = rig();
        rig.fs.put(FILE, r#"{"version": 2, "devices": []}"#);

        let err = rig.store.list().unwrap_err();

        assert!(
            err.to_string()
                .contains("has version 2, but this build reads version 1")
        );
    }

    #[test]
    fn a_device_with_a_bad_time_is_named() {
        let rig = rig();
        rig.fs.put(
            FILE,
            r#"{"version": 1, "devices": [{"name": "laptop", "hash": "x", "created_at": "soon"}]}"#,
        );

        let err = rig.store.list().unwrap_err();

        assert!(err.to_string().contains("has a bad time for 'laptop'"));
    }
}

mod revoke {
    use super::*;

    #[test]
    fn a_revoked_token_stops_working_and_the_name_can_be_used_again() {
        let rig = rig();
        let token = rig.store.add("laptop").unwrap();

        rig.store.revoke("laptop").unwrap();

        assert_eq!(rig.store.verify(&token).unwrap(), None);
        assert!(rig.store.list().unwrap().is_empty());
        assert_ne!(rig.store.add("laptop").unwrap(), token);
    }

    #[test]
    fn an_unknown_device_is_named_in_the_error() {
        let rig = rig();

        let err = rig.store.revoke("ghost").unwrap_err();

        assert!(matches!(err, Error::NotFound(_)));
        assert_eq!(err.to_string(), "No device named 'ghost'");
    }

    #[test]
    fn only_the_named_device_loses_its_token() {
        let rig = rig();
        rig.store.add("laptop").unwrap();
        let phone = rig.store.add("phone").unwrap();

        rig.store.revoke("laptop").unwrap();

        assert_eq!(rig.store.verify(&phone).unwrap().as_deref(), Some("phone"));
    }
}

mod revoke_token {
    use super::*;

    #[test]
    fn only_that_token_stops_working() {
        let rig = rig();
        let laptop = rig.store.add("laptop").unwrap();
        let phone = rig.store.add("phone").unwrap();

        rig.store.revoke_token(&laptop).unwrap();

        assert_eq!(rig.store.verify(&laptop).unwrap(), None);
        assert_eq!(rig.store.verify(&phone).unwrap().as_deref(), Some("phone"));
    }

    #[test]
    fn a_token_already_gone_leaves_a_new_one_of_the_same_name() {
        let rig = rig();
        let old = rig.store.add("laptop").unwrap();
        rig.store.revoke("laptop").unwrap();
        let new = rig.store.add("laptop").unwrap();

        rig.store.revoke_token(&old).unwrap();

        assert_eq!(rig.store.verify(&new).unwrap().as_deref(), Some("laptop"));
    }
}

mod verify {
    use super::*;

    #[test]
    fn a_token_finds_its_device() {
        let rig = rig();
        let laptop = rig.store.add("laptop").unwrap();
        let phone = rig.store.add("phone").unwrap();

        assert_eq!(
            rig.store.verify(&laptop).unwrap().as_deref(),
            Some("laptop")
        );
        assert_eq!(rig.store.verify(&phone).unwrap().as_deref(), Some("phone"));
    }

    #[test]
    fn an_unknown_or_empty_token_is_nobody() {
        let rig = rig();
        rig.store.add("laptop").unwrap();

        assert_eq!(rig.store.verify("not-a-token").unwrap(), None);
        assert_eq!(rig.store.verify("").unwrap(), None);
    }

    #[test]
    fn the_file_is_read_on_every_check() {
        let rig = rig();
        let token = rig.store.add("laptop").unwrap();
        let other = DeviceStore::with_system(
            Path::new(DIR),
            rig.fs.clone(),
            rig.locks.clone(),
            Arc::new(FixedClock::new(t0(), TimeZone::UTC)),
            Arc::new(SeqRandom::new()),
        );

        other.revoke("laptop").unwrap();

        assert_eq!(rig.store.verify(&token).unwrap(), None);
    }
}

mod locking {
    use super::*;

    #[test]
    fn the_lock_is_released_after_a_change() {
        let rig = rig();

        rig.store.add("laptop").unwrap();

        assert_eq!(rig.locks.held(), 0);
    }

    #[test]
    fn the_lock_is_released_when_the_change_is_refused() {
        let rig = rig();
        rig.store.add("laptop").unwrap();

        rig.store.add("laptop").unwrap_err();

        assert_eq!(rig.locks.held(), 0);
    }

    #[test]
    fn a_lock_held_elsewhere_stops_the_change_until_it_is_released() {
        let rig = rig();
        let elsewhere = rig.locks.lock(Path::new(LOCK)).unwrap();

        let err = rig.store.add("laptop").unwrap_err();
        drop(elsewhere);

        assert!(err.to_string().contains("cannot lock"));
        assert_eq!(rig.fs.text(FILE), None);
        rig.store.add("laptop").unwrap();
    }

    #[test]
    fn a_lock_that_cannot_be_taken_is_reported_and_nothing_is_written() {
        let rig = rig();
        rig.locks.refuse_with(ErrorKind::PermissionDenied);

        let err = rig.store.revoke("laptop").unwrap_err();

        assert!(err.to_string().contains("cannot lock"));
        assert_eq!(rig.fs.text(FILE), None);
    }
}
