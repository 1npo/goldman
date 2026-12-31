//! Storing an Amazon export as transactions, and the import as a whole.

use crate::backends::{backend_cases, unit_only};
use crate::support::*;
use goldman::domain::classify::{Classifier, ClassifierAnswer, ClassifierError};
use goldman::domain::orders::{
    Applied, OrderExport, OrderKind, OrderLine, Refund, Since, Tally, apply_export, default_since,
    import_orders, inherit_refund_categories, line_ids, refund_ids,
};
use goldman::domain::{
    AMAZON_ACCOUNT_ID, AMAZON_ITEM_ID, Account, Classification, ClassificationSource, FixedClock,
    ItemSource, Money, Transaction, TransactionCategory,
};
use goldman::storage::{Database, TransactionFilter, Tx};
use jiff::tz::TimeZone;

const ORDER: &str = "111-0000001-0000001";
const LINE: &str = "amazon:111-0000001-0000001:B000TEST01:1";
const REFUND: &str = "amazon:refund:111-0000001-0000001:2026-11-20:1";

fn clock() -> FixedClock {
    FixedClock::new(t0(), TimeZone::UTC)
}

fn later(hours: i64) -> FixedClock {
    FixedClock::new(t(hours), TimeZone::UTC)
}

fn line(asin: &str) -> OrderLine {
    OrderLine {
        order_id: ORDER.to_owned(),
        asin: asin.to_owned(),
        n: 1,
        product_name: "Test Widget".to_owned(),
        order_date: day(2026, 11, 10),
        ship_date: Some(day(2026, 11, 11)),
        total: Money::usd(1000),
        card_last4: Some("1111".to_owned()),
        raw: [("Order ID".to_owned(), ORDER.to_owned())].into(),
    }
}

fn refund() -> Refund {
    Refund {
        order_id: ORDER.to_owned(),
        n: 1,
        amount: Money::usd(1000),
        date: day(2026, 11, 20),
        product: Some("Test Widget".to_owned()),
    }
}

fn apply(db: &impl Database, lines: &[OrderLine], refunds: &[Refund], hours: i64) -> Applied {
    let mut tx = db.begin().unwrap();
    let applied = apply_export(&mut tx, lines, refunds, &later(hours), None).unwrap();
    tx.commit().unwrap();
    applied
}

fn stored(db: &impl Database) -> Vec<Transaction> {
    let everything = TransactionFilter {
        include_removed: true,
        include_superseded: true,
        ..TransactionFilter::default()
    };
    db.begin().unwrap().transactions(&everything).unwrap()
}

fn tally(added: usize, updated: usize, unchanged: usize) -> Tally {
    Tally {
        added,
        updated,
        unchanged,
    }
}

fn category_of(db: &impl Database, id: &str) -> Option<(Option<i64>, ClassificationSource)> {
    db.begin()
        .unwrap()
        .current_classification(id)
        .unwrap()
        .map(|c| (c.transaction_category_id, c.source))
}

/// Answers every question with one category, recording the names it was asked about.
struct Always {
    category: i64,
    asked: std::sync::Mutex<Vec<String>>,
}

impl Always {
    fn new(category: i64) -> Self {
        Self {
            category,
            asked: std::sync::Mutex::default(),
        }
    }
}

impl Classifier for Always {
    fn classify(
        &self,
        txn: &Transaction,
        _categories: &[TransactionCategory],
        _account: &Account,
    ) -> Result<ClassifierAnswer, ClassifierError> {
        self.asked.lock().unwrap().push(txn.name.clone());
        Ok(ClassifierAnswer {
            transaction_category_id: self.category,
            confidence: 0.9,
            model: None,
        })
    }
}

/// Two orders, a digital one, and their returns, on different days, numbered as the
/// reader numbers them.
fn mixed() -> OrderExport {
    let digital = OrderLine {
        order_id: "D01".to_owned(),
        order_date: day(2026, 11, 5),
        ship_date: Some(day(2026, 11, 5)),
        raw: [("Digital".to_owned(), "yes".to_owned())].into(),
        ..line("B000DIGI01")
    };
    let unshipped = OrderLine {
        order_id: "333".to_owned(),
        order_date: day(2026, 11, 30),
        ship_date: None,
        ..line("B000TEST03")
    };
    let mut export = OrderExport {
        lines: vec![line("B000TEST01"), line("B000TEST01"), digital, unshipped],
        refunds: vec![refund(), refund()],
        rows_read: 7,
        skipped: [("cancelled order".to_owned(), 1)].into(),
    };
    export.number();
    export
}

