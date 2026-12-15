//! `goldman accounts`, from `tests/integration/app/test_accounts_cli.py`.

use goldman::storage::{Database, Tx};

use super::Machine;
use crate::support::{account, item};

#[test]
fn lists_each_account_of_an_item_on_its_own_line() {
    let machine = Machine::connected();
    let mut tx = machine.api().db.begin().unwrap();
    tx.upsert_item(&item("item-1")).unwrap();
    for (id, name) in [("acct-1", "Checking"), ("acct-2", "Savings")] {
        let mut a = account(id, "item-1");
        a.name = name.to_owned();
        tx.upsert_account(&a).unwrap();
    }
    tx.commit().unwrap();

    let run = machine.run(&["accounts"]);

    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(
        run.stdout,
        "ACCOUNT ID  INSTITUTION          NAME      MASK  TYPE      ITEM\n\
         acct-1      First Platypus Bank  Checking  0000  checking  item-1\n\
         acct-2      First Platypus Bank  Savings   0000  checking  item-1\n"
    );
}

#[test]
fn missing_details_show_as_dashes_and_the_type_stands_in_for_the_subtype() {
    let machine = Machine::connected();
    let mut tx = machine.api().db.begin().unwrap();
    let mut i = item("item-1");
    i.institution_name = None;
    tx.upsert_item(&i).unwrap();
    let mut a = account("acct-1", "item-1");
    (a.mask, a.subtype, a.kind) = (Some(String::new()), None, "credit".to_owned());
    tx.upsert_account(&a).unwrap();
    tx.commit().unwrap();

    let run = machine.run(&["accounts"]);

    assert_eq!(
        run.stdout.lines().nth(1).unwrap(),
        "acct-1      -            Plaid Checking  -     credit  item-1"
    );
}

#[test]
fn no_accounts_says_so() {
    let run = Machine::connected().run(&["accounts"]);

    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "No accounts. Run goldman sync.\n")
    );
}
