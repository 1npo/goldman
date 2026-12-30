//! Budget-threshold and large-charge alerts.

// Thresholds are configured values used as keys, so they compare exactly.
#![allow(clippy::float_cmp)]

use std::collections::BTreeMap;

use crate::backends::{backend_cases, unit_only};
use crate::support::*;
use goldman::domain::alerts::{
    Alert, AlertSettings, CHARGE_KIND, ChargeAlert, RECENT_DAYS, THRESHOLD_KIND, ThresholdAlert,
    crossed_thresholds, evaluate_alerts, is_large_charge, limit_for, recent_periods, send_alerts,
    unsent,
};
use goldman::domain::notify::{CLAIM_TTL, Notification};
use goldman::domain::{
    Budget, Category, Classification, ClassificationSource, Currency, FixedClock, LinkMethod,
    Money, Period, PeriodKind, SentLogKey, Transaction, TransactionCategory, TransactionLink,
};
use goldman::storage::{Database, Tx};
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, ToSpan};

const THRESHOLDS: [f64; 3] = [0.5, 0.8, 1.0];

fn today() -> Date {
    day(2026, 11, 22)
}

fn nov() -> Period {
    Period::containing(PeriodKind::Month, today(), Weekday::Monday)
}

fn usd(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn limit() -> Money {
    Money::usd(25000)
}

// --- Pure rules ------------------------------------------------------------------

unit_only! {
#[test]
fn crossed_thresholds_are_those_reached_lowest_first() {
    let cases: [(&str, &[f64]); 8] = [
        ("0", &[]),
        ("299.99", &[]),
        ("300", &[0.5]),
        ("479.99", &[0.5]),
        ("480", &[0.5, 0.8]),
        ("600", &[0.5, 0.8, 1.0]),
        ("900", &[0.5, 0.8, 1.0]),
        ("-50", &[]),
    ];
    for (spent, expected) in cases {
        assert_eq!(
            crossed_thresholds(usd(spent), usd("600"), &THRESHOLDS),
            expected,
            "{spent}"
        );
    }
}

#[test]
fn crossed_thresholds_are_sorted_and_deduped() {
    assert_eq!(
        crossed_thresholds(usd("600"), usd("600"), &[1.0, 0.5, 0.5]),
        [0.5, 1.0]
    );
}

#[test]
fn crossed_thresholds_compare_as_exact_decimals() {
    assert_eq!(crossed_thresholds(usd("70"), usd("100"), &[0.7]), [0.7]);
    // In floating point 0.07 * 10000.0 is 700.0000000000001 and 1.1 * 100.0 is
    // 110.00000000000001, just over the spend.
    assert_eq!(crossed_thresholds(usd("7"), usd("100"), &[0.07]), [0.07]);
    assert_eq!(crossed_thresholds(usd("1.10"), usd("1"), &[1.1]), [1.1]);
    assert_eq!(crossed_thresholds(usd("1.15"), usd("1"), &[1.15]), [1.15]);
    assert!(crossed_thresholds(usd("1.14"), usd("1"), &[1.15]).is_empty());
}

#[test]
fn a_large_charge_is_strictly_over_the_limit() {
    assert!(is_large_charge(&txn("t", "250.01", today()), None, limit()));
    assert!(!is_large_charge(
        &txn("t", "250.00", today()),
        None,
        limit()
    ));
}

#[test]
fn refunds_other_currencies_and_removed_charges_are_never_large() {
    assert!(!is_large_charge(&txn("t", "-900", today()), None, limit()));
    let mut euro = txn("t", "900", today());
    euro.amount = Money::new(-90000, Currency::new("EUR").unwrap());
    assert!(!is_large_charge(&euro, None, limit()));
    let mut removed = txn("t", "900", today());
    removed.removed_at = Some(t0());
    assert!(!is_large_charge(&removed, None, limit()));
}

#[test]
fn a_charge_in_a_category_that_does_not_count_is_never_large() {
    let transfers = Category {
        counts_toward_spend: false,
        ..Category::new("transfers")
    };
    assert!(!is_large_charge(
        &txn("t", "900", today()),
        Some(&transfers),
        limit()
    ));
    let dining = Category::new("dining");
    assert!(is_large_charge(
        &txn("t", "900", today()),
        Some(&dining),
        limit()
    ));
}

#[test]
fn limit_for_matches_the_category_name_ignoring_case() {
    let limits = BTreeMap::from([("eating out".to_owned(), Money::usd(5000))]);
    assert_eq!(
        limit_for(Some(&Category::new("Eating OUT")), limit(), &limits),
        Money::usd(5000)
    );
    assert_eq!(
        limit_for(Some(&Category::new("Rent")), limit(), &limits),
        limit()
    );
    assert_eq!(limit_for(None, limit(), &limits), limit());
}

#[test]
fn recent_periods_overlap_the_last_week_and_today() {
    let labels = |kind, today| -> Vec<String> {
        recent_periods(kind, today, Weekday::Monday)
            .iter()
            .map(Period::label)
            .collect()
    };
    assert_eq!(
        labels(PeriodKind::Month, day(2026, 12, 3)),
        ["2026-11", "2026-12"]
    );
    assert_eq!(labels(PeriodKind::Month, today()), ["2026-11"]);
    let days = recent_periods(PeriodKind::Day, today(), Weekday::Monday);
    assert_eq!(days.len(), RECENT_DAYS as usize + 1);
    assert_eq!(days.last().unwrap().start(), today());
    assert_eq!(days[0].start(), day(2026, 11, 15));
}

#[test]
fn a_threshold_alert_reports_remaining_and_fraction() {
    let budget = Budget {
        id: 1,
        category_id: 1,
        period_kind: PeriodKind::Month,
        cap: Some(usd("600")),
        effective_from: day(2026, 1, 1),
        thresholds: None,
    };
    let alert = ThresholdAlert {
        category: Category {
            id: 1,
            ..Category::new("groceries")
        },
        budget,
        period: nov(),
        spent: usd("650"),
        crossed: vec![0.5, 0.8, 1.0],
        transaction: None,
    };
    assert_eq!(alert.remaining(), usd("-50"));
    assert_eq!(alert.threshold(), 1.0);
    let half = ThresholdAlert {
        spent: usd("300"),
        ..alert
    };
    assert!((half.fraction() - 0.5).abs() < f64::EPSILON);
}
}

// --- Evaluation ------------------------------------------------------------------

/// Groceries (a $600 monthly budget, with `produce` under it), dining, and transfers.
struct World {
    groceries: Category,
    groceries_tc: TransactionCategory,
    dining: Category,
    dining_tc: TransactionCategory,
    transfers_tc: TransactionCategory,
    produce: TransactionCategory,
}

fn world(db: &impl Database) -> World {
    let mut tx = db.begin().unwrap();
    seed_account(&mut tx);
    let (groceries, groceries_tc) = seed_category(&mut tx, "groceries");
    let (dining, dining_tc) = seed_category(&mut tx, "dining");
    let transfers = tx
        .insert_category(&Category {
            counts_toward_spend: false,
            ..Category::new("transfers")
        })
        .unwrap();
    let transfers_tc = tx
        .insert_transaction_category(&TransactionCategory::new("transfers", transfers.id))
        .unwrap();
    let produce = tx
        .insert_transaction_category(&TransactionCategory::new("produce", groceries.id))
        .unwrap();
    tx.commit().unwrap();
    let w = World {
        groceries,
        groceries_tc,
        dining,
        dining_tc,
        transfers_tc,
        produce,
    };
    w.budget(db, "600", day(2026, 1, 1), None);
    w
}

impl World {
    fn budget(&self, db: &impl Database, cap: &str, from: Date, thresholds: Option<Vec<f64>>) {
        let mut tx = db.begin().unwrap();
        tx.insert_budget(&Budget {
            id: 0,
            category_id: self.groceries.id,
            period_kind: PeriodKind::Month,
            cap: Some(usd(cap)),
            effective_from: from,
            thresholds,
        })
        .unwrap();
        tx.commit().unwrap();
    }
}

/// Stores a charge of `amount` on Nov 20 (changed by `change`), classified as `tc`.
fn spend_with(
    db: &impl Database,
    id: &str,
    amount: &str,
    tc: Option<&TransactionCategory>,
    change: impl FnOnce(&mut Transaction),
) {
    let mut t = txn(id, amount, day(2026, 11, 20));
    change(&mut t);
    let mut tx = db.begin().unwrap();
    tx.upsert_transaction(&t).unwrap();
    if let Some(tc) = tc {
        classify(&mut tx, id, tc, ClassificationSource::Rule);
    }
    tx.commit().unwrap();
}

fn spend(db: &impl Database, id: &str, amount: &str, tc: Option<&TransactionCategory>) {
    spend_with(db, id, amount, tc, |_| {});
}

fn spend_on(
    db: &impl Database,
    id: &str,
    amount: &str,
    tc: Option<&TransactionCategory>,
    on: Date,
) {
    spend_with(db, id, amount, tc, |t| t.date = on);
}

fn classify(tx: &mut impl Tx, id: &str, tc: &TransactionCategory, source: ClassificationSource) {
    tx.insert_classification(&Classification::new(id, Some(tc.id), source, t0()))
        .unwrap();
}

fn reclassify(db: &impl Database, id: &str, tc: &TransactionCategory) {
    let mut tx = db.begin().unwrap();
    classify(&mut tx, id, tc, ClassificationSource::Manual);
    tx.commit().unwrap();
}

fn remove(db: &impl Database, id: &str) {
    let mut tx = db.begin().unwrap();
    tx.mark_removed(id, t0()).unwrap();
    tx.commit().unwrap();
}

fn link(db: &impl Database, detail: &str, settlement: &str) {
    let mut tx = db.begin().unwrap();
    tx.add_link(&TransactionLink {
        detail_id: detail.to_owned(),
        settlement_id: settlement.to_owned(),
        method: LinkMethod::Auto,
        created_at: t0(),
        confidence: None,
    })
    .unwrap();
    tx.commit().unwrap();
}

fn settings() -> AlertSettings {
    AlertSettings {
        thresholds: THRESHOLDS.to_vec(),
        single_charge_over: limit(),
        category_limits: BTreeMap::new(),
        week_start: Weekday::Monday,
    }
}

fn with_limit(name: &str, cents: i64) -> AlertSettings {
    AlertSettings {
        category_limits: BTreeMap::from([(name.to_owned(), Money::usd(cents))]),
        ..settings()
    }
}

fn evaluate(db: &impl Database) -> Vec<Alert> {
    evaluate_alerts(db, today(), &settings()).unwrap()
}

fn thresholds_on(db: &impl Database, on: Date) -> Vec<ThresholdAlert> {
    evaluate_alerts(db, on, &settings())
        .unwrap()
        .into_iter()
        .filter_map(|a| match a {
            Alert::Threshold(t) => Some(t),
            Alert::Charge(_) => None,
        })
        .collect()
}

fn thresholds(db: &impl Database) -> Vec<ThresholdAlert> {
    thresholds_on(db, today())
}

fn charges_with(db: &impl Database, settings: &AlertSettings) -> Vec<ChargeAlert> {
    evaluate_alerts(db, today(), settings)
        .unwrap()
        .into_iter()
        .filter_map(|a| match a {
            Alert::Charge(c) => Some(c),
            Alert::Threshold(_) => None,
        })
        .collect()
}

fn charges(db: &impl Database) -> Vec<ChargeAlert> {
    charges_with(db, &settings())
}

fn charge_ids(alerts: &[ChargeAlert]) -> Vec<&str> {
    alerts
        .iter()
        .map(|a| a.transaction.transaction_id.as_str())
        .collect()
}

fn one<T: std::fmt::Debug>(mut items: Vec<T>) -> T {
    assert_eq!(items.len(), 1, "{items:?}");
    items.remove(0)
}

fn mark_sent(db: &impl Database, alerts: &[Alert]) {
    let mut tx = db.begin().unwrap();
    for alert in alerts {
        for key in std::iter::once(alert.key()).chain(alert.covers()) {
            tx.claim(&key, t0()).unwrap();
            tx.mark_sent(&key, t0()).unwrap();
        }
    }
    tx.commit().unwrap();
}

/// Threshold alerts whose key isn't in the sent log.
fn pending_thresholds(db: &impl Database) -> Vec<ThresholdAlert> {
    let alerts = thresholds(db);
    let tx = db.begin().unwrap();
    alerts
        .into_iter()
        .filter(|a| tx.sent_log_entry(&a.key()).unwrap().is_none())
        .collect()
}

fn render(alert: &Alert) -> Notification {
    let key = alert.key();
    Notification {
        subject: key.kind.clone(),
        text: "text".to_owned(),
        html: "html".to_owned(),
        covers: alert.covers(),
        key,
    }
}

fn clock() -> FixedClock {
    FixedClock::new(t0(), TimeZone::UTC)
}

backend_cases! {
    // --- Thresholds --------------------------------------------------------------

    fn the_key_names_the_highest_threshold_and_covers_the_rest(db) {
        let w = world(&db);
        spend(&db, "g1", "500", Some(&w.groceries_tc));
        let alert = one(thresholds(&db));
        let key = |t| SentLogKey {
            period_start: Some(nov().start()),
            category_id: Some(w.groceries.id),
            threshold: Some(t),
            ..SentLogKey::new(THRESHOLD_KIND)
        };
        assert_eq!(alert.key(), key(0.8));
        assert_eq!(alert.covers(), [key(0.5)]);
    }

    fn spend_under_every_threshold_gives_no_alert(db) {
        let w = world(&db);
        spend(&db, "g1", "100", Some(&w.groceries_tc));
        assert!(thresholds(&db).is_empty());
    }

    fn exactly_at_a_threshold_alerts(db) {
        let w = world(&db);
        spend(&db, "g1", "300", Some(&w.groceries_tc));
        let alert = one(thresholds(&db));
        assert_eq!((alert.threshold(), alert.crossed.as_slice()), (0.5, &[0.5][..]));
        assert!((alert.fraction() - 0.5).abs() < f64::EPSILON);
    }

    fn crossing_two_at_once_names_the_highest(db) {
        let w = world(&db);
        spend(&db, "g1", "100", Some(&w.groceries_tc));
        spend(&db, "g2", "400", Some(&w.groceries_tc));
        let alert = one(thresholds(&db));
        assert_eq!(alert.crossed, [0.5, 0.8]);
        assert_eq!(alert.threshold(), 0.8);
    }

    fn transaction_categories_under_one_budget_alert_once_together(db) {
        let w = world(&db);
        spend(&db, "g1", "200", Some(&w.groceries_tc));
        spend(&db, "g2", "150", Some(&w.produce));
        let alert = one(thresholds(&db));
        assert_eq!(alert.category, w.groceries);
        assert_eq!(alert.spent, usd("350"));
        assert_eq!(alert.threshold(), 0.5);
    }

    fn pending_spend_counts(db) {
        let w = world(&db);
        spend_with(&db, "p1", "320", Some(&w.groceries_tc), |t| t.pending = true);
        assert_eq!(one(thresholds(&db)).threshold(), 0.5);
    }

    fn the_trigger_is_the_newest_charge_in_the_category(db) {
        let w = world(&db);
        spend_on(&db, "g1", "200", Some(&w.groceries_tc), day(2026, 11, 3));
        spend_on(&db, "g2", "150", Some(&w.groceries_tc), day(2026, 11, 19));
        spend_on(&db, "d1", "20", Some(&w.dining_tc), day(2026, 11, 21));
        let alert = one(thresholds(&db));
        assert_eq!(alert.transaction.unwrap().transaction_id, "g2");
    }

    fn unclassified_spend_does_not_count_toward_a_threshold(db) {
        world(&db);
        spend(&db, "u1", "500", None);
        assert!(thresholds(&db).is_empty());
    }

    fn a_budgets_own_thresholds_replace_the_default(db) {
        let w = world(&db);
        w.budget(&db, "600", day(2026, 11, 1), Some(vec![0.25]));
        spend(&db, "g1", "200", Some(&w.groceries_tc));
        assert_eq!(one(thresholds(&db)).crossed, [0.25]);
    }

    fn a_budget_changed_mid_period_applies_from_the_next(db) {
        let w = world(&db);
        w.budget(&db, "100", day(2026, 11, 15), None);
        spend(&db, "g1", "350", Some(&w.groceries_tc));
        let alert = one(thresholds(&db));
        assert_eq!(alert.cap(), usd("600"));
        assert_eq!(alert.threshold(), 0.5);
    }

    fn a_budget_changed_from_the_period_start_applies_at_once(db) {
        let w = world(&db);
        w.budget(&db, "100", day(2026, 11, 1), None);
        spend(&db, "g1", "90", Some(&w.groceries_tc));
        assert_eq!(one(thresholds(&db)).crossed, [0.5, 0.8]);
    }

    fn the_previous_month_is_checked_early_in_the_month(db) {
        let w = world(&db);
        spend_on(&db, "g1", "600", Some(&w.groceries_tc), day(2026, 11, 30));
        let alert = one(thresholds_on(&db, day(2026, 12, 2)));
        assert_eq!(alert.period, nov());
        assert_eq!(alert.threshold(), 1.0);
    }

    fn older_periods_are_not_checked(db) {
        let w = world(&db);
        spend_on(&db, "g1", "600", Some(&w.groceries_tc), day(2026, 10, 30));
        assert!(thresholds(&db).is_empty());
    }

    fn weekly_budgets_alert_for_their_week(db) {
        let w = world(&db);
        let mut tx = db.begin().unwrap();
        tx.insert_budget(&Budget {
            id: 0,
            category_id: w.dining.id,
            period_kind: PeriodKind::Week,
            cap: Some(usd("100")),
            effective_from: day(2026, 1, 1),
            thresholds: None,
        })
        .unwrap();
        tx.commit().unwrap();
        spend_on(&db, "d1", "60", Some(&w.dining_tc), day(2026, 11, 17));
        spend_on(&db, "g1", "300", Some(&w.groceries_tc), day(2026, 11, 17));
        let alerts = thresholds(&db);
        let kinds: Vec<_> = alerts.iter().map(|a| (a.period.kind(), a.category.name.as_str())).collect();
        assert_eq!(kinds, [(PeriodKind::Week, "dining"), (PeriodKind::Month, "groceries")]);
        assert_eq!(alerts[0].period.start(), day(2026, 11, 16));
    }

    // --- Links -------------------------------------------------------------------

    /// DOMAIN-B003.
    fn a_linked_charge_alerts_once_not_also_for_its_detail(db) {
        world(&db);
        spend(&db, "charge", "300", None);
        spend(&db, "line", "300", None);
        link(&db, "line", "charge");
        assert_eq!(charge_ids(&charges(&db)), ["charge"]);
    }

    fn an_unlinked_large_detail_still_alerts(db) {
        world(&db);
        spend(&db, "line", "300", None);
        assert_eq!(charge_ids(&charges(&db)), ["line"]);
    }

    fn a_linked_charge_does_not_count_toward_a_threshold(db) {
        let w = world(&db);
        spend(&db, "charge", "320", Some(&w.groceries_tc));
        spend(&db, "line", "10", Some(&w.groceries_tc));
        link(&db, "line", "charge");
        assert!(thresholds(&db).is_empty());
    }

    // --- Sequences against the sent log -------------------------------------------

    fn an_already_sent_threshold_is_not_pending(db) {
        let w = world(&db);
        spend(&db, "g1", "320", Some(&w.groceries_tc));
        mark_sent(&db, &evaluate(&db));
        assert!(pending_thresholds(&db).is_empty());
    }

    fn pending_then_posted_higher_alerts_only_the_new_threshold(db) {
        let w = world(&db);
        spend_with(&db, "p1", "320", Some(&w.groceries_tc), |t| t.pending = true);
        mark_sent(&db, &evaluate(&db));
        remove(&db, "p1");
        spend_with(&db, "t1", "500", Some(&w.groceries_tc), |t| {
            t.pending_transaction_id = Some("p1".to_owned());
        });
        assert_eq!(one(pending_thresholds(&db)).threshold(), 0.8);
    }

    fn pending_then_posted_lower_sends_nothing_more(db) {
        let w = world(&db);
        spend_with(&db, "p1", "320", Some(&w.groceries_tc), |t| t.pending = true);
        mark_sent(&db, &evaluate(&db));
        remove(&db, "p1");
        spend(&db, "t1", "310", Some(&w.groceries_tc));
        assert!(pending_thresholds(&db).is_empty());
    }

    fn a_refund_then_new_spend_does_not_repeat_a_covered_threshold(db) {
        let w = world(&db);
        spend(&db, "g1", "500", Some(&w.groceries_tc));
        mark_sent(&db, &evaluate(&db));
        spend(&db, "r1", "-200", Some(&w.groceries_tc));
        assert!(pending_thresholds(&db).is_empty());
    }

    fn recategorized_away_leaves_the_old_category_without_alert(db) {
        let w = world(&db);
        spend(&db, "g1", "500", Some(&w.groceries_tc));
        mark_sent(&db, &evaluate(&db));
        reclassify(&db, "g1", &w.dining_tc);
        assert!(thresholds(&db).is_empty());
    }

    fn recategorized_into_a_budget_alerts(db) {
        let w = world(&db);
        spend(&db, "d1", "500", Some(&w.dining_tc));
        assert!(thresholds(&db).is_empty());
        reclassify(&db, "d1", &w.groceries_tc);
        assert_eq!(one(thresholds(&db)).threshold(), 0.8);
    }

    // --- Large charges -----------------------------------------------------------

    fn a_large_recent_charge_alerts_keyed_by_lineage(db) {
        let w = world(&db);
        spend(&db, "t1", "300", Some(&w.dining_tc));
        let alert = one(charges(&db));
        assert_eq!(alert.key(), SentLogKey {
            subject_id: Some("t1".to_owned()),
            ..SentLogKey::new(CHARGE_KIND)
        });
        assert_eq!(alert.category, Some(w.dining));
        assert_eq!(alert.account_name, "Plaid Checking");
        assert_eq!(alert.limit, limit());
    }

    fn an_unclassified_charge_alerts(db) {
        world(&db);
        spend(&db, "t1", "300", None);
        assert_eq!(one(charges(&db)).category, None);
    }

    fn a_transfer_does_not_alert(db) {
        let w = world(&db);
        spend(&db, "t1", "3000", Some(&w.transfers_tc));
        assert!(charges(&db).is_empty());
    }

    fn the_posted_version_shares_the_pending_key(db) {
        world(&db);
        spend_with(&db, "p1", "300", None, |t| t.pending = true);
        let pending = one(charges(&db));
        remove(&db, "p1");
        spend_with(&db, "t1", "320", None, |t| {
            t.pending_transaction_id = Some("p1".to_owned());
            t.lineage_id = "p1".to_owned();
        });
        let posted = one(charges(&db));
        assert_eq!(posted.key(), pending.key());
        assert_eq!(posted.transaction.transaction_id, "t1");
    }

    fn the_newest_lineage_member_is_named_in_the_first_ones_place(db) {
        world(&db);
        spend_on(&db, "a", "300", None, day(2026, 11, 16));
        spend_with(&db, "b", "400", None, |t| t.date = day(2026, 11, 17));
        spend_with(&db, "a2", "310", None, |t| {
            t.date = day(2026, 11, 18);
            t.lineage_id = "a".to_owned();
        });
        let alerts = charges(&db);
        assert_eq!(charge_ids(&alerts), ["a2", "b"]);
    }

    fn a_charge_older_than_the_window_is_ignored(db) {
        world(&db);
        spend_on(&db, "t1", "300", None, today() - (i64::from(RECENT_DAYS) + 1).days());
        assert!(charges(&db).is_empty());
    }

    fn a_charge_at_the_window_edge_alerts(db) {
        world(&db);
        spend_on(&db, "t1", "300", None, today() - i64::from(RECENT_DAYS).days());
        assert_eq!(charges(&db).len(), 1);
    }

    fn charges_come_after_thresholds_oldest_first(db) {
        let w = world(&db);
        spend_on(&db, "new", "300", None, day(2026, 11, 21));
        spend_on(&db, "old", "300", Some(&w.groceries_tc), day(2026, 11, 16));
        let alerts = evaluate(&db);
        let kinds: Vec<_> = alerts.iter().map(|a| a.key().kind).collect();
        assert_eq!(kinds, [THRESHOLD_KIND, CHARGE_KIND, CHARGE_KIND]);
        let subjects: Vec<_> = alerts[1..].iter().map(|a| a.key().subject_id.unwrap()).collect();
        assert_eq!(subjects, ["old", "new"]);
    }

    // --- Category limits ---------------------------------------------------------

    fn a_lower_category_limit_alerts_a_smaller_charge(db) {
        let w = world(&db);
        spend(&db, "t1", "60", Some(&w.dining_tc));
        let alert = one(charges_with(&db, &with_limit("dining", 5000)));
        assert_eq!(alert.limit, Money::usd(5000));
    }

    fn a_higher_category_limit_suppresses_the_default(db) {
        let w = world(&db);
        spend(&db, "t1", "300", Some(&w.groceries_tc));
        assert!(charges_with(&db, &with_limit("groceries", 50000)).is_empty());
    }

    fn other_categories_keep_the_default_limit(db) {
        let w = world(&db);
        spend(&db, "t1", "60", Some(&w.groceries_tc));
        spend(&db, "t2", "300", None);
        let alert = one(charges_with(&db, &with_limit("dining", 5000)));
        assert_eq!(alert.transaction.transaction_id, "t2");
        assert_eq!(alert.limit, limit());
    }

    fn the_charge_key_ignores_the_limit(db) {
        let w = world(&db);
        spend(&db, "t1", "300", Some(&w.dining_tc));
        let plain = one(charges(&db));
        let limited = one(charges_with(&db, &with_limit("dining", 1000)));
        assert_eq!(limited.key(), plain.key());
    }

    // --- Unsent and sending ------------------------------------------------------

    fn a_sent_alert_is_not_unsent(db) {
        world(&db);
        spend(&db, "t1", "300", None);
        let alerts = evaluate(&db);
        mark_sent(&db, &alerts);
        assert!(unsent(&db, alerts, t0()).unwrap().is_empty());
    }

    fn a_fresh_claim_is_dropped_but_a_stale_one_kept(db) {
        world(&db);
        spend(&db, "t1", "300", None);
        let alerts = evaluate(&db);
        let mut tx = db.begin().unwrap();
        tx.claim(&alerts[0].key(), t0()).unwrap();
        tx.commit().unwrap();
        assert!(unsent(&db, alerts.clone(), t0()).unwrap().is_empty());
        let later = t0() + CLAIM_TTL + SignedDuration::from_secs(1);
        assert_eq!(unsent(&db, alerts.clone(), later).unwrap(), alerts);
    }

    fn send_alerts_sends_each_and_logs_every_key(db) {
        let w = world(&db);
        spend(&db, "g1", "250", Some(&w.groceries_tc));
        spend(&db, "g2", "250", Some(&w.groceries_tc));
        spend(&db, "t1", "300", None);
        let alerts = evaluate(&db);
        let notifier = FakeNotifier::default();
        let run = send_alerts(&db, &notifier, &alerts, render, &clock()).unwrap();
        assert_eq!(run.sent, alerts);
        assert_eq!(run.error, None);
        assert_eq!(notifier.sent().len(), 2);
        assert!(unsent(&db, evaluate(&db), t0()).unwrap().is_empty());
        let covered = alerts[0].covers();
        assert!(!covered.is_empty());
        for key in covered {
            assert!(db.begin().unwrap().sent_log_entry(&key).unwrap().is_some());
        }
    }

    fn a_second_send_alerts_run_sends_nothing(db) {
        world(&db);
        spend(&db, "t1", "300", None);
        send_alerts(&db, &FakeNotifier::default(), &evaluate(&db), render, &clock()).unwrap();
        let notifier = FakeNotifier::default();
        let run = send_alerts(&db, &notifier, &evaluate(&db), render, &clock()).unwrap();
        assert!(run.sent.is_empty());
        assert!(notifier.sent().is_empty());
    }

    /// DOMAIN-B006.
    fn a_failure_stops_the_run_and_counts_the_rest(db) {
        world(&db);
        spend(&db, "t1", "300", None);
        spend(&db, "t2", "400", None);
        let notifier = FakeNotifier::failing("bridge down");
        let run = send_alerts(&db, &notifier, &evaluate(&db), render, &clock()).unwrap();
        assert!(run.sent.is_empty());
        assert_eq!(run.error.map(|e| e.0), Some("bridge down".to_owned()));
        assert_eq!(run.not_sent, 2);
    }

    /// DOMAIN-B006.
    fn what_a_mail_failure_left_is_sent_by_a_later_check(db) {
        world(&db);
        spend(&db, "t1", "300", None);
        spend(&db, "t2", "400", None);
        let clock = clock();
        let down = FakeNotifier::failing("bridge down");
        send_alerts(&db, &down, &evaluate(&db), render, &clock).unwrap();
        // Past the claim that the failed send left.
        clock.advance(CLAIM_TTL + SignedDuration::from_secs(1));

        let run =
            send_alerts(&db, &FakeNotifier::default(), &evaluate(&db), render, &clock).unwrap();

        assert_eq!((run.sent.len(), run.not_sent), (2, 0));
    }
}
