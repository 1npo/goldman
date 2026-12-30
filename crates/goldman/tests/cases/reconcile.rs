//! Linking Amazon and PayPal details to the charges that paid for them.

// Builders set fields plainly; speed doesn't matter here.
#![allow(clippy::assigning_clones)]

use std::collections::BTreeMap;

use crate::backends::{backend_cases, unit_only};
use crate::support::*;
use goldman::domain::reconcile::{
    AMAZON_WINDOW, ClaimSource, PAYPAL_WINDOW, ReconcileResult, in_window, is_detail_account,
    reconcile_database,
};
use goldman::domain::{
    AMAZON_ACCOUNT_ID, AMAZON_ITEM_ID, Account, Budget, Classification, ClassificationSource,
    FixedClock, Item, ItemSource, LinkMethod, Money, Period, PeriodKind, Transaction,
    TransactionLink,
};
use goldman::storage::{Database, TransactionFilter, Tx};
use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;

const ORDER: &str = "111-0000001-0000001";
const LINE: &str = "amazon:111-0000001-0000001:B000TEST01:1";

fn ship() -> Date {
    day(2026, 11, 11)
}

fn usd(text: &str) -> Money {
    Money::parse(text).unwrap()
}

// --- Building the world ----------------------------------------------------------

fn card(id: &str, mask: Option<&str>, kind: &str, subtype: Option<&str>) -> Account {
    Account {
        mask: mask.map(str::to_owned),
        kind: kind.to_owned(),
        subtype: subtype.map(str::to_owned),
        ..account(id, "item-1")
    }
}

/// A Visa ending 1111 (`card-1`), another card ending 2222 (`card-2`), and the
/// Amazon account with `lines`.
fn amazon_db(db: &impl Database, lines: &[Transaction]) {
    let mut tx = db.begin().unwrap();
    tx.upsert_item(&item("item-1")).unwrap();
    tx.upsert_account(&card("card-1", Some("1111"), "credit", Some("credit card")))
        .unwrap();
    tx.upsert_account(&card("card-2", Some("2222"), "credit", Some("credit card")))
        .unwrap();
    tx.upsert_item(&Item {
        institution_id: None,
        institution_name: Some("Amazon".to_owned()),
        source: ItemSource::Amazon,
        ..item(AMAZON_ITEM_ID)
    })
    .unwrap();
    tx.upsert_account(&Account {
        account_id: AMAZON_ACCOUNT_ID.to_owned(),
        item_id: AMAZON_ITEM_ID.to_owned(),
        name: "Amazon orders".to_owned(),
        official_name: None,
        mask: None,
        kind: "other".to_owned(),
        subtype: Some("amazon".to_owned()),
        retired_at: None,
    })
    .unwrap();
    for line in lines {
        tx.upsert_transaction(line).unwrap();
    }
    tx.commit().unwrap();
}

/// An order line as the Amazon import stores it: dated by its ship day (pending
/// until shipped), with the order and the card in its raw JSON.
struct Line {
    order: &'static str,
    asin: &'static str,
    total: &'static str,
    ship: Option<Date>,
    card: &'static str,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            order: ORDER,
            asin: "B000TEST01",
            total: "10.00",
            ship: Some(ship()),
            card: "1111",
        }
    }
}

impl Line {
    fn txn(&self) -> Transaction {
        let id = format!("amazon:{}:{}:1", self.order, self.asin);
        let mut t = txn(&id, self.total, self.ship.unwrap_or(day(2026, 11, 10)));
        t.account_id = AMAZON_ACCOUNT_ID.to_owned();
        t.name = "Test Widget".to_owned();
        t.merchant_name = Some("Amazon".to_owned());
        t.pfc_primary = None;
        t.pfc_detailed = None;
        t.pending = self.ship.is_none();
        t.raw_json =
            serde_json::json!({"Order ID": self.order, "card_last4": self.card}).to_string();
        t
    }
}

fn line() -> Transaction {
    Line::default().txn()
}

fn refund(order: &str, on: Date, amount: &str) -> Transaction {
    let id = format!("amazon:refund:{order}:{on}:1");
    let mut t = txn(&id, &format!("-{amount}"), on);
    t.account_id = AMAZON_ACCOUNT_ID.to_owned();
    t.merchant_name = Some("Amazon".to_owned());
    t.raw_json = serde_json::json!({"Order ID": order, "Refund Amount": amount}).to_string();
    t
}

