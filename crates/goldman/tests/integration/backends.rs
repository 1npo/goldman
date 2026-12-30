//! How the shared cases in `tests/cases/` run in the integration target: on a real
//! SQLite file in a temporary folder. The plain unit tests are left out; they run in
//! the unit target.

/// Defines each case as a test, binding `$db` to a fresh SQLite database.
macro_rules! backend_cases {
    ($($(#[$attr:meta])* fn $name:ident($db:ident) $body:block)*) => {
        $(
            $(#[$attr])*
            #[test]
            fn $name() {
                let dir = tempfile::tempdir().unwrap();
                let $db = goldman::storage::SqliteDb::open(&dir.path().join("goldman.db"))
                    .unwrap();
                $body
            }
        )*
    };
}
pub(crate) use backend_cases;

/// Drops its items: plain unit tests run in the unit target only.
macro_rules! unit_only {
    ($($item:item)*) => {};
}
pub(crate) use unit_only;
