//! The data behind the periodic reports.

use crate::backends::{backend_cases, unit_only};
use crate::support::*;
use goldman::domain::reports::{REPORT_KINDS, ReportData, build_report, due_report};
use goldman::domain::{
    Budget, Category, Classification, ClassificationSource, ItemStatus, LinkMethod, Money, Period,
    PeriodKind, TransactionCategory, TransactionLink,
};
use goldman::storage::{Database, Tx};
use jiff::civil::Weekday;

const MONDAY: Weekday = Weekday::Monday;

fn nov() -> Period {
    Period::containing(PeriodKind::Month, day(2026, 11, 10), MONDAY)
}

fn classify(tx: &mut impl Tx, id: &str, tc: &TransactionCategory) {
    tx.insert_classification(&Classification::new(
        id,
        Some(tc.id),
        ClassificationSource::Manual,
        t0(),
    ))
    .unwrap();
}

fn monthly_budget(tx: &mut impl Tx, category: &Category, cents: i64) {
    tx.insert_budget(&Budget {
        id: 0,
        category_id: category.id,
        period_kind: PeriodKind::Month,
        cap: Some(Money::usd(cents)),
        effective_from: day(2026, 1, 1),
        thresholds: None,
    })
    .unwrap();
}

fn not_counting(tx: &mut impl Tx, name: &str) -> TransactionCategory {
    let c = tx
        .insert_category(&Category {
            counts_toward_spend: false,
            ..Category::new(name)
        })
        .unwrap();
    tx.insert_transaction_category(&TransactionCategory::new(name, c.id))
        .unwrap()
}

/// November: $60 groceries (2 transactions), $25 dining, $500 income, a $200
/// transfer out, one unclassified $5 charge; October: $50 groceries. Groceries has a
/// $400 monthly budget, dining $100.
fn seed(db: &impl Database) {
    let mut tx = db.begin().unwrap();
    seed_account(&mut tx);
    let (groceries, groceries_tc) = seed_category(&mut tx, "groceries");
    let (dining, dining_tc) = seed_category(&mut tx, "dining");
    let transfers_tc = not_counting(&mut tx, "transfers");
    let income_tc = not_counting(&mut tx, "income");
    seed_category(&mut tx, "travel");
    let rows = [
        (
            "g1",
            "40.00",
            day(2026, 11, 3),
            "Trader Joe's",
            Some(&groceries_tc),
        ),
        (
            "g2",
            "20.00",
            day(2026, 11, 9),
            "Trader Joe's",
            Some(&groceries_tc),
        ),
        (
            "d1",
            "25.00",
            day(2026, 11, 5),
            "Blue Bottle",
            Some(&dining_tc),
        ),
        (
            "t1",
            "200.00",
            day(2026, 11, 6),
            "Savings",
            Some(&transfers_tc),
        ),
        ("u1", "5.00", day(2026, 11, 7), "Mystery", None),
        (
            "o1",
            "50.00",
            day(2026, 10, 15),
            "Trader Joe's",
            Some(&groceries_tc),
        ),
        (
            "pay",
            "-500.00",
            day(2026, 11, 1),
            "Employer",
            Some(&income_tc),
        ),
    ];
    for (id, spend, on, merchant, tc) in rows {
        let mut t = txn(id, spend, on);
        t.merchant_name = Some(merchant.to_owned());
        tx.upsert_transaction(&t).unwrap();
        if let Some(tc) = tc {
            classify(&mut tx, id, tc);
        }
    }
    monthly_budget(&mut tx, &groceries, 40000);
    monthly_budget(&mut tx, &dining, 10000);
    tx.commit().unwrap();
}

fn report(db: &impl Database, period: Period) -> ReportData {
    build_report(&db.begin().unwrap(), period).unwrap()
}

// --- Which period is due ----------------------------------------------------------

