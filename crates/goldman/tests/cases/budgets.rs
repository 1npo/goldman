//! Budget categories, transaction categories, and budgets.

use crate::backends::backend_cases;
use crate::support::*;
use goldman::Error;
use goldman::domain::budgets::{
    Effective, NewBudget, budget_history, budget_status, current_budgets, end_budget, set_budget,
};
use goldman::domain::categories::{
    DEFAULT_CATEGORIES, add_category, add_transaction_category, archive_category,
    archive_transaction_category, assign_transaction_category,
    budget_categories_by_transaction_category, describe_transaction_category, find_active,
    init_categories, init_transaction_categories, rename_category, rename_transaction_category,
    restore_category, restore_transaction_category,
};
use goldman::domain::{
    Budget, Category, Classification, ClassificationSource, MatchKind, Money, Period, PeriodKind,
    Rule, RuleField, RuleOrigin, TransactionCategory,
};
use goldman::storage::{Database, Tx};
use jiff::civil::{Date, Weekday};

const MONDAY: Weekday = Weekday::Monday;

fn today() -> Date {
    day(2026, 11, 22)
}

fn monthly(cap: &str) -> NewBudget {
    NewBudget {
        kind: PeriodKind::Month,
        cap: Money::parse(cap).unwrap(),
        when: Effective::NextPeriod,
        thresholds: None,
    }
}

fn set(tx: &mut impl Tx, name: &str, new: NewBudget) -> goldman::Result<Budget> {
    set_budget(tx, name, new, today(), MONDAY)
}

fn budget_err(result: goldman::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Budget(m)) => m,
        other => panic!("expected a budget error, got {other:?}"),
    }
}

/// Adds categories with nothing else.
fn categories(tx: &mut impl Tx, names: &[&str]) {
    for name in names {
        add_category(tx, name, true, false).unwrap();
    }
}

fn caps(budgets: &[Budget]) -> Vec<(Date, Option<i64>)> {
    budgets
        .iter()
        .map(|b| (b.effective_from, b.cap.map(|c| c.cents())))
        .collect()
}

