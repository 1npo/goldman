//! The commands that change something, from the Python CLI tests
//! (`test_budget_cli.py`, `test_txn_category_cli.py`, `test_classify_cli.py`,
//! `test_sync_cli.py`, `test_alerts_cli.py`, `test_report_cli.py`,
//! `test_reconcile_cli.py`, `test_import_cli.py`, `test_db_cli.py`,
//! `test_items_cli.py`): what each prints, its exit status, and what it changed or
//! asked of the server. The fixed clock says it is 2026-11-21 (a Saturday).

use std::sync::Arc;

use goldman::domain::{Classification, ClassificationSource, PeriodKind};
use goldman::server::services::{AlertReport, ReportOutcome, WebhookItem};
use goldman::storage::{Database, Tx};

use super::{Machine, Run};
use crate::fakes::ops::ScriptedOps;
use crate::support::{day, seed_account, seed_category, txn};

/// A machine connected to a server whose Plaid and mail calls `ops` answers.
fn with_ops() -> (Machine, Arc<ScriptedOps>) {
    let ops = Arc::new(ScriptedOps::default());
    (Machine::connected_with(ops.clone()), ops)
}

fn ok(run: &Run) -> &str {
    assert_eq!((run.code, run.stderr.as_str()), (0, ""), "{run:?}");
    &run.stdout
}

fn failed(run: &Run) -> &str {
    assert_eq!((run.code, run.stdout.as_str()), (1, ""), "{run:?}");
    &run.stderr
}

/// A machine with Groceries (budget and transaction category) and one $45.67 charge,
/// `t-1`, waiting for a category.
fn groceries() -> (Machine, Arc<ScriptedOps>) {
    let (machine, ops) = with_ops();
    let mut tx = machine.api().db.begin().unwrap();
    seed_account(&mut tx);
    seed_category(&mut tx, "Groceries");
    seed_category(&mut tx, "Dining");
    tx.upsert_transaction(&txn("t-1", "45.67", day(2026, 11, 10)))
        .unwrap();
    tx.commit().unwrap();
    (machine, ops)
}

mod budget_categories {
    use super::*;

    #[test]
    fn init_creates_the_defaults_then_says_they_exist() {
        let machine = Machine::connected();

        let first = machine.run(&["budget", "init"]);
        let again = machine.run(&["budget", "init"]);

        assert!(ok(&first).starts_with("Created "), "{first:?}");
        assert!(first.stdout.ends_with(" categories\n"));
        assert_eq!(ok(&again), "Categories already exist\n");
    }

    #[test]
    fn add_rename_and_archive_say_what_they_did() {
        let machine = Machine::connected();

        let added = machine.run(&["budget", "category", "add", " Pets ", "--no-spend"]);
        let renamed = machine.run(&["budget", "category", "rename", "Pets", "Animals"]);
        let archived = machine.run(&["budget", "category", "archive", "Animals"]);

        assert_eq!(ok(&added), "Added category Pets\n");
        assert_eq!(ok(&renamed), "Renamed Pets to Animals\n");
        assert_eq!(ok(&archived), "Archived Animals\n");
        let all = machine.run(&["budget", "category", "list", "--all"]);
        assert!(
            all.stdout.contains("Animals   no                   yes"),
            "{all:?}"
        );
    }

    #[test]
    fn a_duplicate_name_exits_1() {
        let machine = Machine::connected();
        machine.run(&["budget", "category", "add", "Pets"]);

        let run = machine.run(&["budget", "category", "add", "Pets"]);

        assert!(failed(&run).starts_with("error: "), "{run:?}");
    }

    #[test]
    fn restoring_brings_back_an_archived_category_under_its_stored_name() {
        let machine = Machine::connected();
        machine.run(&["budget", "category", "add", "Pets", "--with-txn-category"]);
        machine.run(&["txn-category", "archive", "Pets"]);
        machine.run(&["budget", "category", "archive", "Pets"]);

        let too_soon = machine.run(&["txn-category", "restore", "Pets"]);
        let category = machine.run(&["budget", "category", "restore", "pets"]);
        let member = machine.run(&["txn-category", "restore", "pets"]);
        let unknown = machine.run(&["budget", "category", "restore", "Fish"]);

        assert!(failed(&too_soon).starts_with("error: "), "{too_soon:?}");
        assert_eq!(ok(&category), "Restored Pets\n");
        assert_eq!(ok(&member), "Restored Pets\n");
        assert!(failed(&unknown).starts_with("error: "), "{unknown:?}");
        let listed = machine.run(&["budget", "category", "list"]);
        assert!(listed.stdout.contains("Pets"), "{listed:?}");
        let listed = machine.run(&["txn-category", "list"]);
        assert!(listed.stdout.contains("Pets"), "{listed:?}");
    }

    #[test]
    fn archiving_is_refused_with_a_budget_unless_forced() {
        let machine = Machine::connected();
        machine.run(&["budget", "category", "add", "Pets"]);
        machine.run(&["budget", "set", "Pets", "50", "--now"]);

        let refused = machine.run(&["budget", "category", "archive", "Pets"]);
        let forced = machine.run(&["budget", "category", "archive", "Pets", "--force"]);

        assert_eq!(refused.code, 1, "{refused:?}");
        assert_eq!(ok(&forced), "Archived Pets\n");
    }
}

mod budgets {
    use super::*;

    #[test]
    fn set_starts_with_the_next_period_by_default() {
        let (machine, _) = groceries();

        let run = machine.run(&["budget", "set", "Groceries", "600"]);

        assert_eq!(ok(&run), "Groceries: $600.00 per month, from 2026-12-01\n");
    }

    #[test]
    fn now_starts_with_the_current_period() {
        let (machine, _) = groceries();

        let run = machine.run(&[
            "budget",
            "set",
            "Groceries",
            "49.99",
            "--now",
            "--period",
            "week",
        ]);

        assert_eq!(ok(&run), "Groceries: $49.99 per week, from 2026-11-16\n");
        let stored = machine.api().db.begin().unwrap().budget_history(1).unwrap();
        assert_eq!(stored[0].period_kind, PeriodKind::Week);
    }

