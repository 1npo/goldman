//! `goldman review --interactive`, from `test_classify_cli.py`'s walk cases: the
//! prompts, picks, skips, rules made on the way, and what it prints at the end.

use std::sync::Arc;

use goldman::domain::{ClassificationSource, Condition, RuleField, TextOp};
use goldman::server::services::AlertReport;
use goldman::storage::{Database, Tx};

use super::{Machine, Run};
use crate::fakes::ops::ScriptedOps;
use crate::support::{day, seed_account, seed_category, txn};

/// Dining and Groceries, and two charges at Trader Joe's waiting for a category:
/// `t-1` ($45.67, November 10) and `t-2` ($5.00, November 12).
fn queue(machine: &Machine) {
    let mut tx = machine.api().db.begin().unwrap();
    seed_account(&mut tx);
    seed_category(&mut tx, "Groceries");
    seed_category(&mut tx, "Dining");
    tx.upsert_transaction(&txn("t-1", "45.67", day(2026, 11, 10)))
        .unwrap();
    tx.upsert_transaction(&txn("t-2", "5.00", day(2026, 11, 12)))
        .unwrap();
    tx.commit().unwrap();
}

fn machine() -> Machine {
    let machine = Machine::connected();
    queue(&machine);
    machine
}

fn walk(machine: &Machine, input: &str) -> Run {
    let run = machine.run_with_input(&["review", "--interactive"], input);
    assert_eq!((run.code, run.stderr.as_str()), (0, ""), "{run:?}");
    run
}

/// The category `t` now has, and how it got it.
fn category_of(machine: &Machine, t: &str) -> Option<(String, ClassificationSource)> {
    let tx = machine.api().db.begin().unwrap();
    let current = tx.current_classification(t).unwrap()?;
    let category = tx
        .transaction_category(current.transaction_category_id?)
        .unwrap()
        .unwrap();
    Some((category.name, current.source))
}

const HEADER: &str = "Categories:\n   1  Dining\n   2  Groceries\n";
const FIRST: &str = "\n[1/2] 2026-11-10  Plaid Checking  -$45.67  Trader Joe's\n";
const SECOND: &str = "\n[2/2] 2026-11-12  Plaid Checking  -$5.00  Trader Joe's\n";
const PICK: &str = "Category (number, s = skip, q = quit): ";

#[test]
fn a_pick_without_a_rule_and_a_skip() {
    let machine = machine();

    let run = walk(&machine, "1\nn\ns\n");

    assert_eq!(
        run.stdout,
        format!(
            "{HEADER}{FIRST}{PICK}Create a rule? merchant = \"Trader Joe's\" -> Dining \
             [y/N/e(dit)]: {SECOND}{PICK}\nReviewed: 1 categorized, 1 skipped\n"
        )
    );
    assert_eq!(
        category_of(&machine, "t-1"),
        Some(("Dining".to_owned(), ClassificationSource::Manual))
    );
    assert_eq!(category_of(&machine, "t-2"), None);
}

#[test]
fn a_rule_from_a_pick_categorizes_the_rest_which_is_then_not_asked_about() {
    let machine = machine();

    let run = walk(&machine, "2\ny\n");

    assert!(
        run.stdout.ends_with(
            "[y/N/e(dit)]: Added rule 1; it categorized 1 more\n\nReviewed: 1 categorized, 0 skipped\n"
        ),
        "{run:?}"
    );
    assert!(!run.stdout.contains("[2/2]"));
    assert_eq!(
        category_of(&machine, "t-2"),
        Some(("Groceries".to_owned(), ClassificationSource::Rule))
    );
}

#[test]
fn an_edited_rule_uses_the_pattern_and_match_given() {
    let machine = machine();

    let run = walk(&machine, "2\ne\nTrader\ncontains\n");

    assert!(
        run.stdout.contains(
            "[y/N/e(dit)]: Pattern [Trader Joe's]: Match (exact/contains/regex) [exact]: \
             Added rule 1; it categorized 1 more\n"
        ),
        "{run:?}"
    );
    let rules = machine.api().db.begin().unwrap().rules(true).unwrap();
    assert_eq!(
        rules[0].when,
        Condition::text(RuleField::Merchant, TextOp::Contains, "Trader").into()
    );
}