unit_only! {
#[test]
fn the_due_report_is_the_period_just_ended() {
    let due = |kind, today| due_report(kind, today, MONDAY);
    let yesterday = due(PeriodKind::Day, day(2026, 11, 22));
    assert_eq!(
        (yesterday.start(), yesterday.end()),
        (day(2026, 11, 21), day(2026, 11, 22))
    );
    let week = due(PeriodKind::Week, day(2026, 11, 22));
    assert_eq!(
        (week.start(), week.end()),
        (day(2026, 11, 9), day(2026, 11, 16))
    );
    assert_eq!(due(PeriodKind::Month, day(2026, 1, 1)).label(), "2025-12");
    assert_eq!(due(PeriodKind::Quarter, day(2026, 1, 1)).label(), "2025-Q4");
    assert_eq!(due(PeriodKind::Year, day(2026, 1, 1)).label(), "2025");
}

#[test]
fn a_sunday_week_start_shifts_the_due_week() {
    let week = due_report(PeriodKind::Week, day(2026, 11, 22), Weekday::Sunday);
    assert_eq!(week.start(), day(2026, 11, 15));
}

#[test]
fn report_kinds_are_named_as_typed() {
    let names: Vec<_> = REPORT_KINDS.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, ["daily", "weekly", "monthly", "quarterly", "annual"]);
}
}

// --- Building one ----------------------------------------------------------------

