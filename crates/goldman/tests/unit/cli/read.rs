//! The read-only commands, from the Python CLI tests (`test_budget_cli.py`,
//! `test_txn_category_cli.py`, `test_classify_cli.py`, `test_alerts_cli.py`,
//! `test_sync_cli.py`, `test_report_cli.py`): what each prints from stored records.
//! The fixed clock says it is 2026-11-21 (a Saturday).

use goldman::domain::alerts::{CHARGE_KIND, THRESHOLD_KIND};
use goldman::domain::{
    Budget, Category, Classification, ClassificationSource, MatchKind, Money, PeriodKind, Rule,
    RuleField, RuleOrigin, SentLogKey,
};
use goldman::storage::{Database, Tx};

use super::Machine;
use crate::support::{day, seed_account, seed_category, t0, txn};

fn budget(category: &Category, kind: PeriodKind, cap: Option<&str>, from: (i16, i8, i8)) -> Budget {
    Budget {
        id: 0,
        category_id: category.id,
        period_kind: kind,
        cap: cap.map(|c| Money::parse(c).unwrap()),
        effective_from: day(from.0, from.1, from.2),
        thresholds: None,
    }
}

/// A machine whose database has Groceries with a $600 monthly budget and $45.67 spent.
fn groceries() -> Machine {
    let machine = Machine::connected();
    let mut tx = machine.api().db.begin().unwrap();
    seed_account(&mut tx);
    let (category, tc) = seed_category(&mut tx, "Groceries");
    tx.insert_budget(&budget(
        &category,
        PeriodKind::Month,
        Some("600"),
        (2026, 11, 1),
    ))
    .unwrap();
    tx.upsert_transaction(&txn("t-1", "45.67", day(2026, 11, 10)))
        .unwrap();
    tx.insert_classification(&Classification::new(
        "t-1",
        Some(tc.id),
        ClassificationSource::Manual,
        t0(),
    ))
    .unwrap();
    tx.commit().unwrap();
    machine
}

mod categories {
    use super::*;

    #[test]
    fn lists_categories_and_hides_archived_ones_unless_all() {
        let machine = Machine::connected();
        let mut tx = machine.api().db.begin().unwrap();
        tx.insert_category(&Category::new("Groceries")).unwrap();
        let mut old = Category::new("Gym");
        old.archived_at = Some(t0());
        old.counts_toward_spend = false;
        tx.insert_category(&old).unwrap();
        tx.commit().unwrap();

        let plain = machine.run(&["budget", "category", "list"]);
        let all = machine.run(&["budget", "category", "list", "--all"]);

        assert_eq!(
            plain.stdout,
            "CATEGORY   COUNTS TOWARD SPEND\nGroceries  yes\n"
        );
        assert_eq!(
            all.stdout,
            "CATEGORY   COUNTS TOWARD SPEND  ARCHIVED\n\
             Groceries  yes                  no\n\
             Gym        no                   yes\n"
        );
    }
}

mod budget_list {
    use super::*;

    #[test]
    fn shows_the_version_in_effect_today() {
        let run = groceries().run(&["budget", "list"]);

        assert_eq!((run.code, run.stderr.as_str()), (0, ""));
        assert_eq!(
            run.stdout,
            "CATEGORY       CAP  PERIOD  EFFECTIVE\nGroceries  $600.00  month   2026-11-01\n"
        );
    }

    #[test]
    fn a_version_that_starts_later_is_not_shown_yet() {
        let machine = Machine::connected();
        let mut tx = machine.api().db.begin().unwrap();
        let (category, _) = seed_category(&mut tx, "Groceries");
        tx.insert_budget(&budget(
            &category,
            PeriodKind::Month,
            Some("600"),
            (2026, 12, 1),
        ))
        .unwrap();
        tx.commit().unwrap();

        let run = machine.run(&["budget", "list"]);

        assert_eq!(run.stdout, "No budgets set\n");
    }