/// Stores a card charge on `card-1` from Amazon, changed by `change`.
fn charge_with(
    db: &impl Database,
    id: &str,
    spend: &str,
    on: Date,
    change: impl FnOnce(&mut Transaction),
) {
    let mut t = txn(id, spend, on);
    t.account_id = "card-1".to_owned();
    t.merchant_name = Some("Amazon".to_owned());
    t.name = "AMAZON MKTPL".to_owned();
    change(&mut t);
    let mut tx = db.begin().unwrap();
    tx.upsert_transaction(&t).unwrap();
    tx.commit().unwrap();
}

fn charge(db: &impl Database, id: &str, spend: &str, on: Date) {
    charge_with(db, id, spend, on, |_| {});
}

fn remove(db: &impl Database, id: &str) {
    let mut tx = db.begin().unwrap();
    tx.mark_removed(id, t0()).unwrap();
    tx.commit().unwrap();
}

fn run(db: &impl Database) -> ReconcileResult {
    reconcile_database(db, &FixedClock::new(t0(), TimeZone::UTC), None, false).unwrap()
}

/// Every link, by detail id.
fn links(db: &impl Database) -> BTreeMap<String, TransactionLink> {
    let tx = db.begin().unwrap();
    let all = tx
        .transactions(&TransactionFilter {
            include_removed: true,
            include_superseded: true,
            ..TransactionFilter::default()
        })
        .unwrap();
    all.into_iter()
        .filter_map(|t| tx.link_for_detail(&t.transaction_id).unwrap())
        .map(|l| (l.detail_id.clone(), l))
        .collect()
}

fn settlements(result: &ReconcileResult) -> Vec<&str> {
    result
        .linked
        .iter()
        .map(|l| l.settlement_id.as_str())
        .collect()
}

fn add_link(db: &impl Database, detail: &str, settlement: &str, method: LinkMethod) {
    let mut tx = db.begin().unwrap();
    tx.add_link(&TransactionLink {
        detail_id: detail.to_owned(),
        settlement_id: settlement.to_owned(),
        method,
        created_at: t0(),
        confidence: None,
    })
    .unwrap();
    tx.commit().unwrap();
}

/// A "shopping" category with a $500 monthly budget, given to each of `ids`.
fn shopping(db: &impl Database, ids: &[&str]) {
    let mut tx = db.begin().unwrap();
    let (category, tc) = seed_category(&mut tx, "shopping");
    tx.insert_budget(&Budget {
        id: 0,
        category_id: category.id,
        period_kind: PeriodKind::Month,
        cap: Some(usd("500")),
        effective_from: day(2026, 1, 1),
        thresholds: None,
    })
    .unwrap();
    for id in ids {
        tx.insert_classification(&Classification::new(
            id,
            Some(tc.id),
            ClassificationSource::Rule,
            t0(),
        ))
        .unwrap();
    }
    tx.commit().unwrap();
}

fn budget_spent(db: &impl Database, on: Date) -> Money {
    let period = Period::containing(PeriodKind::Month, on, Weekday::Monday);
    let rows = db.begin().unwrap().budget_status(&period).unwrap();
    assert_eq!(rows.len(), 1);
    rows[0].spent
}

// --- PayPal ----------------------------------------------------------------------

fn paypal_day() -> Date {
    day(2026, 11, 17)
}

/// A Visa ending 1111, a checking account ending 9999, and a PayPal account.
fn paypal_db(db: &impl Database) {
    let mut tx = db.begin().unwrap();
    tx.upsert_item(&item("item-1")).unwrap();
    tx.upsert_account(&card("card-1", Some("1111"), "credit", Some("credit card")))
        .unwrap();
    tx.upsert_account(&card(
        "bank-1",
        Some("9999"),
        "depository",
        Some("checking"),
    ))
    .unwrap();
    tx.upsert_account(&card("paypal-1", None, "depository", Some("paypal")))
        .unwrap();
    tx.commit().unwrap();
}