backend_cases! {
    fn totals_leave_out_transfers(db) {
        seed(&db);
        let r = report(&db, nov());
        assert_eq!(r.money_in, Money::usd(50000));
        assert_eq!(r.money_out, Money::usd(9000));
        assert_eq!(r.spend, Money::usd(9000));
        assert_eq!(r.name, "monthly");
        assert_eq!(r.title(), "Goldman monthly report: 2026-11");
    }

    fn a_linked_charge_counts_once_through_its_detail(db) {
        seed(&db);
        let mut tx = db.begin().unwrap();
        tx.upsert_transaction(&txn("line", "40.00", day(2026, 11, 3))).unwrap();
        tx.add_link(&TransactionLink {
            detail_id: "line".to_owned(),
            settlement_id: "g1".to_owned(),
            method: LinkMethod::Auto,
            created_at: t0(),
            confidence: None,
        })
        .unwrap();
        tx.commit().unwrap();
        let r = report(&db, nov());
        assert_eq!(r.spend, Money::usd(9000));
        assert_eq!(r.money_out, Money::usd(9000));
    }

    fn spend_compares_with_the_previous_period(db) {
        seed(&db);
        let r = report(&db, nov());
        assert_eq!(r.previous_spend, Money::usd(5000));
        assert_eq!(r.spend_change(), Money::usd(4000));
    }

    fn transaction_categories_roll_up_into_one_category_line(db) {
        seed(&db);
        let mut tx = db.begin().unwrap();
        let groceries = tx.category_by_name("groceries").unwrap().unwrap();
        let produce = tx
            .insert_transaction_category(&TransactionCategory::new("produce", groceries.id))
            .unwrap();
        tx.upsert_transaction(&txn("p1", "10.00", day(2026, 11, 8))).unwrap();
        classify(&mut tx, "p1", &produce);
        tx.commit().unwrap();
        let r = report(&db, nov());
        let lines: Vec<_> = r.categories.iter().filter(|c| c.name == "groceries").collect();
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].spend, lines[0].count), (Money::usd(7000), 3));
        assert!(r.categories.iter().all(|c| c.name != "produce"));
    }

    fn categories_carry_budgets_largest_first(db) {
        seed(&db);
        let r = report(&db, nov());
        let names: Vec<_> = r.categories.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["groceries", "dining", "unclassified"]);
        let budget = r.categories[0].budget.as_ref().unwrap();
        assert_eq!(
            (budget.cap, budget.spent, budget.remaining),
            (Money::usd(40000), Money::usd(6000), Money::usd(34000))
        );
        assert!((budget.fraction - 0.15).abs() < 1e-12);
        assert!(r.categories[2].budget.is_none());
        assert_eq!(r.budget_period, Some(nov()));
    }

    fn a_budgeted_category_without_spend_still_shows(db) {
        seed(&db);
        let mut tx = db.begin().unwrap();
        let travel = tx.category_by_name("travel").unwrap().unwrap();
        monthly_budget(&mut tx, &travel, 9000);
        tx.commit().unwrap();
        let r = report(&db, nov());
        let last = r.categories.last().unwrap();
        assert_eq!((last.name.as_str(), last.spend, last.count), ("travel", Money::usd(0), 0));
        assert_eq!(last.budget.as_ref().unwrap().cap, Money::usd(9000));
    }

    fn merchants_sum_by_merchant(db) {
        seed(&db);
        let r = report(&db, nov());
        let names: Vec<_> = r.merchants.iter().map(|m| (m.name.as_str(), m.spend.cents(), m.count)).collect();
        assert_eq!(
            names,
            [("Trader Joe's", 6000, 2), ("Blue Bottle", 2500, 1), ("Mystery", 500, 1)]
        );
    }

    fn only_the_top_five_merchants_and_transactions_show(db) {
        seed(&db);
        let mut tx = db.begin().unwrap();
        for (i, spend) in ["1", "2", "3", "4", "5", "6"].iter().enumerate() {
            let mut t = txn(&format!("x{i}"), spend, day(2026, 11, 12));
            t.merchant_name = Some(format!("Shop {i}"));
            tx.upsert_transaction(&t).unwrap();
        }
        tx.commit().unwrap();
        let r = report(&db, nov());
        assert_eq!(r.merchants.len(), 5);
        assert_eq!(r.largest.len(), 5);
        // Mystery and Shop 4 tie at $5; the name decides, ignoring case.
        let names: Vec<_> = r.merchants.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Trader Joe's", "Blue Bottle", "Shop 5", "Mystery", "Shop 4"]);
    }

    fn the_largest_transactions_leave_out_transfers_and_income(db) {
        seed(&db);
        let r = report(&db, nov());
        let spends: Vec<_> = r.largest.iter().map(|t| t.spend.cents()).collect();
        assert_eq!(spends, [4000, 2500, 2000, 500]);
        let first = &r.largest[0];
        assert_eq!(
            (first.date, first.name.as_str(), first.account.as_str(), first.category.as_str()),
            (day(2026, 11, 3), "Trader Joe's", "Plaid Checking", "groceries")
        );
        assert_eq!(r.largest[3].category, "unclassified");
    }

    fn the_review_count_counts_unclassified(db) {
        seed(&db);
        assert_eq!(report(&db, nov()).review_count, 1);
    }

    fn attention_lists_items_that_need_the_user(db) {
        seed(&db);
        let mut tx = db.begin().unwrap();
        tx.upsert_item(&goldman::domain::Item {
            institution_name: Some("Bank Two".to_owned()),
            status: ItemStatus::LoginRequired,
            ..item("item-2")
        })
        .unwrap();
        tx.upsert_item(&goldman::domain::Item {
            institution_name: None,
            status: ItemStatus::PendingDisconnect,
            ..item("item-3")
        })
        .unwrap();
        tx.upsert_item(&goldman::domain::Item {
            status: ItemStatus::Removed,
            ..item("item-4")
        })
        .unwrap();
        tx.commit().unwrap();
        assert_eq!(
            report(&db, nov()).attention,
            ["Bank Two: login_required", "item-3: pending_disconnect"]
        );
    }

    fn a_daily_report_shows_month_to_date_budgets(db) {
        seed(&db);
        let r = report(&db, Period::containing(PeriodKind::Day, day(2026, 11, 9), MONDAY));
        assert_eq!(r.budget_period, Some(nov()));
        let groceries = r.categories.iter().find(|c| c.name == "groceries").unwrap();
        assert_eq!(groceries.spend, Money::usd(2000));
        assert_eq!(groceries.budget.as_ref().unwrap().spent, Money::usd(6000));
        assert_eq!(r.name, "daily");
    }

    fn a_quarterly_report_sums_monthly_caps(db) {
        seed(&db);
        let quarter = Period::containing(PeriodKind::Quarter, day(2026, 11, 10), MONDAY);
        let r = report(&db, quarter);
        let groceries = r.categories.iter().find(|c| c.name == "groceries").unwrap();
        let budget = groceries.budget.as_ref().unwrap();
        assert_eq!((budget.cap, budget.spent), (Money::usd(120_000), Money::usd(11000)));
        assert_eq!(r.budget_period, Some(quarter));
    }

    fn an_empty_period_reports_zeroes(db) {
        seed(&db);
        let r = report(&db, Period::containing(PeriodKind::Month, day(2025, 1, 1), MONDAY));
        assert_eq!(r.spend, Money::usd(0));
        assert_eq!((r.money_in, r.money_out), (Money::usd(0), Money::usd(0)));
        assert!(r.merchants.is_empty() && r.largest.is_empty());
        assert_eq!(r.budget_period, None);
        assert!(r.categories.is_empty());
    }
}