    #[test]
    fn json_lists_caps_in_cents() {
        let run = groceries().run(&["budget", "list", "--json"]);

        assert_eq!(
            run.stdout,
            "[\n  {\n    \"category\": \"Groceries\",\n    \"period\": \"month\",\n    \
             \"cap_cents\": 60000,\n    \"effective_from\": \"2026-11-01\",\n    \
             \"thresholds\": null\n  }\n]\n"
        );
    }

    #[test]
    fn no_budgets_in_json_is_an_empty_list() {
        let run = Machine::connected().run(&["budget", "list", "--json"]);

        assert_eq!(run.stdout, "[]\n");
    }
}

mod budget_history {
    use super::*;

    fn with_versions() -> Machine {
        let machine = Machine::connected();
        let mut tx = machine.api().db.begin().unwrap();
        let (category, _) = seed_category(&mut tx, "Groceries");
        for (kind, cap, from) in [
            (PeriodKind::Month, Some("500"), (2026, 9, 1)),
            (PeriodKind::Month, Some("600"), (2026, 10, 1)),
            (PeriodKind::Month, None, (2026, 12, 1)),
        ] {
            tx.insert_budget(&budget(&category, kind, cap, from))
                .unwrap();
        }
        tx.commit().unwrap();
        machine
    }

    #[test]
    fn lists_versions_oldest_first_and_shows_an_end() {
        let run = with_versions().run(&["budget", "history", "groceries"]);

        assert_eq!(
            run.stdout,
            "EFFECTIVE       CAP  PERIOD\n\
             2026-09-01  $500.00  month\n\
             2026-10-01  $600.00  month\n\
             2026-12-01    ended  month\n"
        );
    }

    #[test]
    fn json_has_null_for_an_ended_cap() {
        let run = with_versions().run(&["budget", "history", "Groceries", "--json"]);

        assert!(run.stdout.contains("\"cap_cents\": null"), "{}", run.stdout);
        assert!(run.stdout.contains("\"category\": \"Groceries\""));
    }

    #[test]
    fn a_category_without_budgets_says_so() {
        let machine = Machine::connected();
        let mut tx = machine.api().db.begin().unwrap();
        seed_category(&mut tx, "Groceries");
        tx.commit().unwrap();

        let run = machine.run(&["budget", "history", " Groceries "]);

        assert_eq!(run.stdout, "Groceries has never had a budget\n");
    }

    #[test]
    fn an_unknown_category_exits_1() {
        let run = Machine::connected().run(&["budget", "history", "Nope"]);

        assert_eq!((run.code, run.stdout.as_str()), (1, ""));
        assert!(run.stderr.starts_with("error: "), "{}", run.stderr);
    }
}

mod budget_status {
    use super::*;

    #[test]
    fn shows_cap_spend_remaining_and_percent_used() {
        let run = groceries().run(&["budget", "status"]);

        assert_eq!((run.code, run.stderr.as_str()), (0, ""));
        assert_eq!(
            run.stdout,
            "CATEGORY       CAP   SPENT  REMAINING  USED\n\
             Groceries  $600.00  $45.67    $554.33    8%\n"
        );
    }

    #[test]
    fn a_date_picks_the_period() {
        let run = groceries().run(&["budget", "status", "--date", "2026-10-15"]);

        assert_eq!(run.stdout, "No monthly budgets in effect for that period\n");
    }

    #[test]
    fn a_period_without_budgets_names_the_period() {
        let run = groceries().run(&["budget", "status", "--period", "week"]);

        assert_eq!(run.stdout, "No weekly budgets in effect for that period\n");
    }

    #[test]
    fn json_has_cents_and_the_fraction() {
        let run = groceries().run(&["budget", "status", "--json"]);

        assert!(
            run.stdout.contains("\"cap_cents\": 60000,"),
            "{}",
            run.stdout
        );
        assert!(run.stdout.contains("\"spent_cents\": 4567,"));
        assert!(run.stdout.contains("\"remaining_cents\": 55433,"));
        assert!(run.stdout.contains("\"fraction\": 0.07611666666666667\n"));
    }