    #[test]
    fn thresholds_are_stored_with_the_budget() {
        let (machine, _) = groceries();

        let run = machine.run(&[
            "budget",
            "set",
            "Groceries",
            "600",
            "--effective",
            "2026-11-05",
            "--thresholds",
            "0.5,0.9",
        ]);

        assert_eq!(ok(&run), "Groceries: $600.00 per month, from 2026-11-05\n");
        let stored = machine.api().db.begin().unwrap().budget_history(1).unwrap();
        assert_eq!(stored[0].thresholds, Some(vec![0.5, 0.9]));
    }

    #[test]
    fn bad_input_exits_2_and_stores_nothing() {
        let (machine, _) = groceries();

        for args in [
            &["budget", "set", "Groceries", "lots"][..],
            &["budget", "set", "Groceries", "600", "--thresholds", "0,1"],
            &["budget", "set", "Groceries", "600", "--thresholds", "half"],
            &[
                "budget",
                "set",
                "Groceries",
                "600",
                "--now",
                "--effective",
                "2026-12-01",
            ],
            &["budget", "set", "Groceries", "600", "--effective", "soon"],
        ] {
            assert_eq!(machine.run(args).code, 2, "{args:?}");
        }
        assert!(
            machine
                .api()
                .db
                .begin()
                .unwrap()
                .budget_history(1)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn an_unknown_category_exits_1() {
        let (machine, _) = groceries();

        let run = machine.run(&["budget", "set", "Nope", "600"]);

        assert!(failed(&run).starts_with("error: "), "{run:?}");
    }

    #[test]
    fn end_ends_with_the_current_period() {
        let (machine, _) = groceries();
        machine.run(&["budget", "set", "Groceries", "600", "--now"]);

        let run = machine.run(&["budget", "end", "Groceries"]);

        assert_eq!(ok(&run), "Groceries: budget ends 2026-12-01\n");
    }

    #[test]
    fn ending_a_category_without_a_budget_exits_1() {
        let (machine, _) = groceries();

        let run = machine.run(&["budget", "end", "Groceries"]);

        assert!(failed(&run).starts_with("error: "), "{run:?}");
    }
}

mod transaction_categories {
    use super::*;

    #[test]
    fn add_rename_describe_and_archive_say_what_they_did() {
        let (machine, _) = groceries();

        let added = machine.run(&[
            "txn-category",
            "add",
            "takeout",
            "Dining",
            "--description",
            "Delivery and takeaway",
        ]);
        let renamed = machine.run(&["txn-category", "rename", "takeout", "delivery"]);
        let described = machine.run(&["txn-category", "describe", "delivery"]);
        let archived = machine.run(&["txn-category", "archive", "delivery"]);

        assert_eq!(
            ok(&added),
            "Added transaction category takeout under Dining\n"
        );
        assert_eq!(ok(&renamed), "Renamed takeout to delivery\n");
        assert_eq!(ok(&described), "Updated delivery\n");
        assert_eq!(ok(&archived), "Archived delivery\n");
        let found = machine
            .api()
            .db
            .begin()
            .unwrap()
            .transaction_category_by_name("delivery")
            .unwrap()
            .unwrap();
        assert_eq!(found.description, None);
        assert!(found.archived_at.is_some());
    }

    #[test]
    fn an_unknown_budget_category_exits_1() {
        let (machine, _) = groceries();

        let run = machine.run(&["txn-category", "add", "takeout", "Nope"]);

        assert_eq!(failed(&run), "error: No budget category named \"Nope\"\n");
    }

    #[test]
    fn assign_moves_it_and_prints_the_alerts_it_sent_first() {
        let (machine, ops) = groceries();
        *ops.alerts.lock().unwrap() = AlertReport {
            subjects: vec!["Dining: 80% of $50.00 used".to_owned()],
            ..AlertReport::default()
        };

        let run = machine.run(&["txn-category", "assign", "Groceries", "Dining"]);

        assert_eq!(
            ok(&run),
            "Sent 1 alert:\n  Dining: 80% of $50.00 used\nGroceries now counts toward Dining\n"
        );
        assert_eq!(ops.calls(), ["alerts false"]);
    }

    #[test]
    fn assign_with_nothing_due_prints_only_the_move() {
        let (machine, _) = groceries();

        let run = machine.run(&["txn-category", "assign", "Groceries", "Dining"]);

        assert_eq!(ok(&run), "Groceries now counts toward Dining\n");
    }
}

mod rules {
    use super::*;

    #[test]
    fn init_creates_rules_for_the_categories_that_exist() {
        let machine = Machine::connected();
        machine.run(&["budget", "init", "--with-txn-categories"]);

        let first = machine.run(&["rules", "init"]);
        let again = machine.run(&["rules", "init"]);

        assert!(
            ok(&first).starts_with("Created ")
                && first.stdout.contains(" rules from Plaid categories\n"),
            "{first:?}"
        );
        assert!(
            ok(&again).starts_with("Rules from Plaid categories already exist\n"),
            "{again:?}"
        );
    }

    #[test]
    fn init_names_the_categories_that_are_missing() {
        let machine = Machine::connected();

        let run = machine.run(&["rules", "init"]);

        assert!(
            ok(&run).contains("Skipped transaction categories that do not exist: "),
            "{run:?}"
        );
        assert!(run.stdout.ends_with(" (run goldman budget init)\n"));
    }

    #[test]
    fn add_prints_the_rule_and_its_category() {
        let (machine, _) = groceries();

        let run = machine.run(&[
            "rules",
            "add",
            "merchant",
            "Joe's",
            "Groceries",
            "--kind",
            "contains",
            "--min",
            "10",
        ]);

        assert_eq!(
            ok(&run),
            "Added rule 1: merchant contains \"Joe's\" and amount between $10.00.. -> Groceries\n"
        );
        let listed = machine.run(&["rules", "list"]);
        assert!(listed.stdout.contains("$10.00.."), "{listed:?}");
    }

    #[test]
    fn a_bad_regex_exits_1_and_stores_nothing() {
        let (machine, _) = groceries();

        let run = machine.run(&["rules", "add", "name", "(", "Groceries", "--kind", "regex"]);

        assert!(failed(&run).starts_with("error: "), "{run:?}");
        assert_eq!(machine.run(&["rules", "list"]).stdout, "No rules\n");
    }

    #[test]
    fn bad_input_exits_2() {
        let (machine, _) = groceries();

        assert_eq!(
            machine
                .run(&["rules", "add", "memo", "x", "Groceries"])
                .code,
            2
        );
        assert_eq!(
            machine
                .run(&["rules", "add", "name", "x", "Groceries", "--max", "lots"])
                .code,
            2
        );
    }

    #[test]
    fn disable_and_enable_say_so() {
        let (machine, _) = groceries();
        machine.run(&["rules", "add", "name", "x", "Groceries"]);

        let disabled = machine.run(&["rules", "disable", "1"]);
        let enabled = machine.run(&["rules", "enable", "1"]);

        assert_eq!(ok(&disabled), "Rule 1 disabled\n");
        assert_eq!(ok(&enabled), "Rule 1 enabled\n");
    }

    #[test]
    fn an_unknown_rule_exits_1() {
        let (machine, _) = groceries();

        assert_eq!(machine.run(&["rules", "disable", "9"]).code, 1);
        assert_eq!(
            machine.run(&["rules", "edit", "9", "--pattern", "x"]).code,
            1
        );
        assert_eq!(machine.run(&["rules", "delete", "9"]).code, 1);
        assert_eq!(machine.run(&["rules", "apply", "9"]).code, 1);
    }

    #[test]
    fn edit_changes_only_what_is_given() {
        let (machine, _) = groceries();
        machine.run(&["rules", "add", "name", "x", "Groceries", "--max", "20"]);

        let run = machine.run(&[
            "rules",
            "edit",
            "1",
            "--pattern",
            "TRADER",
            "--kind",
            "contains",
            "--category",
            "Dining",
            "--no-max",
        ]);

        assert_eq!(
            ok(&run),
            "Changed rule 1: name contains 'TRADER' -> Dining\n"
        );
        let rule = machine.api().db.begin().unwrap().rule(1).unwrap().unwrap();
        assert_eq!(
            (rule.priority, rule.when.simple().unwrap().max, rule.enabled),
            (100, None, true)
        );
        let nothing = machine.run(&["rules", "edit", "1"]);
        assert_eq!(nothing.code, 2, "{nothing:?}");
    }

    /// The conditions of the one rule, as `rules list` shows them.
    fn when(machine: &Machine) -> String {
        let listed = machine.run(&["rules", "list"]);
        let row = listed.stdout.lines().nth(1).unwrap().to_owned();
        let row = row.trim_start().split_once("100  ").unwrap().1.to_owned();
        row.split("  ").next().unwrap().to_owned()
    }

    #[test]
    fn and_and_or_apply_in_the_order_given() {
        let more = [
            "--or",
            "account contains Joint Card",
            "--and",
            "amount between 5..",
            "--or",
            "amount between ..-1,000.50",
            "--and",
            "plaid_pfc not-exact TRAVEL",
            "--and=name not-contains  FEE ",
        ];
        for at in [5, 2] {
            let (machine, _) = groceries();
            let mut args = vec!["rules", "add", "name", "AUTOPAY", "Groceries"];
            args.splice(at..at, more);
            args.extend(["--min", "20", "--kind", "regex"]);

            ok(&machine.run(&args));

            assert_eq!(
                when(&machine),
                "name regex 'AUTOPAY' and amount between $20.00.. \
                 or account contains 'Joint Card' and amount between $5.00.. \
                 or amount between ..-$1,000.50 and plaid_pfc not-exact 'TRAVEL' \
                 and name not-contains 'FEE '"
            );
        }
    }

    #[test]
    fn a_rule_may_start_with_an_amount_range() {
        let (machine, _) = groceries();

        let run = machine.run(&["rules", "add", "amount", "$5..20", "Groceries"]);

        assert_eq!(
            ok(&run),
            "Added rule 1: amount between $5.00..$20.00 -> Groceries\n"
        );
    }

    #[test]
    fn an_amount_below_zero_needs_no_separator() {
        let (machine, _) = groceries();

        let ranged = machine.run(&["rules", "add", "amount", "-100..-50", "Groceries"]);
        let joined = machine.run(&[
            "rules",
            "add",
            "name",
            "x",
            "Groceries",
            "--min",
            "-80",
            "--max",
            "-20",
        ]);

        assert_eq!(
            ok(&ranged),
            "Added rule 1: amount between -$100.00..-$50.00 -> Groceries\n"
        );
        assert!(ok(&joined).starts_with("Added rule 2: "));
    }

    #[test]
    fn conditions_that_make_no_sense_are_refused() {
        let (machine, _) = groceries();
        for (args, code, says) in [
            (
                vec!["name", "x", "Groceries", "--and", "name x"],
                2,
                "a condition is FIELD KIND VALUE",
            ),
            (
                vec!["name", "x", "Groceries", "--or", "memo exact x"],
                2,
                "'memo' is not a field",
            ),
            (
                vec!["name", "x", "Groceries", "--or", "name like x"],
                2,
                "'like' is not a kind",
            ),
            (
                vec!["name", "x", "Groceries", "--and", "amount between 5"],
                2,
                "is not an amount range",
            ),
            (
                vec!["name", "x", "Groceries", "--and", "amount exact 5"],
                2,
                "amount goes with between",
            ),
            (
                vec!["name", "x", "Groceries", "--kind", "between"],
                1,
                "between goes with amount",
            ),
            (
                vec!["amount", "5..", "Groceries", "--kind", "exact"],
                1,
                "amount goes with between",
            ),
            (
                vec!["amount", "..", "Groceries"],
                1,
                "needs a minimum or a maximum",
            ),
            (vec!["amount", "9..1", "Groceries"], 1, "above its maximum"),
            (
                vec!["name", "x", "Groceries", "--or", "name regex ("],
                1,
                "not a valid regular expression",
            ),
        ] {
            let run = machine.run(&[vec!["rules", "add"], args].concat());
            assert_eq!(run.code, code, "{run:?}");
            assert!(run.stderr.contains(says), "{run:?}");
        }
        assert_eq!(machine.run(&["rules", "list"]).stdout, "No rules\n");
    }

    #[test]
    fn edit_replaces_all_the_conditions_with_when() {
        let (machine, _) = groceries();
        machine.run(&[
            "rules",
            "add",
            "name",
            "x",
            "Groceries",
            "--or",
            "name exact y",
        ]);

        let run = machine.run(&[
            "rules",
            "edit",
            "1",
            "--when",
            "merchant contains A",
            "--and",
            "amount between 1..",
            "--or",
            "name exact B",
            "--category",
            "Dining",
        ]);

        assert_eq!(
            ok(&run),
            "Changed rule 1: merchant contains 'A' and amount between $1.00.. \
             or name exact 'B' -> Dining\n"
        );
    }

    #[test]
    fn edits_of_one_condition_are_refused_on_a_rule_with_several() {
        let (machine, _) = groceries();
        machine.run(&[
            "rules",
            "add",
            "name",
            "x",
            "Groceries",
            "--or",
            "name exact y",
        ]);

        for flags in [
            ["--pattern", "z"],
            ["--kind", "regex"],
            ["--field", "account"],
            ["--min", "1"],
        ] {
            let run = machine.run(&[&["rules", "edit", "1"], &flags[..]].concat());
            assert_eq!(
                failed(&run),
                "error: Rule 1 is name exact 'x' or name exact 'y': change its conditions with \
                 --when, --and and --or\n"
            );
        }
        // What isn't a condition can still be changed, and the conditions stay.
        let run = machine.run(&[
            "rules",
            "edit",
            "1",
            "--category",
            "Dining",
            "--priority",
            "3",
        ]);
        assert_eq!(
            ok(&run),
            "Changed rule 1: name exact 'x' or name exact 'y' -> Dining\n"
        );
    }

    #[test]
    fn edit_refuses_and_without_when_and_when_with_the_flags_it_replaces() {
        let (machine, _) = groceries();
        machine.run(&["rules", "add", "name", "x", "Groceries"]);

        let run = machine.run(&[
            "rules",
            "edit",
            "1",
            "--priority",
            "3",
            "--and",
            "name exact y",
        ]);
        assert!(
            failed(&run).contains("--and and --or follow --when"),
            "{run:?}"
        );
        let run = machine.run(&[
            "rules",
            "edit",
            "1",
            "--when",
            "name exact y",
            "--pattern",
            "z",
        ]);
        assert_eq!(run.code, 2, "{run:?}");
        assert_eq!(when(&machine), "name exact 'x'");
    }

    #[test]
    fn delete_says_what_stays() {
        let (machine, _) = groceries();
        machine.run(&["rules", "add", "name", "x", "Groceries"]);

        let run = machine.run(&["rules", "delete", "1"]);

        assert_eq!(
            ok(&run),
            "Deleted rule 1. Transactions it categorized keep their category.\n"
        );
        assert_eq!(
            machine.run(&["rules", "list", "--all"]).stdout,
            "No rules\n"
        );
    }

    #[test]
    fn apply_lists_what_moved() {
        let (machine, _) = groceries();
        machine.run(&[
            "rules",
            "add",
            "name",
            "TRADER",
            "Groceries",
            "--kind",
            "contains",
        ]);

        let run = machine.run(&["rules", "apply", "1"]);
        let again = machine.run(&["rules", "apply", "1"]);

        assert_eq!(
            ok(&run),
            "Rule 1 moved 1 transaction to Groceries:\n  2026-11-10  TRADER JOES #123  (none before)\n"
        );
        assert_eq!(ok(&again), "Rule 1 moved nothing\n");
    }
}

mod categorize {
    use super::*;

    #[test]
    fn sets_a_manual_category() {
        let (machine, ops) = groceries();

        let run = machine.run(&["categorize", "t-1", "Dining"]);

        assert_eq!(ok(&run), "t-1 -> Dining\n");
        let current = machine
            .api()
            .db
            .begin()
            .unwrap()
            .current_classification("t-1")
            .unwrap()
            .unwrap();
        assert_eq!(current.source, ClassificationSource::Manual);
        assert_eq!(ops.calls(), ["alerts false"]);
    }

    #[test]
    fn the_rule_option_adds_a_merchant_rule_and_runs_it_over_nothing() {
        let (machine, _) = groceries();
        let mut tx = machine.api().db.begin().unwrap();
        tx.upsert_transaction(&txn("t-2", "9.99", day(2026, 11, 12)))
            .unwrap();
        tx.commit().unwrap();

        let run = machine.run(&["categorize", "t-1", "Groceries", "--rule"]);

        assert_eq!(
            ok(&run),
            "t-1 -> Groceries\nAdded rule 1: merchant \"Trader Joe's\" -> Groceries\n"
        );
        let tx = machine.api().db.begin().unwrap();
        assert_eq!(tx.current_classification("t-2").unwrap(), None);
    }

    #[test]
    fn an_unknown_transaction_exits_1() {
        let (machine, _) = groceries();

        let run = machine.run(&["categorize", "nope", "Groceries"]);

        assert_eq!(failed(&run), "error: No transaction nope\n");
    }

    #[test]
    fn an_archived_category_is_refused() {
        let (machine, _) = groceries();
        machine.run(&["txn-category", "archive", "Dining"]);

        let run = machine.run(&["categorize", "t-1", "Dining"]);

        assert_eq!(
            failed(&run),
            "error: No transaction category named \"Dining\"\n"
        );
    }

    #[test]
    fn several_ids_are_set_together_and_those_already_there_are_named() {
        let (machine, ops) = groceries();
        let mut tx = machine.api().db.begin().unwrap();
        tx.upsert_transaction(&txn("t-2", "9.99", day(2026, 11, 12)))
            .unwrap();
        tx.commit().unwrap();
        machine.run(&["categorize", "t-2", "Dining"]);

        let run = machine.run(&["categorize", "t-1", "t-2", "Dining"]);

        assert_eq!(ok(&run), "1 transaction -> Dining\nAlready Dining: t-2\n");
        let tx = machine.api().db.begin().unwrap();
        let current = tx.current_classification("t-1").unwrap().unwrap();
        assert_eq!(current.source, ClassificationSource::Manual);
        assert_eq!(ops.calls(), ["alerts false", "alerts false"]);
    }

    #[test]
    fn several_ids_with_one_unknown_change_none() {
        let (machine, _) = groceries();

        let run = machine.run(&["categorize", "t-1", "nope", "Dining"]);

        assert_eq!(failed(&run), "error: No transaction nope\n");
        let tx = machine.api().db.begin().unwrap();
        assert_eq!(tx.current_classification("t-1").unwrap(), None);
    }

    #[test]
    fn the_rule_option_takes_one_id() {
        let (machine, _) = groceries();

        let run = machine.run(&["categorize", "t-1", "t-2", "Dining", "--rule"]);

        assert_eq!(failed(&run), "error: --rule takes one transaction, not 2\n");
    }

    #[test]
    fn an_id_with_odd_characters_reaches_the_server_intact() {
        let (machine, _) = groceries();

        let run = machine.run(&["categorize", "amazon:111-2/3:B0:1", "Groceries"]);

        assert_eq!(failed(&run), "error: No transaction amazon:111-2/3:B0:1\n");
    }
}

mod reclassify {
    use super::*;

    #[test]
    fn prints_the_summary_and_passes_the_options_on() {
        let (machine, ops) = with_ops();

        let run = machine.run(&["reclassify", "--since", "2026-11-01", "--source", "rule"]);

        assert_eq!(
            ok(&run),
            "Categorized 0: 0 rule, 0 decision model, 0 need a category\n"
        );
        assert_eq!(
            ops.calls(),
            ["reclassify Some(2026-11-01)..None Some(Rule) Both"]
        );
    }

    #[test]
    fn the_decision_model_as_a_source_also_answers_to_jev() {
        for source in ["model", "jev"] {
            let (machine, ops) = with_ops();

            ok(&machine.run(&["reclassify", "--source", source]));

            assert_eq!(
                ops.calls(),
                ["reclassify None..None Some(Jev) Both"],
                "{source}"
            );
        }
    }

    #[test]
    fn a_dry_run_says_what_it_would_do() {
        let (machine, ops) = with_ops();

        let run = machine.run(&["reclassify", "--dry-run"]);

        assert_eq!(
            ok(&run),
            "Would examine 6: 2 moved by a rule, 1 unchanged by a rule, 3 to ask the decision model, 0 left alone\n"
        );
        assert_eq!(ops.calls(), ["preview None..None None Both"]);
    }

    #[test]
    fn a_dry_run_says_what_it_would_not_change() {
        let (machine, ops) = with_ops();
        {
            let mut preview = ops.redo_preview.lock().unwrap();
            preview.by_hand = 2;
            preview.inherited = 1;
        }

        let run = machine.run(&["reclassify", "--dry-run"]);

        assert_eq!(
            ok(&run).lines().nth(1),
            Some("Would not change: 2 chosen by hand, 1 inherited")
        );
    }

    #[test]
    fn an_end_date_and_a_method_are_passed_on_to_the_run_and_the_dry_run() {
        for method in ["both", "model", "rules"] {
            let (machine, ops) = with_ops();
            let args = [
                "reclassify",
                "--since",
                "2026-11-01",
                "--until",
                "2026-11-30",
                "--method",
                method,
            ];

            ok(&machine.run(&args));
            ok(&machine.run(&[&args[..], &["--dry-run"]].concat()));

            let named = format!("{}{}", &method[..1].to_uppercase(), &method[1..]);
            let asked = format!("Some(2026-11-01)..Some(2026-11-30) None {named}");
            assert_eq!(
                ops.calls(),
                [format!("reclassify {asked}"), format!("preview {asked}")],
                "{method}"
            );
        }
    }

    #[test]
    fn a_bad_date_or_method_exits_2() {
        for args in [
            ["--since", "soon"],
            ["--until", "soon"],
            ["--method", "jev"],
        ] {
            let (machine, ops) = with_ops();

            let run = machine.run(&["reclassify", args[0], args[1]]);

            assert_eq!(run.code, 2, "{args:?}");
            assert!(ops.calls().is_empty());
        }
    }
}

mod sync {
    use super::*;

    fn synced(
        machine: &Machine,
        ops: &ScriptedOps,
        edit: impl FnOnce(&mut goldman::server::services::SyncReport),
    ) -> Run {
        edit(&mut ops.sync.lock().unwrap());
        machine.run(&["sync"])
    }

    #[test]
    fn prints_a_line_per_item_then_what_it_classified() {
        let (machine, ops) = with_ops();

        let run = synced(&machine, &ops, |r| {
            r.items = vec!["First Platypus Bank: +3 ~1 -0".to_owned()];
            r.classified =
                Some("Categorized 3: 3 rule, 0 decision model, 0 need a category".to_owned());
            r.alerts = Some(AlertReport::default());
        });

        assert_eq!(
            ok(&run),
            "First Platypus Bank: +3 ~1 -0\nCategorized 3: 3 rule, 0 decision model, 0 need a category\n"
        );
        assert_eq!(ops.calls(), ["sync None false"]);
    }

    #[test]
    fn the_item_and_refresh_options_are_passed_on() {
        let (machine, ops) = with_ops();
        ops.sync.lock().unwrap().items = vec!["Bank: +0 ~0 -0".to_owned()];

        machine.run(&["sync", "--item", "item-1", "--refresh"]);

        assert_eq!(ops.calls(), ["sync Some(\"item-1\") true"]);
    }

    #[test]
    fn no_linked_items_says_how_to_link() {
        let (machine, _) = with_ops();

        let run = machine.run(&["sync"]);

        assert_eq!(
            ok(&run),
            "No linked Items for the sandbox environment; run goldman link to add one.\n"
        );
    }

    #[test]
    fn a_failed_item_or_refresh_exits_1_after_printing_everything() {
        let (machine, ops) = with_ops();

        let run = synced(&machine, &ops, |r| {
            r.refresh_errors = vec!["Bank: refresh failed: nope".to_owned()];
            r.items =
                vec!["Bank: needs a new login; run goldman link and choose Fix login".to_owned()];
            r.alerts = Some(AlertReport::default());
            r.ok = false;
        });

        assert_eq!(run.code, 1);
        assert_eq!(
            run.stdout,
            "Bank: needs a new login; run goldman link and choose Fix login\n"
        );
        assert_eq!(run.stderr, "error: Bank: refresh failed: nope\n");
    }

    #[test]
    fn a_failure_after_syncing_is_an_error() {
        let (machine, ops) = with_ops();

        let run = synced(&machine, &ops, |r| {
            r.items = vec!["Bank: +1 ~0 -0".to_owned()];
            r.error = Some("classifying failed: no database".to_owned());
            r.ok = false;
        });

        assert_eq!(run.code, 1);
        assert_eq!(run.stdout, "Bank: +1 ~0 -0\n");
        assert_eq!(run.stderr, "error: classifying failed: no database\n");
    }

    #[test]
    fn unsent_alerts_are_warned_about_but_a_mail_outage_exits_1() {
        let (machine, ops) = with_ops();

        let warned = synced(&machine, &ops, |r| {
            r.items = vec!["Bank: +1 ~0 -0".to_owned()];
            r.alerts = Some(AlertReport {
                not_sent: 2,
                not_configured: Some("email.to is not set".to_owned()),
                ..AlertReport::default()
            });
        });
        let failed = synced(&machine, &ops, |r| {
            r.alerts = Some(AlertReport {
                subjects: vec!["Big charge".to_owned()],
                not_sent: 1,
                error: Some("connection refused".to_owned()),
                ..AlertReport::default()
            });
            r.ok = false;
        });

        assert_eq!(warned.code, 0);
        assert_eq!(
            warned.stderr,
            "warning: 2 alerts not sent: email.to is not set\n"
        );
        assert_eq!(failed.code, 1);
        assert_eq!(
            failed.stdout,
            "Bank: +1 ~0 -0\nSent 1 alert:\n  Big charge\n"
        );
        assert_eq!(
            failed.stderr,
            "error: 1 alert not sent: connection refused; the next sync or goldman alerts \
             check retries\n"
        );
    }

    #[test]
    fn a_refused_refresh_is_reported_as_the_server_words_it() {
        let (machine, ops) = with_ops();
        *ops.fail.lock().unwrap() = Some(goldman::Error::Config(
            goldman::server::services::REFRESH_REFUSED.to_owned(),
        ));

        let run = machine.run(&["sync", "--refresh"]);

        assert_eq!(
            failed(&run),
            format!("error: {}\n", goldman::server::services::REFRESH_REFUSED)
        );
    }
}

mod alerts {
    use super::*;

    #[test]
    fn check_with_nothing_due_says_so() {
        let (machine, ops) = with_ops();

        let run = machine.run(&["alerts", "check"]);

        assert_eq!(ok(&run), "No new alerts\n");
        assert_eq!(ops.calls(), ["alerts false"]);
    }

    #[test]
    fn a_dry_run_lists_what_would_be_sent() {
        let (machine, ops) = with_ops();
        *ops.alerts.lock().unwrap() = AlertReport {
            dry_run: true,
            subjects: vec!["One".to_owned(), "Two".to_owned()],
            ..AlertReport::default()
        };

        let run = machine.run(&["alerts", "check", "--dry-run"]);

        assert_eq!(ok(&run), "Would send 2 alerts:\n  One\n  Two\n");
        assert_eq!(ops.calls(), ["alerts true"]);
    }

    #[test]
    fn unconfigured_email_warns_and_exits_1() {
        let (machine, ops) = with_ops();
        *ops.alerts.lock().unwrap() = AlertReport {
            not_sent: 1,
            not_configured: Some("SMTP_PASSWORD is not set".to_owned()),
            ..AlertReport::default()
        };

        let run = machine.run(&["alerts", "check"]);

        assert_eq!(run.code, 1);
        assert_eq!(
            run.stderr,
            "warning: 1 alert not sent: SMTP_PASSWORD is not set\n"
        );
    }

    #[test]
    fn the_sample_names_who_it_went_to() {
        let (machine, _) = with_ops();

        let run = machine.run(&["alerts", "test"]);

        assert_eq!(
            ok(&run),
            "Sent a sample alert to me@example.com, you@example.com\n"
        );
    }

    #[test]
    fn a_failed_sample_exits_1() {
        let (machine, ops) = with_ops();
        *ops.fail.lock().unwrap() = Some(goldman::Error::Config("no SMTP host".to_owned()));

        assert_eq!(
            failed(&machine.run(&["alerts", "test"])),
            "error: no SMTP host\n"
        );
    }

    #[test]
    fn the_test_email_names_who_it_went_to() {
        let (machine, ops) = with_ops();

        let run = machine.run(&["email", "test"]);

        assert_eq!(
            ok(&run),
            "Sent a test email to me@example.com, you@example.com\n"
        );
        assert_eq!(ops.calls(), ["email_test"]);
    }
}

mod reports {
    use super::*;

    #[test]
    fn sends_the_due_report() {
        let (machine, ops) = with_ops();

        let run = machine.run(&["report", "monthly"]);

        assert_eq!(ok(&run), "Sent monthly report for 2026-10\n");
        assert_eq!(ops.calls(), ["report monthly None false"]);
    }

    #[test]
    fn an_already_sent_report_is_skipped() {
        let (machine, ops) = with_ops();
        ops.report.lock().unwrap().outcome = ReportOutcome::AlreadySent;

        let run = machine.run(&["report", "monthly", "--period-of", "2026-10-03"]);

        assert_eq!(
            ok(&run),
            "Monthly report for 2026-10 already sent; skipping\n"
        );
        assert_eq!(ops.calls(), ["report monthly Some(2026-10-03) false"]);
    }

    #[test]
    fn one_being_sent_is_skipped() {
        let (machine, ops) = with_ops();
        ops.report.lock().unwrap().outcome = ReportOutcome::InProgress;

        let run = machine.run(&["report", "monthly"]);

        assert_eq!(
            ok(&run),
            "Monthly report for 2026-10 is already being sent; skipping\n"
        );
    }

    #[test]
    fn force_from_a_pipe_sends_without_asking() {
        let (machine, ops) = with_ops();

        let run = machine.run(&["report", "monthly", "--force"]);

        assert_eq!(ok(&run), "Sent monthly report for 2026-10\n");
        assert_eq!(ops.calls(), ["report monthly None true"]);
    }

    #[test]
    fn force_on_a_terminal_asks_first() {
        let (mut machine, ops) = with_ops();
        machine.interactive = true;

        let declined = machine.run_with_input(&["report", "monthly", "--force"], "n\n");
        let accepted = machine.run_with_input(&["report", "monthly", "--force"], "y\n");

        assert_eq!(declined.code, 1);
        assert_eq!(
            declined.stdout,
            "Send the monthly report for 2026-10 again? [y/N]: "
        );
        assert_eq!(declined.stderr, "Aborted!\n");
        assert_eq!(accepted.code, 0);
        assert!(
            accepted
                .stdout
                .ends_with("Sent monthly report for 2026-10\n")
        );
        assert_eq!(ops.calls(), ["report monthly None true"]);
    }

    #[test]
    fn bad_arguments_fail_before_asking_the_server() {
        let (machine, ops) = with_ops();

        let unknown = machine.run(&["report", "hourly"]);
        let out = machine.run(&["report", "monthly", "--out", "/m/r.html"]);
        let date = machine.run(&["report", "monthly", "--period-of", "soon"]);

        assert_eq!(
            failed(&unknown),
            "error: Unknown report \"hourly\"; choose from daily, weekly, monthly, quarterly, \
             annual\n"
        );
        assert_eq!(failed(&out), "error: --out only works with --dry-run\n");
        assert_eq!(
            failed(&date),
            "error: --period-of needs a date like 2026-11-21, not \"soon\"\n"
        );
        assert!(ops.calls().is_empty());
    }

    #[test]
    fn a_send_failure_exits_1() {
        let (machine, ops) = with_ops();
        *ops.fail.lock().unwrap() = Some(goldman::Error::Config("no mail".to_owned()));

        assert_eq!(
            failed(&machine.run(&["report", "weekly"])),
            "error: no mail\n"
        );
    }
}

mod items {
    use super::*;

    fn bank(error: Option<&str>) -> WebhookItem {
        WebhookItem {
            name: "First Platypus Bank (item-1)".to_owned(),
            error: error.map(str::to_owned),
        }
    }

    #[test]
    fn set_webhook_needs_items_or_all_but_not_both() {
        let (machine, ops) = with_ops();

        let neither = machine.run(&["items", "set-webhook"]);
        let both = machine.run(&["items", "set-webhook", "--all", "--item", "x"]);

        assert_eq!(
            failed(&neither),
            "error: Give --item ID (one or more) or --all\n"
        );
        assert_eq!(both.code, 1);
        assert!(ops.calls().is_empty());
    }

    #[test]
    fn set_webhook_lists_each_item_and_a_total() {
        let (machine, ops) = with_ops();
        ops.webhooks.lock().unwrap().items = vec![bank(None)];

        let run = machine.run(&[
            "items",
            "set-webhook",
            "--item",
            "item-1",
            "--item",
            "item-1",
        ]);

        assert_eq!(
            ok(&run),
            "First Platypus Bank (item-1): webhook set\n\
             Updated webhook for 1 Item to https://relay.example/webhook\n"
        );
        assert_eq!(ops.calls(), ["webhooks Some([\"item-1\", \"item-1\"])"]);
    }

    #[test]
    fn a_failed_item_is_an_error_and_exits_1() {
        let (machine, ops) = with_ops();
        ops.webhooks.lock().unwrap().items = vec![bank(Some("bad token")), bank(None)];

        let run = machine.run(&["items", "set-webhook", "--all"]);

        assert_eq!(run.code, 1);
        assert_eq!(
            run.stderr,
            "error: First Platypus Bank (item-1): bad token\n"
        );
        assert!(
            run.stdout
                .ends_with("Updated webhook for 1 Item to https://relay.example/webhook\n")
        );
        assert_eq!(ops.calls(), ["webhooks None"]);
    }

    #[test]
    fn no_linked_items_says_so() {
        let (machine, _) = with_ops();

        let run = machine.run(&["items", "set-webhook", "--all"]);

        assert_eq!(ok(&run), "No sandbox Items are linked. Run goldman link.\n");
    }

    #[test]
    fn fire_webhook_checks_the_code_then_asks_the_server() {
        let (machine, ops) = with_ops();

        let bad = machine.run(&["items", "fire-webhook", "item-1", "--code", "BOGUS"]);
        let good = machine.run(&["items", "fire-webhook", "item-1"]);

        assert_eq!(
            failed(&bad),
            "error: --code must be one of SYNC_UPDATES_AVAILABLE, DEFAULT_UPDATE\n"
        );
        assert_eq!(
            ok(&good),
            "Plaid fired TRANSACTIONS/SYNC_UPDATES_AVAILABLE for First Platypus Bank (item-1)\n"
        );
        assert_eq!(ops.calls(), ["fire item-1 SYNC_UPDATES_AVAILABLE"]);
    }
}

mod reconcile {
    use super::*;

    #[test]
    fn with_nothing_to_link_it_says_so() {
        let (machine, _) = groceries();

        let run = machine.run(&["reconcile"]);

        assert_eq!(
            ok(&run),
            "Reconciled: 0 purchases linked ($0.00), 0 ambiguous, 0 order shipments without a \
             charge, 0 Amazon-looking charges without an order\n"
        );
    }

    #[test]
    fn a_dry_run_says_nothing_was_written() {
        let (machine, _) = groceries();

        let run = machine.run(&["reconcile", "--dry-run", "--verbose"]);

        assert!(
            ok(&run).ends_with("\nDry run: nothing was written.\n"),
            "{run:?}"
        );
    }

    #[test]
    fn link_and_unlink_by_hand() {
        let (machine, _) = groceries();
        let mut tx = machine.api().db.begin().unwrap();
        tx.upsert_transaction(&txn("t-2", "45.67", day(2026, 11, 11)))
            .unwrap();
        tx.commit().unwrap();

        let linked = machine.run(&["reconcile", "link", "t-1", "t-2"]);
        let unlinked = machine.run(&["reconcile", "unlink", "t-1"]);
        let again = machine.run(&["reconcile", "unlink", "t-1"]);

        assert_eq!(ok(&linked), "Linked t-1 to t-2\n");
        assert_eq!(ok(&unlinked), "Unlinked t-1\n");
        assert_eq!(failed(&again), "error: t-1 has no link\n");
    }

    #[test]
    fn linking_to_a_missing_transaction_fails() {
        let (machine, _) = groceries();

        let run = machine.run(&["reconcile", "link", "t-1", "nope"]);

        assert_eq!(failed(&run), "error: No transaction nope\n");
    }

    #[test]
    fn a_bad_since_is_a_usage_error() {
        let (machine, _) = groceries();

        assert_eq!(machine.run(&["reconcile", "--since", "soon"]).code, 2);
    }
}

mod import {
    use super::*;
    use crate::fakes::amazon::{export_bytes, order};

    fn zip() -> String {
        Machine::root()
            .join("orders.zip")
            .to_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn imports_and_reports_counts() {
        let (machine, _) = groceries();
        machine.fs.put_bytes(
            Machine::root().join("orders.zip"),
            &export_bytes(&[order(&[])], &[]),
        );

        let run = machine.run(&["import", "amazon", &zip(), "--all"]);

        let out = ok(&run);
        assert!(
            out.starts_with(
                "Read 1 rows\nOrder lines: 1 added, 0 updated, 0 unchanged\n\
                 Refunds: 0 added, 0 updated, 0 unchanged\n"
            ),
            "{out}"
        );
        assert!(
            out.contains("waiting for classification\nReconciled: "),
            "{out}"
        );
    }

    #[test]
    fn a_dry_run_reports_but_writes_nothing() {
        let (machine, _) = groceries();
        machine.fs.put_bytes(
            Machine::root().join("orders.zip"),
            &export_bytes(&[order(&[])], &[]),
        );

        let run = machine.run(&["import", "amazon", &zip(), "--dry-run"]);

        let out = ok(&run);
        assert!(
            out.starts_with("Read 1 rows (importing orders from 2026-11-10 on)\n"),
            "{out}"
        );
        assert!(out.ends_with("\nDry run: nothing was written.\n"), "{out}");
    }

    #[test]
    fn a_file_that_is_not_an_export_is_named_and_nothing_is_sent() {
        let (machine, _) = groceries();
        let path = Machine::root().join("orders.zip");
        machine.fs.put_bytes(path.clone(), b"not a zip");

        let run = machine.run(&["import", "amazon", &zip()]);

        assert!(
            failed(&run).starts_with(&format!(
                "error: {} is not a readable zip file: ",
                path.display()
            )),
            "{run:?}"
        );
        assert!(machine.remote.sent().is_empty());
    }

    #[test]
    fn since_and_all_together_are_refused() {
        let (machine, _) = groceries();

        let run = machine.run(&["import", "amazon", &zip(), "--all", "--since", "2026-01-01"]);

        assert_eq!(failed(&run), "error: Give --since or --all, not both\n");
    }

    #[test]
    fn a_missing_file_is_a_clear_error() {
        let (machine, _) = groceries();

        let missing = Machine::root().join("nope.zip");

        let run = machine.run(&["import", "amazon", missing.to_str().unwrap()]);

        assert!(
            failed(&run).starts_with(&format!("error: Cannot read {}: ", missing.display())),
            "{run:?}"
        );
    }
}

mod database {
    use super::*;

    #[test]
    fn migrate_says_each_database_is_up_to_date() {
        let machine = Machine::connected();

        let run = machine.run(&["db", "migrate"]);

        assert_eq!(
            ok(&run),
            "/data/goldman.db is up to date (version 9, production)\n"
        );
    }

    #[test]
    fn backup_names_each_copy_and_passes_the_options_on() {
        let machine = Machine::connected();

        let run = machine.run(&["db", "backup", "--to", "/srv/copies", "--keep", "3"]);

        let copy = std::path::Path::new("/srv/copies").join("goldman-20261121-120000.db");
        assert_eq!(
            ok(&run),
            format!("Backed up /data/goldman.db to {}\n", copy.display())
        );
        assert_eq!(
            *machine.api().maintenance.backups.lock().unwrap(),
            [("20261121-120000".to_owned(), 3)]
        );
    }

    #[test]
    fn keeping_no_copies_is_a_usage_error() {
        let machine = Machine::connected();

        assert_eq!(machine.run(&["db", "backup", "--keep", "0"]).code, 2);
    }
}

#[test]
fn a_manual_classification_is_what_review_sees_next() {
    let (machine, _) = groceries();
    let mut tx = machine.api().db.begin().unwrap();
    tx.insert_classification(&Classification::new(
        "t-1",
        None,
        ClassificationSource::Rule,
        crate::support::t0(),
    ))
    .unwrap();
    tx.commit().unwrap();

    machine.run(&["categorize", "t-1", "Groceries"]);

    assert_eq!(
        machine.run(&["review", "--list"]).stdout,
        "Nothing to review\n"
    );
}