fn paypal_payment_with(
    db: &impl Database,
    id: &str,
    spend: &str,
    on: Date,
    change: impl FnOnce(&mut Transaction),
) {
    let mut t = txn(id, spend, on);
    t.account_id = "paypal-1".to_owned();
    t.name = "Payment to ETSY INC".to_owned();
    t.merchant_name = Some("Etsy".to_owned());
    change(&mut t);
    let mut tx = db.begin().unwrap();
    tx.upsert_transaction(&t).unwrap();
    tx.commit().unwrap();
}

fn paypal_payment(db: &impl Database, id: &str, on: Date) {
    paypal_payment_with(db, id, "23.35", on, |_| {});
}

/// A funding charge of $23.35 on `card-1` from Etsy, changed by `change`.
fn funding_with(db: &impl Database, id: &str, on: Date, change: impl FnOnce(&mut Transaction)) {
    let mut t = txn(id, "23.35", on);
    t.account_id = "card-1".to_owned();
    t.name = "ETSY INC".to_owned();
    t.merchant_name = Some("Etsy".to_owned());
    change(&mut t);
    let mut tx = db.begin().unwrap();
    tx.upsert_transaction(&t).unwrap();
    tx.commit().unwrap();
}

fn funding(db: &impl Database, id: &str, on: Date) {
    funding_with(db, id, on, |_| {});
}

// --- Pure rules ------------------------------------------------------------------

unit_only! {
#[test]
fn in_window_includes_both_edges() {
    let claim = ClaimSource::PayPal
        .claims_from(&[txn("p1", "1.00", ship())])
        .remove(0);
    let claim = goldman::domain::reconcile::Claim {
        window: AMAZON_WINDOW,
        ..claim
    };
    for (offset, expected) in [(-6, false), (-5, true), (3, true), (4, false)] {
        let settlement = txn("c", "1.00", ship() + i64::from(offset).days());
        assert_eq!(in_window(&claim, &settlement), expected, "{offset}");
    }
}

#[test]
fn a_paypal_claim_carries_the_amount_and_no_card() {
    let mut t = txn("p1", "5.00", paypal_day());
    t.account_id = "paypal-1".to_owned();
    let claims = ClaimSource::PayPal.claims_from(&[t]);
    assert_eq!(claims.len(), 1);
    let c = &claims[0];
    assert_eq!(
        (
            c.total,
            c.card_last4.as_deref(),
            c.window,
            c.on,
            c.key.as_str()
        ),
        (usd("-5.00"), None, PAYPAL_WINDOW, paypal_day(), "p1")
    );
    assert!(
        ClaimSource::PayPal
            .claims_from(&[txn("p2", "0.00", paypal_day())])
            .is_empty()
    );
}

#[test]
fn an_amazon_line_without_a_card_needs_a_unique_candidate() {
    let lines = [Line {
        card: "",
        ..Line::default()
    }
    .txn()];
    let claims = ClaimSource::Amazon.claims_from(&lines);
    let shape: Vec<_> = claims
        .iter()
        .map(|c| (c.card_last4.clone(), c.unique_only))
        .collect();
    assert_eq!(shape, [(None, true)]);
    let with_card = ClaimSource::Amazon.claims_from(&[line()]);
    assert_eq!(with_card[0].key, format!("amazon:{ORDER}:2026-11-11"));
    assert_eq!(
        (with_card[0].card_last4.as_deref(), with_card[0].unique_only),
        (Some("1111"), false)
    );
}

#[test]
fn detail_accounts_are_amazons_and_paypals() {
    assert!(is_detail_account(&Account {
        account_id: AMAZON_ACCOUNT_ID.to_owned(),
        ..account("x", "amazon")
    }));
    assert!(is_detail_account(&card(
        "p",
        None,
        "depository",
        Some("paypal")
    )));
    assert!(!is_detail_account(&card(
        "c",
        Some("1"),
        "credit",
        Some("credit card")
    )));
}
}