    #[test]
    fn a_bad_date_is_a_usage_error() {
        let run = groceries().run(&["budget", "status", "--date", "soon"]);

        assert_eq!((run.code, run.stdout.as_str()), (2, ""));
    }
}

mod rules {
    use super::*;

    fn with_rule() -> Machine {
        let machine = Machine::connected();
        let mut tx = machine.api().db.begin().unwrap();
        let (_, tc) = seed_category(&mut tx, "Groceries");
        let rule = |priority, pattern: &str, enabled, max: Option<&str>| Rule {
            id: 0,
            priority,
            field: RuleField::Merchant,
            pattern: pattern.to_owned(),
            match_kind: MatchKind::Contains,
            transaction_category_id: tc.id,
            created_from: RuleOrigin::User,
            min_spend: None,
            max_spend: max.map(|m| Money::parse(m).unwrap()),
            enabled,
        };
        tx.insert_rule(&rule(10, "trader", true, Some("200")))
            .unwrap();
        tx.insert_rule(&rule(20, "costco", false, None)).unwrap();
        tx.commit().unwrap();
        machine
    }

    #[test]
    fn list_hides_disabled_rules_unless_all() {
        let machine = with_rule();

        let plain = machine.run(&["rules", "list"]);
        let all = machine.run(&["rules", "list", "--all"]);

        assert_eq!(
            plain.stdout,
            [
                "ID  PRIORITY  FIELD     MATCH     PATTERN  SPEND      CATEGORY   ON",
                " 1        10  merchant  contains  trader   ..$200.00  Groceries  yes",
                "",
            ]
            .join("\n")
        );
        assert_eq!(all.stdout.lines().count(), 3);
        assert!(
            all.stdout
                .lines()
                .nth(2)
                .unwrap()
                .ends_with("Groceries  no")
        );
    }

    #[test]
    fn no_rules_says_so() {
        let run = Machine::connected().run(&["rules", "list"]);

        assert_eq!(run.stdout, "No rules\n");
    }

    #[test]
    fn test_names_the_first_rule_that_matches() {
        let run = with_rule().run(&["rules", "test", "TRADER JOE'S"]);

        assert_eq!(
            run.stdout,
            "Rule 1 matches: merchant contains 'trader' -> Groceries\n"
        );
    }

    #[test]
    fn test_ignores_disabled_rules_and_says_when_nothing_matches() {
        let run = with_rule().run(&["rules", "test", "Costco"]);

        assert_eq!(run.stdout, "No rule matches 'Costco'\n");
    }
}

mod transaction_categories {
    use super::*;

    #[test]
    fn lists_each_with_its_budget_category() {
        let machine = Machine::connected();
        let mut tx = machine.api().db.begin().unwrap();
        let (category, mut tc) = seed_category(&mut tx, "Groceries");
        tc.description = Some("Food at home".to_owned());
        tx.update_transaction_category(&tc).unwrap();
        let mut old = goldman::domain::TransactionCategory::new("Gym", category.id);
        old.archived_at = Some(t0());
        tx.insert_transaction_category(&old).unwrap();
        tx.commit().unwrap();

        let plain = machine.run(&["txn-category", "list"]);
        let all = machine.run(&["txn-category", "list", "--all"]);

        assert_eq!(
            plain.stdout,
            "TRANSACTION CATEGORY  BUDGET CATEGORY  DESCRIPTION\n\
             Groceries             Groceries        Food at home\n"
        );
        assert_eq!(
            all.stdout,
            "TRANSACTION CATEGORY  BUDGET CATEGORY  DESCRIPTION   ARCHIVED\n\
             Groceries             Groceries        Food at home  no\n\
             Gym                   Groceries                      yes\n"
        );
    }

    #[test]
    fn none_says_to_run_budget_init() {
        let run = Machine::connected().run(&["txn-category", "list"]);

        assert_eq!(
            run.stdout,
            "No transaction categories (run goldman budget init)\n"
        );
    }
}

mod transactions {
    use super::*;

