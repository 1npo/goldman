//! How the shared cases in `tests/cases/` run in the unit target: on the in-memory
//! backend, with the plain unit tests included.

/// Defines each case as a test, binding `$db` to a fresh in-memory database.
macro_rules! backend_cases {
    ($($(#[$attr:meta])* fn $name:ident($db:ident) $body:block)*) => {
        $(
            $(#[$attr])*
            #[test]
            fn $name() {
                let $db = goldman::storage::MemoryDb::new();
                $body
            }
        )*
    };
}
pub(crate) use backend_cases;

/// Keeps its items: plain unit tests that need no backend run here.
macro_rules! unit_only {
    ($($item:item)*) => { $($item)* };
}
pub(crate) use unit_only;