unit_only! {
#[test]
fn repeats_in_one_order_or_day_are_numbered_and_refunds_named() {
    let other = Refund {
        order_id: "222".to_owned(),
        ..refund()
    };
    let mut export = OrderExport {
        lines: vec![line("B000TEST01"), line("B000TEST01"), line("B000TEST02")],
        refunds: vec![refund(), refund(), other],
        ..OrderExport::default()
    };

    export.number();

    assert_eq!(
        line_ids(&export.lines),
        [
            LINE,
            "amazon:111-0000001-0000001:B000TEST01:2",
            "amazon:111-0000001-0000001:B000TEST02:1",
        ]
    );
    assert_eq!(
        refund_ids(&export.refunds),
        [
            REFUND,
            "amazon:refund:111-0000001-0000001:2026-11-20:2",
            "amazon:refund:222:2026-11-20:1",
        ]
    );
    let products: Vec<_> = export.refunds.iter().map(|r| r.product.as_deref()).collect();
    assert_eq!(products, [Some("Test Widget"), Some("Test Widget"), None]);
}

#[test]
fn a_selection_takes_the_chosen_kinds_between_two_days_inclusive() {
    let export = mixed();
    let all = [OrderKind::Orders, OrderKind::Digital, OrderKind::Returns];
    let ids = |part: &OrderExport| {
        let mut ids = line_ids(&part.lines);
        ids.extend(refund_ids(&part.refunds));
        ids
    };

    // The first day is the ship date of one order; the last is the returns'.
    let part = export.select(&all, day(2026, 11, 11), day(2026, 11, 20));
    assert_eq!(part.lines.len(), 2);
    assert_eq!(part.refunds.len(), 2);
    assert_eq!((part.rows_read, part.skipped.len()), (7, 1));

    // An unshipped line goes by its order date, a digital one by its order date.
    let part = export.select(&[OrderKind::Orders], day(2026, 11, 30), day(2026, 11, 30));
    assert_eq!(ids(&part), ["amazon:333:B000TEST03:1"]);
    let part = export.select(&[OrderKind::Digital], day(2026, 11, 1), day(2026, 12, 1));
    assert_eq!(ids(&part), ["amazon:D01:B000DIGI01:1"]);

    // The returns alone keep their ids and names.
    let part = export.select(&[OrderKind::Returns], day(2026, 11, 20), day(2026, 11, 20));
    assert_eq!(
        ids(&part),
        [REFUND, "amazon:refund:111-0000001-0000001:2026-11-20:2"]
    );
    assert_eq!(part.refunds[0].product.as_deref(), Some("Test Widget"));

    assert!(export.select(&[], day(2026, 1, 1), day(2027, 1, 1)).lines.is_empty());
}

#[test]
fn an_export_from_outside_is_refused_unless_its_ids_are_sound() {
    let refused = |change: fn(&mut OrderExport)| {
        let mut export = mixed();
        change(&mut export);
        export.check().unwrap_err().to_string()
    };

    assert!(mixed().check().is_ok());
    assert_eq!(refused(|e| e.lines[0].order_id.clear()), "An order has no order id");
    assert_eq!(refused(|e| e.refunds[0].order_id.clear()), "An order has no order id");
    assert_eq!(refused(|e| e.lines[0].n = 0), format!("Order {ORDER} has a line numbered 0"));
    assert_eq!(refused(|e| e.lines[1].n = 1), format!("{LINE} is there twice"));
    assert_eq!(refused(|e| e.refunds[1].n = 1), format!("{REFUND} is there twice"));
}
}