    #[test]
    fn lists_newest_first_with_category_and_pending() {
        let machine = groceries();
        let mut tx = machine.api().db.begin().unwrap();
        let mut pending = txn("t-2", "5.00", day(2026, 11, 12));
        pending.pending = true;
        pending.merchant_name = None;
        pending.name = "CORNER SHOP".to_owned();
        tx.upsert_transaction(&pending).unwrap();
        tx.commit().unwrap();

        let run = machine.run(&["transactions"]);

        assert_eq!((run.code, run.stderr.as_str()), (0, ""));
        assert_eq!(
            run.stdout,
            "DATE        ACCOUNT          AMOUNT  DESCRIPTION   CATEGORY   PENDING\n\
             2026-11-12  Plaid Checking   -$5.00  CORNER SHOP              yes\n\
             2026-11-10  Plaid Checking  -$45.67  Trader Joe's  Groceries\n"
        );
    }

    #[test]
    fn since_and_limit_narrow_the_list() {
        let machine = groceries();

        let since = machine.run(&["transactions", "--since", "2026-11-11"]);
        let limited = machine.run(&["transactions", "--limit", "1"]);

        assert_eq!(since.stdout, "No transactions\n");
        assert_eq!(limited.stdout.lines().count(), 2);
    }

    #[test]
    fn an_account_is_found_by_name_ignoring_case_or_by_id() {
        let machine = groceries();

        let by_name = machine.run(&["transactions", "--account", "plaid checking"]);
        let by_id = machine.run(&["transactions", "--account", "acct-1"]);

        assert_eq!(by_name.stdout, by_id.stdout);
        assert_eq!(by_id.stdout.lines().count(), 2);
    }

    #[test]
    fn an_unknown_account_exits_1() {
        let run = groceries().run(&["transactions", "--account", "Nope"]);

        assert_eq!((run.code, run.stdout.as_str()), (1, ""));
        assert_eq!(run.stderr, "error: No account named 'Nope'\n");
    }

    #[test]
    fn a_name_two_accounts_share_asks_for_an_id() {
        let machine = groceries();
        let mut tx = machine.api().db.begin().unwrap();
        tx.upsert_account(&crate::support::account("acct-2", "item-1"))
            .unwrap();
        tx.commit().unwrap();

        let run = machine.run(&["transactions", "--account", "Plaid Checking"]);

        assert_eq!(
            run.stderr,
            "error: 2 accounts are named 'Plaid Checking'; use an id: acct-1, acct-2\n"
        );
    }

    #[test]
    fn no_transactions_says_so_and_a_zero_limit_is_a_usage_error() {
        let machine = Machine::connected();

        assert_eq!(machine.run(&["transactions"]).stdout, "No transactions\n");
        assert_eq!(machine.run(&["transactions", "--limit", "0"]).code, 2);
    }
}

mod review {
    use super::*;

    #[test]
    fn lists_what_has_no_category_oldest_first() {
        let machine = groceries();
        let mut tx = machine.api().db.begin().unwrap();
        tx.upsert_transaction(&txn("t-2", "5.00", day(2026, 11, 12)))
            .unwrap();
        tx.upsert_transaction(&txn("t-3", "7.25", day(2026, 11, 11)))
            .unwrap();
        tx.commit().unwrap();

        let run = machine.run(&["review", "--list"]);

        assert_eq!(
            run.stdout,
            "DATE        ACCOUNT         AMOUNT  DESCRIPTION   ID\n\
             2026-11-11  Plaid Checking  -$7.25  Trader Joe's  t-3\n\
             2026-11-12  Plaid Checking  -$5.00  Trader Joe's  t-2\n"
        );
    }

    #[test]
    fn an_empty_queue_says_so_and_a_list_is_the_default_without_a_terminal() {
        let run = groceries().run(&["review"]);

        assert_eq!((run.code, run.stdout.as_str()), (0, "Nothing to review\n"));
    }
}

mod alerts {
    use super::*;