backend_cases! {
    // --- Digital orders (no card, one charge of the amount) ------------------------

    fn a_digital_item_links_to_the_one_charge_of_its_amount(db) {
        let digital = Line { order: "D01-0000001-0000001", asin: "B000DIGI01", total: "4.99", ship: Some(day(2026, 11, 5)), card: "" };
        amazon_db(&db, &[digital.txn()]);
        charge(&db, "c1", "4.99", day(2026, 11, 5));
        let result = run(&db);
        assert_eq!(settlements(&result), ["c1"]);
        assert_eq!(links(&db)["amazon:D01-0000001-0000001:B000DIGI01:1"].settlement_id, "c1");
        assert!((result.linked[0].confidence - 1.0).abs() < f64::EPSILON);
    }

    fn two_charges_of_a_digital_items_amount_are_ambiguous(db) {
        let digital = Line { total: "4.99", card: "", ..Line::default() };
        amazon_db(&db, &[digital.txn()]);
        charge(&db, "c1", "4.99", ship());
        charge_with(&db, "c2", "4.99", ship(), |t| t.account_id = "card-2".to_owned());
        let result = run(&db);
        assert!(result.linked.is_empty());
        assert_eq!(result.ambiguous.len(), 1);
        assert!(links(&db).is_empty());
    }

    fn a_claim_with_no_charge_stays_counted_and_is_reported(db) {
        amazon_db(&db, &[line()]);
        let result = run(&db);
        assert!(result.linked.is_empty());
        assert_eq!(result.unmatched_claims.len(), 1);
    }

    // --- Matching ----------------------------------------------------------------

    fn exact_amount_on_the_card_in_the_window_links(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship() - 1.day());
        let result = run(&db);
        assert_eq!(settlements(&result), ["c1"]);
        let link = &links(&db)[LINE];
        assert_eq!((link.settlement_id.as_str(), link.method), ("c1", LinkMethod::Auto));
        assert_eq!(link.created_at, t0());
        assert_eq!(link.confidence, Some(1.0));
        assert_eq!(result.linked_dollars(), usd("10.00"));
    }

    fn a_wrong_amount_does_not_link_and_both_sides_are_reported(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.01", ship() - 1.day());
        let result = run(&db);
        assert!(result.linked.is_empty());
        assert_eq!(result.unmatched_claims.len(), 1);
        let unmatched: Vec<_> = result.unmatched_charges.iter().map(|u| (u.transaction_id.as_str(), u.source)).collect();
        assert_eq!(unmatched, [("c1", ClaimSource::Amazon)]);
    }

    fn the_wrong_card_does_not_link(db) {
        amazon_db(&db, &[line()]);
        charge_with(&db, "c1", "10.00", ship(), |t| t.account_id = "card-2".to_owned());
        assert!(run(&db).linked.is_empty());
    }

    fn a_date_outside_the_window_does_not_link(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship() + i64::from(AMAZON_WINDOW.latest + 1).days());
        assert!(run(&db).linked.is_empty());
    }

    fn a_date_at_the_window_edge_links(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship() + i64::from(AMAZON_WINDOW.earliest).days());
        assert_eq!(run(&db).linked.len(), 1);
    }

    fn the_authorized_date_decides_the_window(db) {
        amazon_db(&db, &[line()]);
        charge_with(&db, "c1", "10.00", ship() + 10.days(), |t| t.authorized_date = Some(ship()));
        assert_eq!(run(&db).linked.len(), 1);
    }

    fn a_pending_charge_does_not_link(db) {
        amazon_db(&db, &[line()]);
        charge_with(&db, "c1", "10.00", ship(), |t| t.pending = true);
        assert!(run(&db).linked.is_empty());
    }

    fn a_charge_on_a_retired_account_does_not_link(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship());
        let mut tx = db.begin().unwrap();
        tx.retire_accounts("item-1", t0()).unwrap();
        tx.commit().unwrap();
        assert!(run(&db).linked.is_empty());
    }

    fn an_unshipped_line_makes_no_claim(db) {
        amazon_db(&db, &[Line { ship: None, ..Line::default() }.txn()]);
        charge(&db, "c1", "10.00", ship());
        let result = run(&db);
        assert!(result.linked.is_empty());
        assert!(result.unmatched_claims.is_empty());
    }

    fn the_nearest_date_breaks_a_tie(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "far", "10.00", ship() - 4.days());
        charge(&db, "near", "10.00", ship() - 1.day());
        let result = run(&db);
        assert_eq!(settlements(&result), ["near"]);
        assert!((result.linked[0].confidence - 0.9).abs() < f64::EPSILON);
    }

    fn an_amazon_looking_merchant_breaks_a_date_tie(db) {
        amazon_db(&db, &[line()]);
        charge_with(&db, "other", "10.00", ship(), |t| {
            t.merchant_name = Some("Corner Shop".to_owned());
            t.name = "CORNER SHOP".to_owned();
        });
        charge_with(&db, "amzn", "10.00", ship(), |t| {
            t.merchant_name = None;
            t.name = "AMZN Mktp".to_owned();
        });
        assert_eq!(settlements(&run(&db)), ["amzn"]);
    }

    fn an_unresolvable_tie_is_reported_and_nothing_links(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "a", "10.00", ship());
        charge(&db, "b", "10.00", ship());
        let result = run(&db);
        assert!(result.linked.is_empty());
        let tied: Vec<_> = result.ambiguous.iter().map(|a| a.candidate_ids.clone()).collect();
        assert_eq!(tied, [vec!["a".to_owned(), "b".to_owned()]]);
        assert!(links(&db).is_empty());
        assert!(result.unmatched_charges.is_empty());
    }

    fn tied_charges_are_not_given_to_another_claim(db) {
        amazon_db(&db, &[line(), Line { order: "111-0000002-0000002", ..Line::default() }.txn()]);
        charge(&db, "a", "10.00", ship());
        charge(&db, "b", "10.00", ship());
        let result = run(&db);
        assert!(result.linked.is_empty());
        assert_eq!(result.ambiguous.len(), 2);
    }

    fn a_charge_pays_for_one_claim_only(db) {
        let second = Line { order: "111-0000002-0000002", ship: Some(day(2026, 11, 13)), ..Line::default() };
        amazon_db(&db, &[line(), second.txn()]);
        charge(&db, "a", "10.00", ship());
        charge(&db, "b", "10.00", day(2026, 11, 13));
        let mut linked = settlements(&run(&db)).into_iter().map(str::to_owned).collect::<Vec<_>>();
        linked.sort();
        assert_eq!(linked, ["a", "b"]);
    }

    fn two_shipments_of_one_order_charged_as_one_lump_link_together(db) {
        let second = Line { asin: "B000TEST02", total: "5.50", ship: Some(day(2026, 11, 12)), ..Line::default() };
        amazon_db(&db, &[line(), second.txn()]);
        charge(&db, "lump", "15.50", ship() - 1.day());
        let result = run(&db);
        assert_eq!(settlements(&result), ["lump"]);
        assert_eq!(links(&db).len(), 2);
        assert!(result.unmatched_claims.is_empty());
        let claim = &result.linked[0].claim;
        assert_eq!(claim.total, usd("-15.50"));
        assert_eq!(claim.key, format!("amazon:{ORDER}:2026-11-11+amazon:{ORDER}:2026-11-12"));
    }

    fn lines_of_one_shipment_sum_to_the_charge(db) {
        let second = Line { asin: "B000TEST02", total: "2.50", ..Line::default() };
        amazon_db(&db, &[line(), second.txn()]);
        charge(&db, "c1", "12.50", ship());
        assert_eq!(run(&db).linked.len(), 1);
        assert_eq!(links(&db).len(), 2);
    }

    fn a_free_shipment_makes_no_claim(db) {
        amazon_db(&db, &[Line { total: "0.00", ..Line::default() }.txn()]);
        charge(&db, "c1", "5.00", ship());
        assert!(run(&db).unmatched_claims.is_empty());
    }

    fn a_refund_links_to_a_card_credit(db) {
        amazon_db(&db, &[refund(ORDER, day(2026, 11, 20), "10.00")]);
        charge(&db, "credit", "-10.00", day(2026, 11, 22));
        assert_eq!(settlements(&run(&db)), ["credit"]);
    }

    fn a_refund_with_two_matching_credits_is_reported(db) {
        amazon_db(&db, &[refund(ORDER, day(2026, 11, 20), "10.00")]);
        charge(&db, "c1", "-10.00", day(2026, 11, 22));
        charge(&db, "c2", "-10.00", day(2026, 11, 22));
        let result = run(&db);
        assert!(result.linked.is_empty());
        assert_eq!(result.ambiguous.len(), 1);
    }

    fn charges_on_the_amazon_account_are_never_settlements(db) {
        amazon_db(&db, &[line(), Line { asin: "B2", ..Line::default() }.txn()]);
        assert!(run(&db).linked.is_empty());
    }

    fn no_claims_is_a_cheap_no_op(db) {
        amazon_db(&db, &[]);
        charge(&db, "c1", "10.00", ship());
        let result = run(&db);
        assert!(result.linked.is_empty() && result.unmatched_charges.is_empty());
    }

    // --- Running again, dry runs, and stale links --------------------------------

    fn a_second_run_changes_nothing(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship());
        run(&db);
        let before = links(&db);
        let again = run(&db);
        assert!(again.linked.is_empty() && again.unmatched_claims.is_empty());
        assert_eq!(links(&db), before);
    }

    fn a_dry_run_writes_nothing(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship());
        let clock = FixedClock::new(t0(), TimeZone::UTC);
        let result = reconcile_database(&db, &clock, None, true).unwrap();
        assert_eq!(result.linked.len(), 1);
        assert!(links(&db).is_empty());
    }

    fn claims_before_since_are_left_alone(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship());
        let clock = FixedClock::new(t0(), TimeZone::UTC);
        let result = reconcile_database(&db, &clock, Some(ship() + 1.day()), false).unwrap();
        assert!(result.linked.is_empty() && result.unmatched_claims.is_empty());
    }

    fn a_manual_link_that_no_longer_adds_up_is_kept_and_reported(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "99.00", ship());
        add_link(&db, LINE, "c1", LinkMethod::Manual);
        let result = run(&db);
        assert_eq!(links(&db)[LINE].method, LinkMethod::Manual);
        assert_eq!(result.stale_manual, ["c1"]);
        assert_eq!(result.dropped_stale, 0);
    }

    fn an_auto_link_is_dropped_when_the_charge_changes_amount(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship());
        run(&db);
        charge(&db, "c1", "10.40", ship());
        let result = run(&db);
        assert_eq!(result.dropped_stale, 1);
        assert!(links(&db).is_empty());
    }

    fn an_auto_link_is_dropped_when_the_charge_is_removed(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship());
        run(&db);
        remove(&db, "c1");
        assert_eq!(run(&db).dropped_stale, 1);
    }

    fn a_stale_link_is_re_evaluated_in_the_same_run(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "old", "10.00", ship());
        run(&db);
        remove(&db, "old");
        charge(&db, "new", "10.00", ship());
        assert_eq!(settlements(&run(&db)), ["new"]);
    }

    fn a_link_whose_details_were_all_removed_is_left_alone(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship());
        run(&db);
        remove(&db, LINE);
        let result = run(&db);
        assert_eq!(result.dropped_stale, 0);
        assert_eq!(links(&db).len(), 1);
    }

    // --- Counting once ------------------------------------------------------------

    /// DOMAIN-B003.
    fn a_purchase_counts_once_and_unlinking_restores_the_double_count(db) {
        amazon_db(&db, &[Line { total: "25.00", ..Line::default() }.txn()]);
        charge(&db, "c1", "25.00", ship());
        shopping(&db, &[LINE, "c1"]);
        assert_eq!(budget_spent(&db, ship()), usd("50.00"));
        run(&db);
        assert_eq!(budget_spent(&db, ship()), usd("25.00"));
        let tx = db.begin().unwrap();
        let rows = tx.spend_by_category(&Period::containing(PeriodKind::Month, ship(), Weekday::Monday)).unwrap();
        assert_eq!((rows[0].spend, rows[0].count), (usd("25.00"), 1));
        assert_eq!(tx.monthly_trend(1, ship()).unwrap()[0].spend, usd("25.00"));
        drop(tx);
        let mut tx = db.begin().unwrap();
        tx.remove_link(LINE).unwrap();
        tx.commit().unwrap();
        assert_eq!(budget_spent(&db, ship()), usd("50.00"));
    }

    fn a_charge_with_a_live_detail_is_superseded(db) {
        amazon_db(&db, &[line()]);
        charge(&db, "c1", "10.00", ship());
        run(&db);
        let mut tx = db.begin().unwrap();
        assert!(tx.is_superseded("c1").unwrap());
        assert!(!tx.is_superseded(LINE).unwrap());
        tx.mark_removed(LINE, t0()).unwrap();
        assert!(!tx.is_superseded("c1").unwrap());
    }

    // --- PayPal ------------------------------------------------------------------

    fn a_paypal_payment_links_to_the_card_charge_that_funded_it(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding(&db, "f1", paypal_day() + 1.day());
        assert_eq!(settlements(&run(&db)), ["f1"]);
        assert_eq!(links(&db)["p1"].settlement_id, "f1");
    }

    fn a_paypal_payment_links_to_a_bank_debit(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding_with(&db, "f1", paypal_day() - 1.day(), |t| t.account_id = "bank-1".to_owned());
        assert_eq!(settlements(&run(&db)), ["f1"]);
    }

    fn a_paypal_refund_links_to_a_credit(db) {
        paypal_db(&db);
        paypal_payment_with(&db, "p1", "-12.00", paypal_day(), |t| t.name = "Refund from Valve Corp.".to_owned());
        funding_with(&db, "f1", paypal_day() + 1.day(), |t| t.amount = usd("12.00"));
        assert_eq!(settlements(&run(&db)), ["f1"]);
    }

    fn paypal_payments_without_funding_stay_counted_and_are_reported(db) {
        paypal_db(&db);
        paypal_payment_with(&db, "p1", "31.20", paypal_day(), |t| t.name = "Payment to DoorDash, Inc.".to_owned());
        paypal_payment_with(&db, "p2", "8.80", paypal_day(), |t| t.name = "Uber".to_owned());
        let result = run(&db);
        assert!(result.linked.is_empty());
        let totals: Vec<_> = result.unmatched_claims.iter().map(|c| c.total).collect();
        assert_eq!(totals, [usd("-31.20"), usd("-8.80")]);
        let counted = db.begin().unwrap().transactions(&TransactionFilter::default()).unwrap();
        assert_eq!(counted.len(), 2);
    }

    fn the_funding_date_must_be_in_the_paypal_window(db) {
        paypal_db(&db);
        for (i, (offset, linked)) in [(-3, false), (-2, true), (5, true), (6, false)].into_iter().enumerate() {
            let payment = format!("p{i}");
            let funded = format!("f{i}");
            let on = paypal_day() + (i64::try_from(i).unwrap() * 30).days();
            paypal_payment_with(&db, &payment, &format!("{}.00", i + 1), on, |_| {});
            funding_with(&db, &funded, on + i64::from(offset).days(), |t| t.amount = -usd(&format!("{}.00", i + 1)));
            let result = run(&db);
            assert_eq!(!result.linked.is_empty(), linked, "{offset}");
        }
    }

    fn a_wrong_funding_amount_does_not_link(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding_with(&db, "f1", paypal_day(), |t| t.amount = usd("-23.36"));
        assert!(run(&db).linked.is_empty());
    }

    fn the_nearest_funding_date_breaks_a_tie(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding(&db, "far", paypal_day() + 4.days());
        funding(&db, "near", paypal_day() + 1.day());
        assert_eq!(settlements(&run(&db)), ["near"]);
    }

    fn a_paypal_marker_breaks_a_date_tie(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding_with(&db, "plain", paypal_day() + 1.day(), |t| {
            t.name = "SOMEWHERE".to_owned();
            t.merchant_name = Some("Somewhere".to_owned());
        });
        funding_with(&db, "marked", paypal_day() + 1.day(), |t| {
            t.name = "PAYPAL *ETSY".to_owned();
            t.merchant_name = None;
        });
        assert_eq!(settlements(&run(&db)), ["marked"]);
    }

    fn a_payment_processor_marks_a_funding_charge(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding_with(&db, "plain", paypal_day() + 1.day(), |t| {
            t.name = "SOMEWHERE".to_owned();
            t.merchant_name = Some("Somewhere".to_owned());
        });
        funding_with(&db, "proc", paypal_day() + 1.day(), |t| {
            t.name = "SOMEWHERE ELSE".to_owned();
            t.raw_json = r#"{"payment_meta": {"payment_processor": "PayPal"}}"#.to_owned();
        });
        assert_eq!(settlements(&run(&db)), ["proc"]);
    }

    fn an_unresolvable_paypal_tie_is_reported(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding(&db, "a", paypal_day() + 1.day());
        funding(&db, "b", paypal_day() + 1.day());
        let result = run(&db);
        assert!(result.linked.is_empty());
        assert_eq!(result.ambiguous[0].candidate_ids, ["a", "b"]);
    }

    fn two_equal_payments_each_take_their_own_charge(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        paypal_payment(&db, "p2", paypal_day() + 3.days());
        funding(&db, "f1", paypal_day());
        funding(&db, "f2", paypal_day() + 3.days());
        let pairs: BTreeMap<_, _> = run(&db)
            .linked
            .iter()
            .map(|l| (l.claim.key.clone(), l.settlement_id.clone()))
            .collect();
        assert_eq!(pairs, BTreeMap::from([("p1".into(), "f1".into()), ("p2".into(), "f2".into())]));
    }

    fn a_pending_payment_makes_no_claim(db) {
        paypal_db(&db);
        paypal_payment_with(&db, "p1", "23.35", paypal_day(), |t| t.pending = true);
        funding(&db, "f1", paypal_day());
        assert!(run(&db).linked.is_empty());
    }

    fn paypal_transactions_are_never_settlements(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        paypal_payment(&db, "p2", paypal_day());
        assert!(run(&db).linked.is_empty());
    }

    fn funding_charges_without_a_payment_are_reported_not_linked(db) {
        paypal_db(&db);
        paypal_payment_with(&db, "p1", "3.00", paypal_day(), |_| {});
        funding_with(&db, "f1", paypal_day(), |t| {
            t.name = "PAYPAL *BLIZZARD".to_owned();
            t.merchant_name = Some("Blizzard".to_owned());
            t.amount = usd("-9.99");
        });
        let result = run(&db);
        let unmatched: Vec<_> = result.unmatched_charges.iter().map(|u| (u.transaction_id.as_str(), u.source)).collect();
        assert_eq!(unmatched, [("f1", ClaimSource::PayPal)]);
        assert_eq!(db.begin().unwrap().transactions(&TransactionFilter::default()).unwrap().len(), 2);
    }

    fn a_second_paypal_run_changes_nothing(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding(&db, "f1", paypal_day());
        run(&db);
        assert!(run(&db).linked.is_empty());
        assert_eq!(links(&db)["p1"].settlement_id, "f1");
    }

    fn a_paypal_purchase_counts_once(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding(&db, "f1", paypal_day());
        shopping(&db, &["p1", "f1"]);
        assert_eq!(budget_spent(&db, paypal_day()), usd("46.70"));
        run(&db);
        assert_eq!(budget_spent(&db, paypal_day()), usd("23.35"));
        let mut tx = db.begin().unwrap();
        tx.remove_link("p1").unwrap();
        tx.commit().unwrap();
        assert_eq!(budget_spent(&db, paypal_day()), usd("46.70"));
    }

    fn a_charge_both_sources_could_explain_links_once(db) {
        amazon_db(&db, &[line()]);
        let mut tx = db.begin().unwrap();
        tx.upsert_account(&card("paypal-1", None, "depository", Some("paypal"))).unwrap();
        tx.commit().unwrap();
        paypal_payment_with(&db, "p1", "10.00", ship(), |_| {});
        charge(&db, "c1", "10.00", ship() - 1.day());
        let result = run(&db);
        assert_eq!(settlements(&result), ["c1"]);
        assert_eq!(links(&db).len(), 1);
        assert_eq!(result.unmatched_claims.len() + result.ambiguous.len(), 1);
    }

    // --- Rejections ----------------------------------------------------------------

    /// DOMAIN-B004.
    fn a_rejected_pair_is_not_offered_again(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding(&db, "f1", paypal_day());
        run(&db);
        let mut tx = db.begin().unwrap();
        tx.remove_link("p1").unwrap();
        tx.reject_link("p1", "f1", t0()).unwrap();
        tx.commit().unwrap();
        let result = run(&db);
        assert!(result.linked.is_empty());
        let keys: Vec<_> = result.unmatched_claims.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["p1"]);
        assert!(links(&db).is_empty());
    }

    fn another_charge_can_still_be_linked_after_a_rejection(db) {
        paypal_db(&db);
        paypal_payment(&db, "p1", paypal_day());
        funding(&db, "f1", paypal_day());
        funding_with(&db, "f2", paypal_day(), |t| t.account_id = "bank-1".to_owned());
        let mut tx = db.begin().unwrap();
        tx.reject_link("p1", "f1", t0()).unwrap();
        tx.commit().unwrap();
        assert_eq!(settlements(&run(&db)), ["f2"]);
    }
}