backend_cases! {
    fn creates_the_amazon_item_and_a_posted_outflow_on_the_ship_date(db) {
        let applied = apply(&db, &[line("B000TEST01")], &[], 0);

        assert_eq!(applied.lines, tally(1, 0, 0));
        assert_eq!(applied.changed_ids, [LINE]);
        let tx = db.begin().unwrap();
        assert_eq!(tx.item(AMAZON_ITEM_ID).unwrap().unwrap().source, ItemSource::Amazon);
        assert_eq!(tx.account(AMAZON_ACCOUNT_ID).unwrap().unwrap().item_id, AMAZON_ITEM_ID);
        let txn = tx.transaction(LINE).unwrap().unwrap();
        assert_eq!(txn.amount, Money::usd(-1000));
        assert_eq!(txn.date, day(2026, 11, 11));
        assert_eq!((txn.name.as_str(), txn.merchant_name.as_deref()), ("Test Widget", Some("Amazon")));
        assert!(!txn.pending);
        assert!(txn.raw_json.contains("\"card_last4\": \"1111\""), "{}", txn.raw_json);
    }

    fn a_refund_is_money_in_named_after_the_product_when_known(db) {
        let unknown = Refund { order_id: "999".to_owned(), product: None, ..refund() };

        let applied = apply(&db, &[line("B000TEST01")], &[refund(), unknown], 0);

        assert_eq!(applied.refunds, tally(2, 0, 0));
        let tx = db.begin().unwrap();
        let known = tx.transaction(REFUND).unwrap().unwrap();
        assert_eq!((known.amount, known.name.as_str()), (Money::usd(1000), "Refund: Test Widget"));
        let other = tx.transaction("amazon:refund:999:2026-11-20:1").unwrap().unwrap();
        assert_eq!(other.name, "Amazon refund");
    }

    /// DOMAIN-B007.
    fn importing_again_changes_nothing(db) {
        apply(&db, &[line("B000TEST01")], &[refund()], 0);
        let first = stored(&db);

        let applied = apply(&db, &[line("B000TEST01")], &[refund()], 24);

        assert_eq!((applied.lines, applied.refunds), (tally(0, 0, 1), tally(0, 0, 1)));
        assert!(applied.changed_ids.is_empty());
        assert_eq!(stored(&db), first);
    }

    /// NFR-001: what is chosen a piece at a time adds up to the whole export.
    fn importing_in_pieces_gives_what_importing_everything_gives(db) {
        let export = mixed();
        let (first, last) = (day(2026, 11, 1), day(2026, 11, 30));
        let pieces = [
            (vec![OrderKind::Returns], first, last),
            (vec![OrderKind::Orders], day(2026, 11, 12), last),
            (vec![OrderKind::Digital, OrderKind::Orders], first, day(2026, 11, 11)),
        ];
        for (kinds, from, to) in pieces {
            let part = export.select(&kinds, from, to);
            apply(&db, &part.lines, &part.refunds, 0);
        }
        let in_pieces = stored(&db);

        let applied = apply(&db, &export.lines, &export.refunds, 24);

        assert_eq!((applied.lines, applied.refunds), (tally(0, 0, 4), tally(0, 0, 2)));
        assert_eq!(stored(&db), in_pieces);
        assert_eq!(in_pieces.len(), 6);
        assert_eq!(
            db.begin().unwrap().transaction(REFUND).unwrap().unwrap().name,
            "Refund: Test Widget"
        );
    }

    fn an_order_that_has_shipped_since_is_updated(db) {
        let unshipped = OrderLine { ship_date: None, ..line("B000TEST01") };
        apply(&db, &[unshipped], &[], 0);
        let before = stored(&db);
        assert!(before[0].pending);
        assert_eq!(before[0].date, day(2026, 11, 10));

        let applied = apply(&db, &[line("B000TEST01")], &[], 48);

        assert_eq!(applied.lines, tally(0, 1, 0));
        let after = &stored(&db)[0];
        assert_eq!((after.pending, after.date), (false, day(2026, 11, 11)));
        assert_eq!((after.first_seen_at, after.updated_at), (t0(), t(48)));
    }

    fn a_smaller_or_overlapping_export_removes_nothing(db) {
        apply(&db, &[line("B000TEST01")], &[], 0);

        let applied = apply(&db, &[line("B000TEST01"), line("B000TEST02")], &[], 1);
        apply(&db, &[], &[], 2);

        assert_eq!(applied.lines, tally(1, 0, 1));
        assert_eq!(stored(&db).len(), 2);
    }

    fn orders_before_the_start_date_are_counted_and_left_out(db) {
        let mut tx = db.begin().unwrap();
        let applied = apply_export(
            &mut tx,
            &[line("B000TEST01")],
            &[],
            &clock(),
            Some(day(2026, 11, 12)),
        )
        .unwrap();

        assert_eq!(applied.before_start, 1);
        assert!(tx.transactions(&TransactionFilter::default()).unwrap().is_empty());
    }

    fn the_default_start_is_the_oldest_transaction_that_is_not_amazons(db) {
        apply(&db, &[line("B000TEST01")], &[], 0);
        assert_eq!(default_since(&db.begin().unwrap()).unwrap(), None);

        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        tx.upsert_transaction(&txn("a", "1", day(2026, 5, 1))).unwrap();
        tx.upsert_transaction(&txn("b", "1", day(2026, 3, 9))).unwrap();

        assert_eq!(default_since(&tx).unwrap(), Some(day(2026, 3, 9)));
    }

    fn a_refund_takes_the_category_its_orders_lines_agree_on(db) {
        apply(&db, &[line("B000TEST01"), line("B000TEST02")], &[refund()], 0);
        let mut tx = db.begin().unwrap();
        let a = seed_category(&mut tx, "a").1.id;
        let b = seed_category(&mut tx, "b").1.id;
        let classify = |tx: &mut _, id: &str, category, source| {
            Tx::insert_classification(tx, &Classification::new(id, Some(category), source, t0()))
                .unwrap();
        };
        let inherit = |tx: &mut _| inherit_refund_categories(tx, &[REFUND], &clock()).unwrap();
        classify(&mut tx, LINE, a, ClassificationSource::Rule);

        // The other line has no category yet, then a different one.
        assert_eq!(inherit(&mut tx), 0);
        let other = "amazon:111-0000001-0000001:B000TEST02:1";
        classify(&mut tx, other, b, ClassificationSource::Rule);
        assert_eq!(inherit(&mut tx), 0);
        classify(&mut tx, other, a, ClassificationSource::Manual);
        assert_eq!(inherit(&mut tx), 1);
        // Once classified, it is left alone.
        assert_eq!(inherit(&mut tx), 0);
        tx.commit().unwrap();

        assert_eq!(category_of(&db, REFUND), Some((Some(a), ClassificationSource::Inherited)));
    }

    fn the_import_classifies_lines_before_the_refunds_that_follow_them(db) {
        let category = {
            let mut tx = db.begin().unwrap();
            let id = seed_category(&mut tx, "gadgets").1.id;
            tx.commit().unwrap();
            id
        };
        let export = OrderExport {
            lines: vec![line("B000TEST01")],
            refunds: vec![refund()],
            ..OrderExport::default()
        };
        let classifier = Always::new(category);

        let report =
            import_orders(&db, &export, Since::All, Some(&classifier), &clock(), false).unwrap();

        assert_eq!(report.waiting, Some(0));
        assert!(report.reconciled.is_some());
        assert_eq!(*classifier.asked.lock().unwrap(), ["Test Widget"]);
        assert_eq!(category_of(&db, REFUND), Some((Some(category), ClassificationSource::Inherited)));
    }

    fn without_a_classifier_the_imported_rows_wait_for_review(db) {
        let export = OrderExport { lines: vec![line("B000TEST01")], ..OrderExport::default() };

        let report = import_orders(&db, &export, Since::Default, None, &clock(), false).unwrap();

        assert_eq!((report.since, report.waiting), (None, Some(1)));
    }

    fn a_dry_run_reports_and_writes_nothing(db) {
        let export = OrderExport { lines: vec![line("B000TEST01")], ..OrderExport::default() };

        let report = import_orders(
            &db,
            &export,
            Since::From(day(2026, 1, 1)),
            None,
            &clock(),
            true,
        )
        .unwrap();

        assert_eq!(report.applied.lines, tally(1, 0, 0));
        assert_eq!(report.since, Some(day(2026, 1, 1)));
        assert!(report.reconciled.is_none() && report.waiting.is_none());
        assert!(stored(&db).is_empty());
        assert!(db.begin().unwrap().item(AMAZON_ITEM_ID).unwrap().is_none());
    }
}