    #[test]
    fn lists_sent_alerts_with_what_they_were_about() {
        let machine = groceries();
        let mut tx = machine.api().db.begin().unwrap();
        let category = tx.categories(false).unwrap().remove(0);
        let mut key = SentLogKey::new(THRESHOLD_KIND);
        key.period_start = Some(day(2026, 11, 1));
        key.category_id = Some(category.id);
        key.threshold = Some(0.5);
        assert!(tx.claim(&key, t0()).unwrap());
        tx.mark_sent(&key, t0()).unwrap();
        let mut big = SentLogKey::new(CHARGE_KIND);
        big.subject_id = Some("t-1".to_owned());
        assert!(tx.claim(&big, t0()).unwrap());
        tx.commit().unwrap();

        let run = machine.run(&["alerts", "list"]);

        assert_eq!((run.code, run.stderr.as_str()), (0, ""));
        assert_eq!(
            run.stdout,
            [
                "WHEN              STATUS   KIND              CATEGORY   THRESHOLD  PERIOD      TRANSACTION",
                "2026-11-21 12:00  sent     budget_threshold  Groceries  50%        2026-11-01",
                "2026-11-21 12:00  claimed  single_charge                                       Trader Joe's $45.67",
                "",
            ]
            .join("\n")
        );
    }

    #[test]
    fn since_hides_earlier_alerts_and_none_says_so() {
        let machine = Machine::connected();

        assert_eq!(machine.run(&["alerts", "list"]).stdout, "No alerts\n");
        assert_eq!(
            machine
                .run(&["alerts", "list", "--since", "2026-11-22"])
                .stdout,
            "No alerts\n"
        );
    }
}

mod report {
    use super::*;

    #[test]
    fn dry_run_prints_the_html_without_a_trailing_newline() {
        let run = groceries().run(&[
            "report",
            "monthly",
            "--dry-run",
            "--period-of",
            "2026-11-10",
        ]);

        assert_eq!((run.code, run.stderr.as_str()), (0, ""));
        assert!(run.stdout.starts_with("<!DOCTYPE html") || run.stdout.contains("<html"));
        assert!(run.stdout.contains("Groceries"), "{}", run.stdout);
        assert!(!run.stdout.ends_with("\n\n"));
    }

    #[test]
    fn dry_run_out_writes_the_file_and_says_so_on_stderr() {
        let machine = groceries();
        let file = Machine::root().join("report.html");

        let run = machine.run(&[
            "report",
            "monthly",
            "--dry-run",
            "--out",
            file.to_str().unwrap(),
        ]);

        assert_eq!((run.code, run.stdout.as_str()), (0, ""));
        assert_eq!(run.stderr, format!("Wrote {}\n", file.display()));
        assert!(machine.fs.text(&file).unwrap().contains("<html"));
    }

    #[test]
    fn bad_input_exits_1_with_the_python_messages() {
        let machine = groceries();
        let message = |args: &[&str]| machine.run(args).stderr;

        assert_eq!(
            message(&["report", "hourly", "--dry-run"]),
            "error: Unknown report \"hourly\"; choose from daily, weekly, monthly, quarterly, annual\n"
        );
        assert_eq!(
            message(&["report", "monthly", "--out", "x.html"]),
            "error: --out only works with --dry-run\n"
        );
        assert_eq!(
            message(&["report", "monthly", "--dry-run", "--force"]),
            "error: --dry-run and --force cannot be used together\n"
        );
        assert_eq!(
            message(&["report", "monthly", "--dry-run", "--period-of", "soon"]),
            "error: --period-of needs a date like 2026-11-21, not \"soon\"\n"
        );
    }
}

mod recurring {
    use std::sync::Arc;

    use goldman::doctor::Check;
    use goldman::server::schedule::ReportKind;
    use goldman::server::services::{
        LinkResult, Operations, RecurringReport, RecurringView, RedoSource, SyncOutcome,
        WebhookOutcome,
    };
    use jiff::civil::Date;
    use serde_json::Value;

    use super::*;

    /// Answers `recurring` with a canned report; the rest is not asked.
    struct Streams(RecurringReport);