backend_cases! {
    // --- Default categories ------------------------------------------------------

    fn init_creates_the_default_set_once(db) {
        let mut tx = db.begin().unwrap();
        let created = init_categories(&mut tx, false).unwrap();
        let names: Vec<_> = created.iter().map(|c| c.name.as_str()).collect();
        let defaults: Vec<_> = DEFAULT_CATEGORIES.iter().map(|d| d.0).collect();
        assert_eq!(names, defaults);
        let not_spend: Vec<_> = created
            .iter()
            .filter(|c| !c.counts_toward_spend)
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(not_spend, ["income", "transfers", "credit-card-payments"]);
        assert!(tx.transaction_categories(true).unwrap().is_empty());
        assert!(init_categories(&mut tx, false).unwrap().is_empty());
    }

    fn init_keeps_an_existing_category_as_it_is(db) {
        let mut tx = db.begin().unwrap();
        add_category(&mut tx, "dining", false, false).unwrap();
        assert_eq!(init_categories(&mut tx, false).unwrap().len(), 13);
        assert!(!tx.category_by_name("dining").unwrap().unwrap().counts_toward_spend);
    }

    fn init_can_give_each_category_a_transaction_category_of_its_name(db) {
        let mut tx = db.begin().unwrap();
        init_categories(&mut tx, true).unwrap();
        for c in tx.categories(false).unwrap() {
            let tc = tx.transaction_category_by_name(&c.name).unwrap().unwrap();
            assert_eq!(tc.budget_category_id, c.id);
        }
    }

    // --- Adding, renaming, archiving categories ----------------------------------

    fn adding_trims_the_name_and_returns_the_stored_category(db) {
        let mut tx = db.begin().unwrap();
        let pets = add_category(&mut tx, "  Pets ", false, false).unwrap();
        assert_eq!((pets.name.as_str(), pets.counts_toward_spend), ("Pets", false));
        assert_eq!(tx.category(pets.id).unwrap(), Some(pets));
        assert!(tx.transaction_categories(true).unwrap().is_empty());
        let err = add_category(&mut tx, "pets", true, false).unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)), "{err:?}");
    }

    fn adding_can_add_a_transaction_category_of_the_same_name(db) {
        let mut tx = db.begin().unwrap();
        let pets = add_category(&mut tx, "Pets", true, true).unwrap();
        let tc = tx.transaction_category_by_name("pets").unwrap().unwrap();
        assert_eq!((tc.name.as_str(), tc.budget_category_id), ("Pets", pets.id));
    }

    fn adding_keeps_an_existing_transaction_category_of_that_name(db) {
        let mut tx = db.begin().unwrap();
        let (home, _) = seed_category(&mut tx, "home");
        tx.insert_transaction_category(&TransactionCategory::new("pets", home.id)).unwrap();
        add_category(&mut tx, "PETS", true, true).unwrap();
        let tc = tx.transaction_category_by_name("pets").unwrap().unwrap();
        assert_eq!(tc.budget_category_id, home.id);
        assert_eq!(tx.transaction_categories(true).unwrap().len(), 2);
    }

    fn renaming_finds_the_category_ignoring_case_and_keeps_its_id(db) {
        let mut tx = db.begin().unwrap();
        let pets = add_category(&mut tx, "Pets", true, false).unwrap();
        let renamed = rename_category(&mut tx, "pets", " Animals ").unwrap();
        assert_eq!((renamed.id, renamed.name.as_str()), (pets.id, "Animals"));
        assert_eq!(budget_err(rename_category(&mut tx, "Nope", "x")), "No category named \"Nope\"");
        categories(&mut tx, &["travel"]);
        let err = rename_category(&mut tx, "Animals", "TRAVEL").unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)), "{err:?}");
    }

    fn archiving_a_category_without_a_budget(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["pets"]);
        let archived = archive_category(&mut tx, "pets", t0(), today(), false, MONDAY).unwrap();
        assert_eq!(archived.archived_at, Some(t0()));
        assert_eq!(tx.category(archived.id).unwrap(), Some(archived));
        assert_eq!(
            budget_err(archive_category(&mut tx, "pets", t0(), today(), false, MONDAY)),
            "Category \"pets\" is already archived"
        );
        assert_eq!(
            budget_err(archive_category(&mut tx, "nope", t0(), today(), false, MONDAY)),
            "No category named \"nope\""
        );
    }

    fn archiving_is_refused_while_a_budget_exists_unless_forced(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries"]);
        set(&mut tx, "groceries", NewBudget { when: Effective::CurrentPeriod, ..monthly("600") })
            .unwrap();
        assert_eq!(
            budget_err(archive_category(&mut tx, "groceries", t0(), today(), false, MONDAY)),
            "Category \"groceries\" has a budget; end it first or use --force"
        );
        archive_category(&mut tx, "groceries", t0(), today(), true, MONDAY).unwrap();
        let c = tx.category_by_name("groceries").unwrap().unwrap();
        assert_eq!(
            caps(&tx.budget_history(c.id).unwrap()),
            [(day(2026, 11, 1), Some(60_000)), (day(2026, 11, 1), None)]
        );
        assert!(c.archived_at.is_some());
    }

    fn forcing_with_a_future_version_ends_the_budget_from_that_version(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries"]);
        set(&mut tx, "groceries", monthly("600")).unwrap();
        archive_category(&mut tx, "groceries", t0(), today(), true, MONDAY).unwrap();
        let c = tx.category_by_name("groceries").unwrap().unwrap();
        assert_eq!(tx.budget_history(c.id).unwrap()[1].effective_from, day(2026, 12, 1));
        assert!(current_budgets(&tx, day(2026, 12, 5)).unwrap().is_empty());
    }

    fn archiving_is_refused_while_the_category_has_transaction_categories(db) {
        let mut tx = db.begin().unwrap();
        let (utilities, _) = seed_category(&mut tx, "utilities");
        categories(&mut tx, &["housing"]);
        tx.insert_transaction_category(&TransactionCategory {
            archived_at: Some(t0()),
            ..TransactionCategory::new("utility-gas", utilities.id)
        })
        .unwrap();
        tx.insert_transaction_category(&TransactionCategory::new("utility-gas2", utilities.id))
            .unwrap();
        assert_eq!(
            budget_err(archive_category(&mut tx, "utilities", t0(), today(), false, MONDAY)),
            "Category \"utilities\" still has transaction categories (utilities, utility-gas2); \
             assign them to another category or archive them first"
        );
        for name in ["utilities", "utility-gas2"] {
            assign_transaction_category(&mut tx, name, "housing").unwrap();
        }
        archive_category(&mut tx, "utilities", t0(), today(), false, MONDAY).unwrap();
    }

    // --- Setting and ending budgets ------------------------------------------------

    fn a_budget_takes_effect_from_the_next_period_by_default(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries"]);
        let b = set(&mut tx, "groceries", monthly("600")).unwrap();
        assert_eq!(
            (b.effective_from, b.cap, b.period_kind, b.thresholds),
            (day(2026, 12, 1), Some(Money::usd(60_000)), PeriodKind::Month, None)
        );
    }

    fn now_uses_the_current_period_and_a_date_is_kept_as_given(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries"]);
        let now = NewBudget { when: Effective::CurrentPeriod, ..monthly("600") };
        assert_eq!(set(&mut tx, "groceries", now).unwrap().effective_from, day(2026, 11, 1));
        let on = NewBudget { when: Effective::On(day(2026, 12, 15)), ..monthly("600") };
        assert_eq!(set(&mut tx, "groceries", on).unwrap().effective_from, day(2026, 12, 15));
    }

    fn thresholds_are_stored(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries"]);
        let b = set(&mut tx, "groceries", NewBudget { thresholds: Some(vec![0.5, 1.0]), ..monthly("600") })
            .unwrap();
        assert_eq!(tx.budget_history(b.category_id).unwrap()[0].thresholds, Some(vec![0.5, 1.0]));
    }

    fn a_weekly_budgets_next_period_follows_the_week_start(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["coffee"]);
        let weekly = NewBudget { kind: PeriodKind::Week, ..monthly("20") };
        let monday = set(&mut tx, "coffee", weekly.clone()).unwrap();
        assert_eq!(monday.effective_from, day(2026, 11, 23));
        let sunday = set_budget(&mut tx, "coffee", weekly, today(), Weekday::Sunday).unwrap();
        assert_eq!(sunday.effective_from, day(2026, 11, 29));
    }

    fn setting_a_budget_is_refused_for_bad_input(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries", "old"]);
        archive_category(&mut tx, "old", t0(), today(), false, MONDAY).unwrap();
        assert_eq!(budget_err(set(&mut tx, "Nope", monthly("1"))), "No category named \"Nope\"");
        assert_eq!(budget_err(set(&mut tx, "old", monthly("1"))), "Category \"old\" is archived");
        assert_eq!(budget_err(set(&mut tx, "groceries", monthly("0"))), "A budget cap must be positive");
        assert_eq!(
            budget_err(Effective::from_flags(Some(today()), true)),
            "Give either an effective date or --now, not both"
        );
        assert_eq!(Effective::from_flags(None, true).unwrap(), Effective::CurrentPeriod);
        assert_eq!(Effective::from_flags(None, false).unwrap(), Effective::NextPeriod);
    }

    fn ending_a_budget_adds_an_end_version(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries", "dining"]);
        set(&mut tx, "groceries", NewBudget {
            kind: PeriodKind::Quarter,
            thresholds: Some(vec![0.5]),
            when: Effective::CurrentPeriod,
            ..monthly("600")
        })
        .unwrap();
        let ended = end_budget(&mut tx, "groceries", None, today(), MONDAY).unwrap();
        assert_eq!(
            (ended.effective_from, ended.cap, ended.period_kind, ended.thresholds.clone()),
            (day(2027, 1, 1), None, PeriodKind::Quarter, Some(vec![0.5]))
        );
        assert_eq!(budget_err(end_budget(&mut tx, "groceries", None, today(), MONDAY)),
                   "Category \"groceries\" has no budget");
        assert_eq!(budget_err(end_budget(&mut tx, "dining", None, today(), MONDAY)),
                   "Category \"dining\" has no budget");
    }

    fn ending_on_a_given_day_keeps_it(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries"]);
        set(&mut tx, "groceries", monthly("600")).unwrap();
        let ended = end_budget(&mut tx, "groceries", Some(day(2027, 1, 1)), today(), MONDAY).unwrap();
        assert_eq!(ended.effective_from, day(2027, 1, 1));
    }

    // --- Reading budgets ---------------------------------------------------------

    fn current_budgets_are_those_in_effect_today_by_name(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries", "dining", "travel", "ended"]);
        set(&mut tx, "groceries", NewBudget { when: Effective::CurrentPeriod, ..monthly("600") }).unwrap();
        set(&mut tx, "groceries", monthly("650")).unwrap();
        set(&mut tx, "dining", NewBudget { when: Effective::CurrentPeriod, ..monthly("200") }).unwrap();
        set(&mut tx, "travel", monthly("100")).unwrap();
        set(&mut tx, "ended", NewBudget { when: Effective::CurrentPeriod, ..monthly("5") }).unwrap();
        end_budget(&mut tx, "ended", Some(day(2026, 11, 15)), today(), MONDAY).unwrap();
        let current: Vec<_> = current_budgets(&tx, today())
            .unwrap()
            .into_iter()
            .map(|(c, b)| (c.name, b.cap.unwrap().cents()))
            .collect();
        assert_eq!(current, [("dining".to_owned(), 20_000), ("groceries".to_owned(), 60_000)]);
    }

    fn history_is_oldest_first(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries"]);
        set(&mut tx, "groceries", monthly("650")).unwrap();
        set(&mut tx, "groceries", NewBudget { when: Effective::CurrentPeriod, ..monthly("600") }).unwrap();
        assert_eq!(
            caps(&budget_history(&tx, "groceries").unwrap()),
            [(day(2026, 11, 1), Some(60_000)), (day(2026, 12, 1), Some(65_000))]
        );
        assert_eq!(budget_err(budget_history(&tx, "nope")), "No category named \"nope\"");
    }

    fn status_uses_the_period_of_the_kind_holding_the_day(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["groceries"]);
        set(&mut tx, "groceries", NewBudget { when: Effective::CurrentPeriod, ..monthly("600") }).unwrap();
        set(&mut tx, "groceries", NewBudget { when: Effective::On(day(2026, 11, 15)), ..monthly("700") })
            .unwrap();
        let nov = budget_status(&tx, PeriodKind::Month, day(2026, 11, 20), MONDAY).unwrap();
        assert_eq!((nov[0].spent, nov[0].remaining), (Money::usd(0), Money::usd(60_000)));
        assert!(nov[0].fraction.abs() < f64::EPSILON);
        let dec = budget_status(&tx, PeriodKind::Month, day(2026, 12, 2), MONDAY).unwrap();
        assert_eq!(dec[0].budget.cap, Some(Money::usd(70_000)));
        assert!(budget_status(&tx, PeriodKind::Week, today(), MONDAY).unwrap().is_empty());
    }

    // --- Transaction categories --------------------------------------------------

    fn init_gives_each_budget_category_a_transaction_category_of_its_name(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["utilities", "housing"]);
        let names: Vec<_> = init_transaction_categories(&mut tx)
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["housing", "utilities"]);
        assert!(init_transaction_categories(&mut tx).unwrap().is_empty());
    }

    fn init_leaves_an_existing_transaction_category_where_it_is(db) {
        let mut tx = db.begin().unwrap();
        let (housing, _) = seed_category(&mut tx, "housing");
        tx.insert_transaction_category(&TransactionCategory::new("utilities", housing.id)).unwrap();
        categories(&mut tx, &["utilities"]);
        assert!(init_transaction_categories(&mut tx).unwrap().is_empty());
        let tc = tx.transaction_category_by_name("utilities").unwrap().unwrap();
        assert_eq!(tc.budget_category_id, housing.id);
    }

    fn adding_a_transaction_category_under_a_budget_category(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["utilities", "old"]);
        let gas = add_transaction_category(&mut tx, " utility-gas ", "Utilities", Some(" Gas bills "))
            .unwrap();
        assert_eq!((gas.name.as_str(), gas.description.as_deref()), ("utility-gas", Some("Gas bills")));
        let parent = tx.category_by_name("utilities").unwrap().unwrap();
        assert_eq!(gas.budget_category_id, parent.id);
        let blank = add_transaction_category(&mut tx, "water", "utilities", Some("  ")).unwrap();
        assert_eq!(blank.description, None);
        assert_eq!(
            budget_err(add_transaction_category(&mut tx, "x", "nope", None)),
            "No budget category named \"nope\""
        );
        archive_category(&mut tx, "old", t0(), today(), false, MONDAY).unwrap();
        assert_eq!(
            budget_err(add_transaction_category(&mut tx, "x", "old", None)),
            "Budget category \"old\" is archived"
        );
        let err = add_transaction_category(&mut tx, "UTILITY-GAS", "utilities", None).unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)), "{err:?}");
    }

    fn renaming_a_transaction_category_keeps_its_id_and_budget_category(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["utilities"]);
        let gas = add_transaction_category(&mut tx, "gas", "utilities", None).unwrap();
        let renamed = rename_transaction_category(&mut tx, "GAS", " utility-gas ").unwrap();
        assert_eq!(renamed, TransactionCategory { name: "utility-gas".to_owned(), ..gas });
        assert_eq!(tx.transaction_category_by_name("gas").unwrap(), None);
        let err = rename_transaction_category(&mut tx, "nope", "x").unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m == "No transaction category named \"nope\""));
        add_transaction_category(&mut tx, "water", "utilities", None).unwrap();
        let err = rename_transaction_category(&mut tx, "water", "UTILITY-GAS").unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)), "{err:?}");
    }

    fn describing_sets_and_clears_the_hint(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["utilities"]);
        add_transaction_category(&mut tx, "gas", "utilities", None).unwrap();
        let described = describe_transaction_category(&mut tx, "gas", Some("  Natural gas  ")).unwrap();
        assert_eq!(described.description.as_deref(), Some("Natural gas"));
        let cleared = describe_transaction_category(&mut tx, "gas", Some(" ")).unwrap();
        assert_eq!(cleared.description, None);
    }

    fn assigning_moves_past_spend_to_the_new_budget_category(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        categories(&mut tx, &["utilities", "housing", "old"]);
        let gas = add_transaction_category(&mut tx, "gas", "utilities", None).unwrap();
        tx.upsert_transaction(&txn("t", "40", day(2026, 11, 10))).unwrap();
        tx.insert_classification(&Classification::new("t", Some(gas.id), ClassificationSource::Manual, t0()))
            .unwrap();
        let november = Period::containing(PeriodKind::Month, today(), MONDAY);
        assert_eq!(tx.spend_by_category(&november).unwrap()[0].name, "utilities");
        assign_transaction_category(&mut tx, "gas", "housing").unwrap();
        let rows = tx.spend_by_category(&november).unwrap();
        assert_eq!((rows[0].name.as_str(), rows[0].spend.cents()), ("housing", 4000));
        assert_eq!(
            budget_err(assign_transaction_category(&mut tx, "gas", "nope")),
            "No budget category named \"nope\""
        );
        archive_category(&mut tx, "old", t0(), today(), false, MONDAY).unwrap();
        assert_eq!(
            budget_err(assign_transaction_category(&mut tx, "gas", "old")),
            "Budget category \"old\" is archived"
        );
        let err = assign_transaction_category(&mut tx, "nope", "housing").unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn archiving_a_transaction_category(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["utilities"]);
        let gas = add_transaction_category(&mut tx, "gas", "utilities", None).unwrap();
        let rule = tx
            .insert_rule(&Rule {
                id: 0,
                priority: 1,
                field: RuleField::Name,
                pattern: "GAS CO".to_owned(),
                match_kind: MatchKind::Contains,
                transaction_category_id: gas.id,
                created_from: RuleOrigin::User,
                min_spend: None,
                max_spend: None,
                enabled: true,
            })
            .unwrap();
        assert_eq!(
            budget_err(archive_transaction_category(&mut tx, "gas", t0())),
            format!("Transaction category \"gas\" is used by rule {}; disable the rule first", rule.id)
        );
        tx.set_rule_enabled(rule.id, false).unwrap();
        let archived = archive_transaction_category(&mut tx, "gas", t0()).unwrap();
        assert_eq!(archived.archived_at, Some(t0()));
        assert!(tx.transaction_categories(false).unwrap().is_empty());
        assert!(tx.transaction_category_by_name("gas").unwrap().is_some());
        assert_eq!(
            budget_err(archive_transaction_category(&mut tx, "gas", t0())),
            "Transaction category \"gas\" is already archived"
        );
        let err = find_active(&tx, "gas").unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m == "No transaction category named \"gas\""));
    }

    fn restoring_a_category_undoes_its_archive_but_not_the_end_of_its_budget(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["pets"]);
        set(&mut tx, "pets", NewBudget { when: Effective::CurrentPeriod, ..monthly("50") }).unwrap();
        assert_eq!(
            budget_err(restore_category(&mut tx, "pets")),
            "Category \"pets\" is not archived"
        );
        archive_category(&mut tx, "pets", t0(), today(), true, MONDAY).unwrap();
        let restored = restore_category(&mut tx, " PETS ").unwrap();
        assert_eq!(restored.archived_at, None);
        assert_eq!(tx.categories(false).unwrap(), [restored]);
        assert!(current_budgets(&tx, today()).unwrap().is_empty());
        assert_eq!(
            budget_err(restore_category(&mut tx, "nope")),
            "No category named \"nope\""
        );
    }

    fn restoring_a_transaction_category_needs_its_budget_category(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["utilities"]);
        add_transaction_category(&mut tx, "gas", "utilities", Some("the gas bill")).unwrap();
        assert_eq!(
            budget_err(restore_transaction_category(&mut tx, "gas")),
            "Transaction category \"gas\" is not archived"
        );
        archive_transaction_category(&mut tx, "gas", t0()).unwrap();
        archive_category(&mut tx, "utilities", t0(), today(), false, MONDAY).unwrap();
        assert_eq!(
            budget_err(restore_transaction_category(&mut tx, "gas")),
            "Transaction category \"gas\" belongs to \"utilities\", which is archived; \
             restore that first, or move it to another category"
        );
        restore_category(&mut tx, "utilities").unwrap();
        assert!(tx.transaction_categories(false).unwrap().is_empty());
        let gas = restore_transaction_category(&mut tx, "Gas").unwrap();
        assert_eq!((gas.archived_at, gas.description.as_deref()), (None, Some("the gas bill")));
        assert_eq!(find_active(&tx, "gas").unwrap(), gas);
        let err = restore_transaction_category(&mut tx, "nope").unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn every_transaction_category_maps_to_its_budget_category(db) {
        let mut tx = db.begin().unwrap();
        categories(&mut tx, &["utilities"]);
        let gas = add_transaction_category(&mut tx, "gas", "utilities", None).unwrap();
        let old = add_transaction_category(&mut tx, "old", "utilities", None).unwrap();
        archive_transaction_category(&mut tx, "old", t0()).unwrap();
        let mut utilities = tx.category_by_name("utilities").unwrap().unwrap();
        utilities.archived_at = Some(t0());
        tx.update_category(&utilities).unwrap();
        let map = budget_categories_by_transaction_category(&tx).unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(map[&gas.id], utilities);
        assert_eq!(map[&old.id], Category { ..utilities.clone() });
    }
}
