//! Choosing which backup copies to delete, as a pure function of the names in the folder.
//! Copying and deleting real files is tested in `tests/integration/backup.rs`.

use goldman::storage::copies_to_delete;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_oldest_copies_beyond_the_newest_few_are_chosen() {
    let folder = names(&[
        "goldman-20261103-000000.db",
        "goldman-20261101-000000.db",
        "goldman-20261102-000000.db",
        "goldman-20261104-000000.db",
    ]);

    assert_eq!(
        copies_to_delete(&folder, "goldman", ".db", 2),
        ["goldman-20261101-000000.db", "goldman-20261102-000000.db"]
    );
}

#[test]
fn nothing_is_chosen_while_there_are_no_more_copies_than_asked() {
    let folder = names(&["goldman-20261101-000000.db"]);

    assert!(copies_to_delete(&folder, "goldman", ".db", 1).is_empty());
    assert!(copies_to_delete(&[], "goldman", ".db", 1).is_empty());
}

#[test]
fn files_that_are_not_copies_are_never_chosen() {
    let folder = names(&[
        "goldman-20261101-000000.db",
        "goldman-notes.db",
        "goldman-20261101-000000.db.bak",
        "other-20261101-000000.db",
        "goldman-2026110x-000000.db",
        "readme.txt",
    ]);

    assert!(copies_to_delete(&folder, "goldman", ".db", 0) == ["goldman-20261101-000000.db"]);
}