    impl Operations for Streams {
        fn recurring(&self, _inflows: bool, _all: bool) -> goldman::Result<RecurringReport> {
            Ok(self.0.clone())
        }
        fn sync_now(&self, _: bool) -> goldman::Result<SyncOutcome> {
            unimplemented!()
        }
        fn email_test(&self) -> goldman::Result<String> {
            unimplemented!()
        }
        fn send_report(&self, _: ReportKind, _: Option<Date>, _: bool) -> goldman::Result<String> {
            unimplemented!()
        }
        fn check_alerts(&self, _: bool) -> goldman::Result<String> {
            unimplemented!()
        }
        fn alerts_test(&self) -> goldman::Result<String> {
            unimplemented!()
        }
        fn reclassify(&self, _: Option<Date>, _: Option<RedoSource>) -> goldman::Result<String> {
            unimplemented!()
        }
        fn link_token(&self, _: Option<&str>) -> goldman::Result<String> {
            unimplemented!()
        }
        fn link_exchange(&self, _: &str, _: &Value, _: &[String]) -> goldman::Result<LinkResult> {
            unimplemented!()
        }
        fn set_webhooks(&self, _: Option<&[String]>) -> goldman::Result<WebhookOutcome> {
            unimplemented!()
        }
        fn fire_webhook(&self, _: &str, _: &str) -> goldman::Result<String> {
            unimplemented!()
        }
        fn doctor(&self) -> Vec<Check> {
            unimplemented!()
        }
    }

    fn netflix() -> RecurringView {
        RecurringView {
            name: "Netflix".to_owned(),
            account: "Plaid Checking".to_owned(),
            frequency: "MONTHLY".to_owned(),
            average_amount: "15.49".to_owned(),
            monthly_amount: Some("15.49".to_owned()),
            last_amount: "15.49".to_owned(),
            first_date: day(2026, 1, 3),
            last_date: day(2026, 11, 3),
            next_date: Some(day(2026, 12, 3)),
            active: true,
            status: "MATURE".to_owned(),
        }
    }

    fn machine(streams: Vec<RecurringView>, errors: &[&str]) -> Machine {
        Machine::connected_with(Arc::new(Streams(RecurringReport {
            monthly_total: "$15.49".to_owned(),
            streams,
            errors: errors.iter().map(|e| (*e).to_owned()).collect(),
        })))
    }

    #[test]
    fn prints_a_table_and_the_monthly_total() {
        let run = machine(vec![netflix()], &[]).run(&["recurring"]);

        assert_eq!((run.code, run.stderr.as_str()), (0, ""));
        assert_eq!(
            run.stdout,
            [
                "NAME     ACCOUNT         EVERY    AMOUNT  PER MONTH  LAST        NEXT",
                "Netflix  Plaid Checking  monthly  $15.49     $15.49  2026-11-03  2026-12-03",
                "",
                "1 charges, about $15.49 a month",
                "",
            ]
            .join("\n")
        );
    }

    #[test]
    fn json_keeps_amounts_as_decimal_text() {
        let run = machine(vec![netflix()], &[]).run(&["recurring", "--json"]);

        assert!(
            run.stdout.contains("\"average_amount\": \"15.49\","),
            "{}",
            run.stdout
        );
        assert!(run.stdout.contains("\"next_date\": \"2026-12-03\","));
        assert!(run.stdout.contains("\"active\": true,"));
    }

    #[test]
    fn nothing_found_says_charges_or_deposits() {
        let machine = machine(Vec::new(), &[]);

        assert_eq!(machine.run(&["recurring"]).stdout, "No repeating charges\n");
        assert_eq!(
            machine.run(&["recurring", "--inflows"]).stdout,
            "No repeating deposits\n"
        );
    }

    #[test]
    fn an_item_plaid_could_not_answer_is_reported_and_fails_the_run() {
        let run =
            machine(vec![netflix()], &["First Platypus Bank: Plaid down"]).run(&["recurring"]);

        assert_eq!(run.code, 1);
        assert_eq!(run.stderr, "error: First Platypus Bank: Plaid down\n");
        assert!(run.stdout.contains("Netflix"));
    }
}