#[test]
fn an_edit_left_empty_keeps_the_proposed_rule() {
    let machine = machine();

    walk(&machine, "2\ne\n\n\n");

    let rules = machine.api().db.begin().unwrap().rules(true).unwrap();
    assert_eq!(
        rules[0].when,
        Condition::text(RuleField::Merchant, TextOp::Exact, "Trader Joe's").into()
    );
}

#[test]
fn an_unknown_match_makes_no_rule() {
    let machine = machine();

    let run = walk(&machine, "2\ne\nTrader\nfuzzy\nq\n");

    assert!(
        run.stdout
            .contains("'fuzzy' is not exact, contains, or regex; no rule made.\n"),
        "{run:?}"
    );
    assert!(
        machine
            .api()
            .db
            .begin()
            .unwrap()
            .rules(true)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        category_of(&machine, "t-1"),
        Some(("Groceries".to_owned(), ClassificationSource::Manual))
    );
}

#[test]
fn a_rule_the_server_refuses_is_reported_and_the_pick_stands() {
    let machine = machine();

    let run = walk(&machine, "2\ne\n(?=Trader)\nregex\nq\n");

    assert!(run.stdout.contains("Rule not added: "), "{run:?}");
    assert!(
        machine
            .api()
            .db
            .begin()
            .unwrap()
            .rules(true)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        category_of(&machine, "t-1"),
        Some(("Groceries".to_owned(), ClassificationSource::Manual))
    );
    assert!(run.stdout.ends_with("Reviewed: 1 categorized, 0 skipped\n"));
}

#[test]
fn a_wrong_answer_is_asked_again() {
    let run = walk(&machine(), "9\nx\n\nq\n");

    let again = "Enter a number from 1 to 2, s, or q.\n";
    assert_eq!(
        run.stdout,
        format!(
            "{HEADER}{FIRST}{PICK}{again}{PICK}{again}{PICK}{again}{PICK}\n\
             Reviewed: 0 categorized, 0 skipped\n"
        )
    );
}

#[test]
fn the_end_of_input_stops_the_walk() {
    let run = walk(&machine(), "");

    assert_eq!(
        run.stdout,
        format!("{HEADER}{FIRST}{PICK}\nReviewed: 0 categorized, 0 skipped\n")
    );
}

#[test]
fn the_end_of_input_at_the_rule_question_makes_no_rule() {
    let machine = machine();

    walk(&machine, "2\n");

    assert!(
        machine
            .api()
            .db
            .begin()
            .unwrap()
            .rules(true)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        category_of(&machine, "t-1"),
        Some(("Groceries".to_owned(), ClassificationSource::Manual))
    );
}

#[test]
fn a_terminal_walks_by_default_and_list_still_lists() {
    let mut machine = machine();
    machine.interactive = true;

    let walked = machine.run_with_input(&["review"], "q\n");
    let listed = machine.run(&["review", "--list"]);

    assert!(walked.stdout.starts_with(HEADER), "{walked:?}");
    assert!(listed.stdout.starts_with("DATE  "), "{listed:?}");
}

#[test]
fn an_empty_queue_says_so_without_prompting() {
    let run = walk(&Machine::connected(), "");

    assert_eq!(run.stdout, "Nothing to review\n");
}

#[test]
fn the_alerts_the_picks_sent_are_listed_at_the_end() {
    let ops = Arc::new(ScriptedOps::default());
    *ops.alerts.lock().unwrap() = AlertReport {
        subjects: vec!["Groceries is at 80% of its budget".to_owned()],
        ..AlertReport::default()
    };
    let machine = Machine::connected_with(ops);
    queue(&machine);

    let run = walk(&machine, "2\nn\n2\nn\n");

    assert!(
        run.stdout.ends_with(
            "Reviewed: 2 categorized, 0 skipped\nSent 2 alerts:\n  \
             Groceries is at 80% of its budget\n  Groceries is at 80% of its budget\n"
        ),
        "{run:?}"
    );
}
