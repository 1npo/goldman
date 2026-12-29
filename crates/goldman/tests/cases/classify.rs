//! Rules, the classification pipeline, corrections, and the review queue.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Barrier, Mutex};

use crate::backends::{backend_cases, unit_only};
use crate::support::*;
use goldman::Error;
use goldman::domain::categories::init_categories;
use goldman::domain::classify::{
    Classifier, ClassifierAnswer, ClassifierError, ClassifySummary, DEFAULT_PFC_SEEDS, PfcSeed,
    PreviewOutcome, RedoStage, Undo, add_rule, apply_rule, classify, classify_transactions,
    correct, correct_many, delete_rule, init_rules, preview_redo, preview_rule, redo_transactions,
    review_queue, rule_for_correction, rule_matches, undo_corrections, update_rule, validate_rule,
};
use goldman::domain::{
    Account, Classification, ClassificationSource, Currency, FixedClock, LinkMethod, MatchKind,
    Money, Period, PeriodKind, Rule, RuleField, RuleOrigin, Transaction, TransactionCategory,
    TransactionLink,
};
use goldman::storage::{Database, Tx};
use jiff::tz::TimeZone;

/// Answers by merchant (or name), else with `default`; records what it was asked
/// and which categories it was offered.
struct FakeClassifier {
    answers: BTreeMap<String, Result<ClassifierAnswer, ClassifierError>>,
    default: Result<ClassifierAnswer, ClassifierError>,
    asked: Mutex<Vec<String>>,
    offered: Mutex<Vec<String>>,
}

impl FakeClassifier {
    fn answering(id: i64, confidence: f64) -> Self {
        Self {
            answers: BTreeMap::new(),
            default: Ok(answer(id, confidence)),
            asked: Mutex::new(Vec::new()),
            offered: Mutex::new(Vec::new()),
        }
    }

    fn failing() -> Self {
        Self {
            default: Err(ClassifierError {
                message: "Jev is down".to_owned(),
                transient: true,
            }),
            ..Self::answering(0, 0.0)
        }
    }

    fn with(mut self, merchant: &str, result: Result<ClassifierAnswer, ClassifierError>) -> Self {
        self.answers.insert(merchant.to_owned(), result);
        self
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

struct Together(Barrier, i64);

impl Classifier for Together {
    fn concurrency(&self) -> usize {
        3
    }

    fn classify(
        &self,
        _: &Transaction,
        _: &[TransactionCategory],
        _: &Account,
    ) -> Result<ClassifierAnswer, ClassifierError> {
        self.0.wait();
        Ok(answer(self.1, 0.9))
    }
}

fn answer(id: i64, confidence: f64) -> ClassifierAnswer {
    ClassifierAnswer {
        transaction_category_id: id,
        confidence,
        model: Some("jev-test".to_owned()),
    }
}

impl Classifier for FakeClassifier {
    fn classify(
        &self,
        txn: &Transaction,
        categories: &[TransactionCategory],
        _account: &Account,
    ) -> Result<ClassifierAnswer, ClassifierError> {
        let key = txn.merchant_or_name().to_owned();
        self.asked.lock().unwrap().push(key.clone());
        *self.offered.lock().unwrap() = categories.iter().map(|c| c.name.clone()).collect();
        self.answers.get(&key).unwrap_or(&self.default).clone()
    }
}

fn clock() -> FixedClock {
    FixedClock::new(t0(), TimeZone::UTC)
}

fn rule(field: RuleField, pattern: &str, kind: MatchKind) -> Rule {
    Rule {
        id: 7,
        priority: 100,
        field,
        pattern: pattern.to_owned(),
        match_kind: kind,
        transaction_category_id: 1,
        created_from: RuleOrigin::User,
        min_spend: None,
        max_spend: None,
        enabled: true,
    }
}

fn purchase() -> Transaction {
    txn("txn-1", "10.00", day(2026, 11, 20))
}

fn matches(r: &Rule, t: &Transaction) -> bool {
    rule_matches(r, t, "Plaid Checking", true).unwrap()
}

fn rule_err(result: goldman::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Rule(m)) => m,
        other => panic!("expected a rule error, got {other:?}"),
    }
}

// --- Matching (pure) -----------------------------------------------------------------

unit_only! {
#[test]
fn a_disabled_rule_never_matches() {
    let r = Rule {
        enabled: false,
        ..rule(RuleField::Merchant, "Trader Joe's", MatchKind::Exact)
    };
    assert!(!matches(&r, &purchase()));
}

#[test]
fn exact_ignores_case_but_not_extra_text() {
    let r = rule(RuleField::Merchant, "trader joe's", MatchKind::Exact);
    assert!(matches(&r, &purchase()));
    let longer = Transaction {
        merchant_name: Some("Trader Joe's East".to_owned()),
        ..purchase()
    };
    assert!(!matches(&r, &longer));
}

#[test]
fn contains_matches_inside_the_text_and_regex_searches_it() {
    assert!(matches(
        &rule(RuleField::Merchant, "JOE", MatchKind::Contains),
        &purchase()
    ));
    assert!(matches(
        &rule(RuleField::Merchant, "^trader joe.s$", MatchKind::Regex),
        &purchase()
    ));
    assert!(matches(
        &rule(RuleField::Merchant, "joe", MatchKind::Regex),
        &purchase()
    ));
    assert!(!matches(
        &rule(RuleField::Merchant, "^joe", MatchKind::Regex),
        &purchase()
    ));
}

#[test]
fn the_merchant_field_falls_back_to_the_name() {
    let r = rule(RuleField::Merchant, "joes #", MatchKind::Contains);
    assert!(!matches(&r, &purchase()));
    for merchant in [None, Some(String::new())] {
        let t = Transaction {
            merchant_name: merchant,
            ..purchase()
        };
        assert!(matches(&r, &t));
    }
}

#[test]
fn a_merchant_rule_reads_only_the_product_name_on_the_amazon_account() {
    let order_line = Transaction {
        account_id: "amazon-orders".to_owned(),
        merchant_name: Some("Amazon".to_owned()),
        name: "Test Widget".to_owned(),
        ..purchase()
    };
    let amazon = rule(RuleField::Merchant, "amazon", MatchKind::Contains);
    assert!(!matches(&amazon, &order_line));
    assert!(matches(
        &rule(RuleField::Merchant, "test widget", MatchKind::Exact),
        &order_line
    ));
    let card_charge = Transaction {
        merchant_name: Some("Amazon".to_owned()),
        ..purchase()
    };
    assert!(matches(&amazon, &card_charge));
}

#[test]
fn the_name_field_reads_the_raw_name() {
    assert!(matches(
        &rule(RuleField::Name, "joes #", MatchKind::Contains),
        &purchase()
    ));
}

#[test]
fn the_pfc_field_tries_the_primary_and_the_detailed_category() {
    for pattern in ["food_and_drink", "food_and_drink_groceries"] {
        assert!(matches(
            &rule(RuleField::PlaidPfc, pattern, MatchKind::Exact),
            &purchase()
        ));
    }
    let none = Transaction {
        pfc_primary: None,
        pfc_detailed: None,
        ..purchase()
    };
    assert!(!matches(
        &rule(RuleField::PlaidPfc, "", MatchKind::Contains),
        &none
    ));
}

#[test]
fn the_account_field_matches_the_account_name() {
    assert!(matches(
        &rule(RuleField::Account, "plaid checking", MatchKind::Exact),
        &purchase()
    ));
}

#[test]
fn spend_bounds_are_inclusive() {
    let r = Rule {
        min_spend: Some(Money::usd(1000)),
        max_spend: Some(Money::usd(5000)),
        ..rule(RuleField::Merchant, "trader joe's", MatchKind::Exact)
    };
    for (spend, expected) in [
        ("9.99", false),
        ("10.00", true),
        ("50.00", true),
        ("50.01", false),
    ] {
        let t = txn("t", spend, day(2026, 11, 20));
        assert_eq!(matches(&r, &t), expected, "{spend}");
    }
    let refund = txn("t", "-20", day(2026, 11, 20));
    assert!(!matches(&r, &refund));
    assert!(rule_matches(&r, &txn("t", "99", day(2026, 11, 20)), "x", false).unwrap());
}

#[test]
fn bounds_in_another_currency_do_not_match() {
    let cad = Currency::new("CAD").unwrap();
    let r = Rule {
        min_spend: Some(Money::new(100, cad)),
        ..rule(RuleField::Merchant, "trader joe's", MatchKind::Exact)
    };
    assert!(!matches(&r, &purchase()));
}

#[test]
fn rules_are_validated() {
    let base = rule(RuleField::Merchant, "x", MatchKind::Regex);
    assert_eq!(
        rule_err(validate_rule(&Rule {
            pattern: "  ".to_owned(),
            ..base.clone()
        })),
        "A rule needs a pattern"
    );
    let bad = rule_err(validate_rule(&Rule {
        pattern: "a(".to_owned(),
        ..base.clone()
    }));
    assert!(
        bad.starts_with("'a(' is not a valid regular expression: "),
        "{bad}"
    );
    // Only regex patterns are compiled.
    validate_rule(&Rule {
        pattern: "a(".to_owned(),
        match_kind: MatchKind::Contains,
        ..base.clone()
    })
    .unwrap();
    validate_rule(&Rule {
        pattern: "a.*b".to_owned(),
        ..base.clone()
    })
    .unwrap();
    let bounds = |low: Money, high: Money| Rule {
        min_spend: Some(low),
        max_spend: Some(high),
        ..base.clone()
    };
    assert_eq!(
        rule_err(validate_rule(&bounds(Money::usd(2), Money::usd(1)))),
        "A rule's minimum spend is above its maximum"
    );
    validate_rule(&bounds(Money::usd(1), Money::usd(1))).unwrap();
    assert_eq!(
        rule_err(validate_rule(&bounds(
            Money::usd(1),
            Money::new(2, Currency::new("CAD").unwrap())
        ))),
        "A rule's minimum and maximum must use one currency"
    );
}

#[test]
fn a_correction_suggests_a_rule_for_the_merchant_or_else_the_name() {
    let r = rule_for_correction(&purchase(), 4);
    assert_eq!(
        (
            r.field,
            r.pattern.as_str(),
            r.match_kind,
            r.transaction_category_id,
            r.created_from,
            r.priority,
            r.enabled,
            r.min_spend,
            r.max_spend
        ),
        (
            RuleField::Merchant,
            "Trader Joe's",
            MatchKind::Exact,
            4,
            RuleOrigin::ManualCorrection,
            100,
            true,
            None,
            None
        )
    );
    let nameless = Transaction {
        merchant_name: None,
        ..purchase()
    };
    let r = rule_for_correction(&nameless, 4);
    assert_eq!(
        (r.field, r.pattern.as_str()),
        (RuleField::Name, "TRADER JOES #123")
    );
}
}

// --- Deciding one transaction ----------------------------------------------------------

fn decide(rules: &[Rule], classifier: Option<&dyn Classifier>) -> Option<Classification> {
    let account = account("acct-1", "item-1");
    classify(&purchase(), &account, rules, classifier, &[], t0()).unwrap()
}

unit_only! {
#[test]
fn the_first_rule_in_order_wins_without_asking_the_classifier() {
    let first = Rule {
        id: 1,
        transaction_category_id: 10,
        ..rule(RuleField::Name, "trader", MatchKind::Contains)
    };
    let second = Rule {
        id: 2,
        transaction_category_id: 20,
        ..rule(RuleField::Name, "joes", MatchKind::Contains)
    };
    let fake = FakeClassifier::answering(99, 0.9);
    let c = decide(&[first, second], Some(&fake)).unwrap();
    assert_eq!(
        (
            c.transaction_category_id,
            c.source,
            c.confidence,
            c.rule_id,
            c.created_at
        ),
        (
            Some(10),
            ClassificationSource::Rule,
            Some(1.0),
            Some(1),
            t0()
        )
    );
    assert!(fake.asked().is_empty());
}

#[test]
fn with_no_rule_and_no_classifier_nothing_is_decided() {
    assert_eq!(decide(&[], None), None);
}

#[test]
fn the_classifiers_answer_is_kept_however_unsure() {
    let fake = FakeClassifier::answering(5, 0.05);
    let c = decide(&[], Some(&fake)).unwrap();
    assert_eq!(
        (
            c.transaction_category_id,
            c.source,
            c.confidence,
            c.model.as_deref(),
            c.rule_id
        ),
        (
            Some(5),
            ClassificationSource::Jev,
            Some(0.05),
            Some("jev-test"),
            None
        )
    );
}

#[test]
fn a_classifier_error_queues_for_review() {
    let c = decide(&[], Some(&FakeClassifier::failing())).unwrap();
    assert_eq!(
        (c.transaction_category_id, c.source, c.confidence, c.model),
        (None, ClassificationSource::Jev, None, None)
    );
}
}

// --- Previewing and applying a rule ---------------------------------------------------

const TO_SAVINGS: &str = "Internet transfer to Savings account XXXXXX4751";

/// A transaction to seed: id, name, day in November, and how it is classified.
type Seeded<'a> = (&'a str, &'a str, i8, Option<(i64, ClassificationSource)>);

/// Transfers to savings, one way or another already classified, and a rule (priority
/// 50) for those an ATM made. Returns the transfers and savings categories' ids.
fn seed_transfers(db: &impl Database) -> (i64, i64) {
    let mut tx = db.begin().unwrap();
    seed_account(&mut tx);
    let (_, transfers) = seed_category(&mut tx, "transfers");
    let (_, savings) = seed_category(&mut tx, "contribution-savings");
    add_rule(
        &mut tx,
        &Rule {
            id: 0,
            priority: 50,
            transaction_category_id: transfers.id,
            ..rule(RuleField::Name, "ATM", MatchKind::Contains)
        },
    )
    .unwrap();
    let rows: [Seeded; 6] = [
        (
            "s1",
            TO_SAVINGS,
            1,
            Some((transfers.id, ClassificationSource::Jev)),
        ),
        ("s2", TO_SAVINGS, 2, None),
        (
            "s3",
            TO_SAVINGS,
            3,
            Some((transfers.id, ClassificationSource::Manual)),
        ),
        (
            "s4",
            TO_SAVINGS,
            4,
            Some((savings.id, ClassificationSource::Jev)),
        ),
        (
            "s5",
            "Internet transfer to Spending account XXXXXX2621",
            5,
            None,
        ),
        (
            "s6",
            "Internet transfer to Savings account XXXXXX4751 ATM",
            6,
            None,
        ),
    ];
    for (id, name, d, class) in rows {
        tx.upsert_transaction(&Transaction {
            name: name.to_owned(),
            merchant_name: None,
            ..txn(id, "100", day(2026, 11, d))
        })
        .unwrap();
        if let Some((tc, source)) = class {
            tx.insert_classification(&Classification::new(id, Some(tc), source, t0()))
                .unwrap();
        }
    }
    tx.commit().unwrap();
    (transfers.id, savings.id)
}

fn to_savings(category: i64) -> Rule {
    Rule {
        id: 0,
        transaction_category_id: category,
        ..rule(
            RuleField::Name,
            "to savings account xxxxxx4751",
            MatchKind::Contains,
        )
    }
}

backend_cases! {
    fn a_preview_counts_what_a_rule_would_change_and_what_it_would_leave(db) {
        let (_, savings) = seed_transfers(&db);
        let tx = db.begin().unwrap();
        let preview = preview_rule(&tx, &to_savings(savings), 3).unwrap();
        assert_eq!(
            (preview.matches, preview.change, preview.manual, preview.already, preview.earlier),
            (5, 2, 1, 1, 1)
        );
        let recent: Vec<_> = preview
            .recent
            .iter()
            .map(|p| (p.transaction.transaction_id.as_str(), p.outcome))
            .collect();
        assert_eq!(
            recent,
            [("s6", PreviewOutcome::Earlier), ("s4", PreviewOutcome::Already), ("s3", PreviewOutcome::Manual)]
        );
        assert_eq!(preview.recent[0].account_name, "Plaid Checking");
        // A disabled rule is previewed as if it were on.
        let off = preview_rule(&tx, &Rule { enabled: false, ..to_savings(savings) }, 3).unwrap();
        assert_eq!(off.matches, 5);
    }

    fn applying_a_rule_moves_what_it_decides_and_leaves_the_rest(db) {
        let (transfers, savings) = seed_transfers(&db);
        let mut tx = db.begin().unwrap();
        let id = add_rule(&mut tx, &to_savings(savings)).unwrap().id;
        tx.commit().unwrap();
        let applied = apply_rule(&db, id, &clock()).unwrap();
        let moved: Vec<_> = applied.iter().map(|c| (c.transaction_id.as_str(), c.from)).collect();
        assert_eq!(moved, [("s2", None), ("s1", Some(transfers))]);
        let now = |id: &str| current(&db, id).map(|c| (c.transaction_category_id, c.source));
        assert_eq!(now("s1"), Some((Some(savings), ClassificationSource::Rule)));
        assert_eq!(now("s2"), Some((Some(savings), ClassificationSource::Rule)));
        assert_eq!(now("s3"), Some((Some(transfers), ClassificationSource::Manual)));
        assert_eq!(now("s4"), Some((Some(savings), ClassificationSource::Jev)));
        assert_eq!(now("s5"), None);
        assert_eq!(now("s6"), None);

        let mut tx = db.begin().unwrap();
        tx.set_rule_enabled(id, false).unwrap();
        tx.commit().unwrap();
        assert!(matches!(apply_rule(&db, id, &clock()), Err(Error::Invalid(_))));
        assert!(matches!(apply_rule(&db, 999, &clock()), Err(Error::NotFound(_))));
    }
}

// --- The pipeline ------------------------------------------------------------------

/// Groceries (with a rule for Trader Joe's), dining, and transactions t1..tN in
/// November from the given merchants.
fn seed(db: &impl Database, merchants: &[&str]) -> (i64, i64) {
    let mut tx = db.begin().unwrap();
    seed_account(&mut tx);
    let (_, groceries) = seed_category(&mut tx, "groceries");
    let (_, dining) = seed_category(&mut tx, "dining");
    add_rule(
        &mut tx,
        &Rule {
            id: 0,
            transaction_category_id: groceries.id,
            ..rule(RuleField::Merchant, "Trader Joe's", MatchKind::Exact)
        },
    )
    .unwrap();
    for (i, merchant) in merchants.iter().enumerate() {
        tx.upsert_transaction(&Transaction {
            merchant_name: Some((*merchant).to_owned()),
            ..txn(&format!("t{}", i + 1), "10", day(2026, 11, 20))
        })
        .unwrap();
    }
    tx.commit().unwrap();
    (groceries.id, dining.id)
}

fn current(db: &impl Database, id: &str) -> Option<Classification> {
    db.begin().unwrap().current_classification(id).unwrap()
}

backend_cases! {
    fn rules_then_the_classifier_then_the_queue(db) {
        let (groceries, dining) = seed(&db, &["Trader Joe's", "Blue Bottle", "Mystery"]);
        let fake = FakeClassifier::answering(dining, 0.8).with(
            "Mystery",
            Err(ClassifierError { message: "no idea".to_owned(), transient: false }),
        );
        let summary =
            classify_transactions(&db, &["t1", "t2", "t3"], Some(&fake), &clock(), &[]).unwrap();
        assert_eq!(summary, ClassifySummary { rule: 1, jev: 1, queued: 1, unclassified: 0 });
        assert_eq!(summary.to_string(), "Classified 3: 1 rule, 1 decision model, 1 queued for review");
        assert_eq!(fake.asked(), ["Blue Bottle", "Mystery"]);
        assert_eq!(current(&db, "t1").unwrap().transaction_category_id, Some(groceries));
        assert_eq!(current(&db, "t2").unwrap().transaction_category_id, Some(dining));
        assert_eq!(current(&db, "t3").unwrap().transaction_category_id, None);
    }

    fn without_a_classifier_only_rules_apply(db) {
        seed(&db, &["Trader Joe's", "Blue Bottle", "Mystery"]);
        let summary = classify_transactions(&db, &["t1", "t2", "t3"], None, &clock(), &[]).unwrap();
        assert_eq!(summary, ClassifySummary { rule: 1, jev: 0, queued: 0, unclassified: 2 });
        assert_eq!(
            summary.to_string(),
            "Classified 1: 1 rule, 0 decision model, 0 queued for review, 2 left for lack of a classifier"
        );
        assert_eq!(current(&db, "t2"), None);
    }

    fn removed_unknown_and_repeated_transactions_are_skipped(db) {
        seed(&db, &["Blue Bottle", "Gone"]);
        let mut tx = db.begin().unwrap();
        tx.mark_removed("t2", t0()).unwrap();
        tx.commit().unwrap();
        let fake = FakeClassifier::answering(1, 0.9);
        let summary =
            classify_transactions(&db, &["t1", "nope", "t2", "t1"], Some(&fake), &clock(), &[]).unwrap();
        assert_eq!(summary.total(), 1);
        assert_eq!(fake.asked(), ["Blue Bottle"]);
    }

    fn a_superseded_settlement_is_not_classified_but_its_detail_is(db) {
        seed(&db, &["Card charge", "Order line"]);
        let mut tx = db.begin().unwrap();
        tx.add_link(&TransactionLink {
            detail_id: "t2".to_owned(),
            settlement_id: "t1".to_owned(),
            method: LinkMethod::Auto,
            created_at: t0(),
            confidence: Some(1.0),
        })
        .unwrap();
        tx.commit().unwrap();
        let fake = FakeClassifier::answering(1, 0.9);
        classify_transactions(&db, &["t1", "t2"], Some(&fake), &clock(), &[]).unwrap();
        assert_eq!(fake.asked(), ["Order line"]);
    }

    fn classified_transactions_are_left_alone_unless_redone(db) {
        let (_, dining) = seed(&db, &["Blue Bottle"]);
        let fake = FakeClassifier::answering(dining, 0.5);
        classify_transactions(&db, &["t1"], Some(&fake), &clock(), &[]).unwrap();
        let again = classify_transactions(&db, &["t1"], Some(&fake), &clock(), &[]).unwrap();
        assert_eq!(again.total(), 0);
        assert_eq!(fake.asked().len(), 1);
        let redone =
            classify_transactions(&db, &["t1"], Some(&fake), &clock(), &[ClassificationSource::Jev])
                .unwrap();
        assert_eq!(redone.jev, 1);
        assert_eq!(db.begin().unwrap().classification_history("t1").unwrap().len(), 2);
    }

    fn redo_replaces_only_the_chosen_sources(db) {
        let (groceries, dining) = seed(&db, &["Blue Bottle"]);
        let mut tx = db.begin().unwrap();
        tx.insert_classification(&Classification::new(
            "t1",
            Some(groceries),
            ClassificationSource::Inherited,
            t0(),
        ))
        .unwrap();
        tx.commit().unwrap();
        let fake = FakeClassifier::answering(dining, 0.5);
        let summary =
            classify_transactions(&db, &["t1"], Some(&fake), &clock(), &[ClassificationSource::Jev])
                .unwrap();
        assert_eq!(summary.total(), 0);
        assert_eq!(current(&db, "t1").unwrap().source, ClassificationSource::Inherited);
    }

    fn a_manual_classification_sticks_even_when_redoing_everything(db) {
        let (groceries, dining) = seed(&db, &["Blue Bottle"]);
        let mut tx = db.begin().unwrap();
        let category = tx.transaction_category(groceries).unwrap().unwrap();
        correct(&mut tx, "t1", &category, t0()).unwrap();
        tx.commit().unwrap();
        let fake = FakeClassifier::answering(dining, 0.5);
        let all = [
            ClassificationSource::Rule,
            ClassificationSource::Jev,
            ClassificationSource::Manual,
            ClassificationSource::Inherited,
        ];
        let summary = classify_transactions(&db, &["t1"], Some(&fake), &clock(), &all).unwrap();
        assert_eq!(summary.total(), 0);
        assert!(fake.asked().is_empty());
        assert_eq!(current(&db, "t1").unwrap().source, ClassificationSource::Manual);
    }

    fn a_redo_lists_what_moved_and_a_preview_changes_nothing(db) {
        let (groceries, dining) = seed(&db, &["Blue Bottle", "Trader Joe's", "Mystery"]);
        let fake = FakeClassifier::answering(dining, 0.8);
        classify_transactions(&db, &["t1"], Some(&fake), &clock(), &[]).unwrap();
        let mut tx = db.begin().unwrap();
        tx.insert_classification(&Classification::new(
            "t2",
            Some(dining),
            ClassificationSource::Jev,
            t0(),
        ))
        .unwrap();
        tx.commit().unwrap();
        let ids = ["t1", "t2", "t3"];
        let all = [ClassificationSource::Rule, ClassificationSource::Jev];

        let preview = preview_redo(&db.begin().unwrap(), &ids, &all, true, t0()).unwrap();
        assert_eq!(
            (preview.examined, preview.rule_changes, preview.rule_same, preview.classifier, preview.left),
            (3, 1, 0, 2, 0)
        );
        assert_eq!(current(&db, "t2").unwrap().transaction_category_id, Some(dining));
        assert_eq!(current(&db, "t3"), None);
        assert_eq!(preview_redo(&db.begin().unwrap(), &ids, &all, false, t0()).unwrap().left, 2);

        let done = redo_transactions(&db, &ids, Some(&fake), &clock(), &all, &|_| {}).unwrap();
        assert_eq!((done.examined, done.changed, done.waiting), (3, 2, 0));
        let moves: Vec<_> = done
            .moves
            .iter()
            .map(|m| (m.name.as_str(), m.from.as_deref(), m.to.as_deref()))
            .collect();
        assert_eq!(
            moves,
            [("Trader Joe's", Some("dining"), Some("groceries")), ("Mystery", None, Some("dining"))]
        );
        assert_eq!(current(&db, "t2").unwrap().transaction_category_id, Some(groceries));
    }

    fn a_classifier_failure_does_not_take_a_category_away(db) {
        let (_, dining) = seed(&db, &["Blue Bottle"]);
        let fake = FakeClassifier::answering(dining, 0.8);
        classify_transactions(&db, &["t1"], Some(&fake), &clock(), &[]).unwrap();
        let seen = RefCell::new(Vec::new());

        let done = redo_transactions(
            &db,
            &["t1"],
            Some(&FakeClassifier::failing()),
            &clock(),
            &[ClassificationSource::Jev],
            &|p| seen.borrow_mut().push(p.clone()),
        )
        .unwrap();

        let seen = seen.into_inner();
        let steps: Vec<_> = seen.iter().map(|p| (p.stage, p.done, p.failed)).collect();
        assert_eq!(
            steps,
            [
                (RedoStage::Classifying, 0, 0),
                (RedoStage::Classifying, 1, 1),
                (RedoStage::Saving, 1, 1),
            ]
        );
        assert_eq!(seen[1].last_error.as_deref(), Some("Jev is down"));
        assert_eq!((done.examined, done.changed, done.summary.queued), (1, 0, 0));
        assert_eq!(current(&db, "t1").unwrap().transaction_category_id, Some(dining));
    }

    fn a_classifier_that_allows_it_is_asked_several_at_once(db) {
        let (_, dining) = seed(&db, &["One", "Two", "Three"]);
        // Each answer waits for all three to have been asked: one at a time would hang.
        let together = Together(Barrier::new(3), dining);
        let summary =
            classify_transactions(&db, &["t1", "t2", "t3"], Some(&together), &clock(), &[]).unwrap();
        assert_eq!(summary.jev, 3);
        assert_eq!(current(&db, "t3").unwrap().transaction_category_id, Some(dining));
    }

    fn the_classifier_is_offered_unarchived_transaction_categories_by_name(db) {
        let (groceries, _) = seed(&db, &["Blue Bottle"]);
        let mut tx = db.begin().unwrap();
        let budget = tx.transaction_category(groceries).unwrap().unwrap().budget_category_id;
        tx.insert_transaction_category(&TransactionCategory {
            archived_at: Some(t0()),
            ..TransactionCategory::new("archived", budget)
        })
        .unwrap();
        tx.insert_transaction_category(&TransactionCategory::new("Electric", budget)).unwrap();
        tx.commit().unwrap();
        let fake = FakeClassifier::failing();
        classify_transactions(&db, &["t1"], Some(&fake), &clock(), &[]).unwrap();
        assert_eq!(*fake.offered.lock().unwrap(), ["dining", "Electric", "groceries"]);
    }

    fn fine_categories_roll_up_into_one_budget_category(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        let utilities = tx.insert_category(&goldman::domain::Category::new("utilities")).unwrap();
        let electric = tx
            .insert_transaction_category(&TransactionCategory::new("utility-electric", utilities.id))
            .unwrap();
        let gas = tx
            .insert_transaction_category(&TransactionCategory::new("utility-gas", utilities.id))
            .unwrap();
        add_rule(&mut tx, &Rule {
            id: 0,
            transaction_category_id: electric.id,
            ..rule(RuleField::Merchant, "Power Co", MatchKind::Exact)
        })
        .unwrap();
        for (id, merchant) in [("t1", "Power Co"), ("t2", "Gas Co")] {
            tx.upsert_transaction(&Transaction {
                merchant_name: Some(merchant.to_owned()),
                ..txn(id, "10", day(2026, 11, 20))
            })
            .unwrap();
        }
        tx.commit().unwrap();
        let fake = FakeClassifier::answering(gas.id, 0.9);
        classify_transactions(&db, &["t1", "t2"], Some(&fake), &clock(), &[]).unwrap();
        let tx = db.begin().unwrap();
        let november = Period::containing(PeriodKind::Month, day(2026, 11, 1), jiff::civil::Weekday::Monday);
        let rows: Vec<_> = tx
            .spend_by_category(&november)
            .unwrap()
            .into_iter()
            .map(|r| (r.name, r.count))
            .collect();
        assert_eq!(rows, [("utilities".to_owned(), 2)]);
        assert_eq!(tx.transaction_categories_of(utilities.id).unwrap().len(), 2);
    }

    // --- Rules in storage ------------------------------------------------------------

    fn an_invalid_rule_is_refused_and_not_stored(db) {
        let mut tx = db.begin().unwrap();
        let (_, tc) = seed_category(&mut tx, "groceries");
        let bad = Rule { transaction_category_id: tc.id, ..rule(RuleField::Name, " ", MatchKind::Exact) };
        assert_eq!(rule_err(add_rule(&mut tx, &bad)), "A rule needs a pattern");
        assert!(tx.rules(true).unwrap().is_empty());
        let err = add_rule(&mut tx, &Rule { transaction_category_id: 99, ..rule(RuleField::Name, "x", MatchKind::Exact) })
            .unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn an_edited_rule_keeps_its_id_and_origin_and_is_validated(db) {
        let mut tx = db.begin().unwrap();
        let (_, groceries) = seed_category(&mut tx, "groceries");
        let (_, dining) = seed_category(&mut tx, "dining");
        let stored = add_rule(&mut tx, &Rule {
            id: 0,
            transaction_category_id: groceries.id,
            created_from: RuleOrigin::ManualCorrection,
            ..rule(RuleField::Merchant, "Cafe", MatchKind::Exact)
        })
        .unwrap();
        let edited = update_rule(&mut tx, &Rule {
            pattern: "COFFEE".to_owned(),
            field: RuleField::Name,
            match_kind: MatchKind::Contains,
            transaction_category_id: dining.id,
            priority: 5,
            enabled: false,
            created_from: RuleOrigin::User,
            min_spend: Some(Money::usd(100)),
            ..stored.clone()
        })
        .unwrap();
        assert_eq!(
            (edited.id, edited.pattern.as_str(), edited.field, edited.match_kind,
             edited.transaction_category_id, edited.priority, edited.enabled,
             edited.created_from, edited.min_spend),
            (stored.id, "COFFEE", RuleField::Name, MatchKind::Contains, dining.id, 5, false,
             RuleOrigin::ManualCorrection, Some(Money::usd(100)))
        );
        assert_eq!(tx.rule(stored.id).unwrap(), Some(edited.clone()));
        let bad = rule_err(update_rule(&mut tx, &Rule { pattern: "a(".to_owned(), match_kind: MatchKind::Regex, ..edited.clone() }));
        assert!(bad.starts_with("'a(' is not a valid regular expression: "), "{bad}");
        assert_eq!(tx.rule(stored.id).unwrap().unwrap().pattern, "COFFEE");
        let err = update_rule(&mut tx, &Rule { id: 999, ..edited.clone() }).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
        let err = update_rule(&mut tx, &Rule { transaction_category_id: 999, ..edited }).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn a_deleted_rule_is_gone_and_what_it_classified_stays(db) {
        let (groceries, _) = seed(&db, &["Trader Joe's"]);
        classify_transactions(&db, &["t1"], None, &clock(), &[]).unwrap();
        let mut tx = db.begin().unwrap();
        let id = tx.rules(true).unwrap()[0].id;
        delete_rule(&mut tx, id).unwrap();
        tx.commit().unwrap();
        let tx = db.begin().unwrap();
        assert!(tx.rules(true).unwrap().is_empty());
        let c = tx.current_classification("t1").unwrap().unwrap();
        assert_eq!(
            (c.transaction_category_id, c.source, c.rule_id),
            (Some(groceries), ClassificationSource::Rule, None)
        );
        drop(tx);
        let mut tx = db.begin().unwrap();
        let err = delete_rule(&mut tx, id).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }

    fn init_rules_seeds_existing_categories_once(db) {
        let mut tx = db.begin().unwrap();
        seed_category(&mut tx, "groceries");
        seed_category(&mut tx, "dining");
        let seeds = [
            PfcSeed { pfc: "FOOD_AND_DRINK", category: "dining", priority: 1000 },
            PfcSeed { pfc: "FOOD_AND_DRINK_GROCERIES", category: "groceries", priority: 900 },
            PfcSeed { pfc: "TRAVEL", category: "travel", priority: 1000 },
            PfcSeed { pfc: "TRAVEL_FLIGHTS", category: "travel", priority: 900 },
        ];
        let (created, missing) = init_rules(&mut tx, &seeds).unwrap();
        let made: Vec<_> = created.iter().map(|r| (r.pattern.as_str(), r.priority)).collect();
        assert_eq!(made, [("FOOD_AND_DRINK", 1000), ("FOOD_AND_DRINK_GROCERIES", 900)]);
        assert!(created.iter().all(|r| r.field == RuleField::PlaidPfc
            && r.match_kind == MatchKind::Exact
            && r.created_from == RuleOrigin::User));
        assert_eq!(missing, ["travel"]);
        tx.set_rule_enabled(created[0].id, false).unwrap();
        let (again, _) = init_rules(&mut tx, &seeds).unwrap();
        assert!(again.is_empty());
    }

    fn the_default_seeds_send_groceries_and_top_ups_where_they_belong(db) {
        let mut tx = db.begin().unwrap();
        seed_account(&mut tx);
        init_categories(&mut tx, true).unwrap();
        let (created, missing) = init_rules(&mut tx, &DEFAULT_PFC_SEEDS).unwrap();
        assert_eq!(created.len(), DEFAULT_PFC_SEEDS.len());
        assert!(missing.is_empty());
        tx.upsert_transaction(&txn("grocery", "10", day(2026, 11, 20))).unwrap();
        tx.upsert_transaction(&Transaction {
            merchant_name: Some("PayPal".to_owned()),
            pfc_primary: Some("TRANSFER_OUT".to_owned()),
            pfc_detailed: Some("TRANSFER_OUT_ACCOUNT_TRANSFER".to_owned()),
            ..txn("top-up", "50", day(2026, 11, 20))
        })
        .unwrap();
        tx.commit().unwrap();
        let summary = classify_transactions(&db, &["grocery", "top-up"], None, &clock(), &[]).unwrap();
        assert_eq!(summary.rule, 2);
        let tx = db.begin().unwrap();
        let name = |id: &str| {
            let tc = tx.current_classification(id).unwrap().unwrap().transaction_category_id.unwrap();
            tx.transaction_category(tc).unwrap().unwrap().name
        };
        assert_eq!(name("grocery"), "groceries");
        assert_eq!(name("top-up"), "transfers");
        assert_eq!(tx.classification_history("top-up").unwrap().len(), 1);
        let transfers = tx.category_by_name("transfers").unwrap().unwrap();
        assert!(!transfers.counts_toward_spend);
    }

    // --- Corrections and the review queue ------------------------------------------

    fn a_correction_is_a_manual_classification(db) {
        let (groceries, _) = seed(&db, &["Blue Bottle"]);
        let mut tx = db.begin().unwrap();
        let category = tx.transaction_category(groceries).unwrap().unwrap();
        let c = correct(&mut tx, "t1", &category, t(1)).unwrap();
        assert_eq!(
            (c.source, c.confidence, c.created_at, c.is_current),
            (ClassificationSource::Manual, Some(1.0), t(1), true)
        );
        assert_eq!(tx.current_classification("t1").unwrap(), Some(c));
        let err = correct(&mut tx, "nope", &category, t0()).unwrap_err();
        assert!(matches!(&err, Error::NotFound(m) if m == "No transaction nope"));
    }

    fn a_bulk_change_then_redoing_everything_leaves_the_manual_choices_alone(db) {
        let (groceries, dining) = seed(&db, &["Trader Joe's", "Blue Bottle", "Mystery"]);
        classify_transactions(&db, &["t1"], None, &clock(), &[]).unwrap();
        let mut tx = db.begin().unwrap();
        let category = tx.transaction_category(dining).unwrap().unwrap();
        let ids = ["t1", "t2", "t3"].map(str::to_owned);
        let done = correct_many(&mut tx, &ids, &category, t0()).unwrap();
        tx.commit().unwrap();
        assert_eq!(done.changed.len(), 3);
        assert_eq!(done.changed[0].previous.as_ref().unwrap().transaction_category_id, Some(groceries));
        let fake = FakeClassifier::answering(groceries, 0.9);
        let all = [ClassificationSource::Rule, ClassificationSource::Jev];
        let summary =
            classify_transactions(&db, &["t1", "t2", "t3"], Some(&fake), &clock(), &all).unwrap();
        assert_eq!(summary.total(), 0);
        for id in ["t1", "t2", "t3"] {
            let now = current(&db, id).unwrap();
            assert_eq!((now.source, now.transaction_category_id), (ClassificationSource::Manual, Some(dining)));
        }
    }

    fn undoing_a_bulk_change_restores_the_rows_it_replaced(db) {
        let (_, dining) = seed(&db, &["Trader Joe's", "Blue Bottle"]);
        classify_transactions(&db, &["t1"], None, &clock(), &[]).unwrap();
        let before = current(&db, "t1").unwrap();
        let mut tx = db.begin().unwrap();
        let category = tx.transaction_category(dining).unwrap().unwrap();
        let done = correct_many(&mut tx, &["t1".to_owned(), "t2".to_owned()], &category, t0()).unwrap();
        let undo: Vec<Undo> = done
            .changed
            .iter()
            .map(|c| Undo {
                transaction_id: c.transaction_id.clone(),
                classification_id: c.classification_id,
                previous_id: c.previous.as_ref().map(|p| p.id),
            })
            .collect();
        assert_eq!(undo_corrections(&mut tx, &undo).unwrap(), (2, Vec::new()));
        tx.commit().unwrap();
        assert_eq!(current(&db, "t1"), Some(before));
        assert_eq!(current(&db, "t2"), None);
        // Undoing twice changes nothing more.
        let mut tx = db.begin().unwrap();
        assert_eq!(
            undo_corrections(&mut tx, &undo).unwrap(),
            (0, vec!["t1".to_owned(), "t2".to_owned()])
        );
        let err = tx.restore_classification("t2", Some(undo[0].classification_id)).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err}");
    }

    fn the_queue_lists_unclassified_and_queued_transactions_oldest_first(db) {
        let (groceries, _) = seed(&db, &[]);
        let mut tx = db.begin().unwrap();
        tx.upsert_account(&goldman::domain::Account {
            name: "Old card".to_owned(),
            retired_at: Some(t0()),
            ..account("acct-old", "item-1")
        })
        .unwrap();
        for (id, on) in [("txn-0", 18), ("txn-1", 19), ("txn-2", 17), ("gone", 1)] {
            tx.upsert_transaction(&Transaction {
                account_id: if id == "txn-2" { "acct-old".to_owned() } else { "acct-1".to_owned() },
                ..txn(id, "10", day(2026, 11, on))
            })
            .unwrap();
        }
        tx.mark_removed("gone", t0()).unwrap();
        tx.insert_classification(&Classification::new("txn-0", Some(groceries), ClassificationSource::Rule, t0()))
            .unwrap();
        let queued = tx
            .insert_classification(&Classification::new("txn-1", None, ClassificationSource::Jev, t0()))
            .unwrap();
        let queue: Vec<_> = review_queue(&tx)
            .unwrap()
            .into_iter()
            .map(|q| (q.transaction.transaction_id, q.account_name, q.classification))
            .collect();
        assert_eq!(queue, [
            ("txn-2".to_owned(), "Old card".to_owned(), None),
            ("txn-1".to_owned(), "Plaid Checking".to_owned(), Some(queued)),
        ]);
    }
}

unit_only! {
#[test]
fn a_stored_rule_whose_regex_does_not_compile_is_skipped() {
    let db = goldman::storage::MemoryDb::new();
    let (groceries, _) = seed(&db, &["Trader Joe's"]);
    let mut tx = db.begin().unwrap();
    // Look-around compiles in Python's `re` but not in the `regex` crate.
    tx.insert_rule(&Rule {
        id: 0,
        priority: 1,
        transaction_category_id: groceries,
        ..rule(RuleField::Name, "(?<=TRADER) JOES", MatchKind::Regex)
    })
    .unwrap();
    tx.commit().unwrap();
    let summary = classify_transactions(&db, &["t1"], None, &clock(), &[]).unwrap();
    assert_eq!(summary.rule, 1);
    let c = current(&db, "t1").unwrap();
    assert_ne!(
        c.rule_id,
        Some(db.begin().unwrap().rules(false).unwrap()[0].id)
    );
}
}

/// Corrects a transaction by hand while it is being asked about.
struct CorrectsMeanwhile<'a, D: Database> {
    db: &'a D,
    category: i64,
}

impl<D: Database> Classifier for CorrectsMeanwhile<'_, D> {
    fn classify(
        &self,
        txn: &Transaction,
        _categories: &[TransactionCategory],
        _account: &Account,
    ) -> Result<ClassifierAnswer, ClassifierError> {
        // This needs a transaction of its own, so it also shows that none is open
        // while the classifier runs.
        let mut tx = self.db.begin().unwrap();
        let category = tx.transaction_category(self.category).unwrap().unwrap();
        correct(&mut tx, &txn.transaction_id, &category, t0()).unwrap();
        tx.commit().unwrap();
        Ok(answer(self.category, 0.5))
    }
}

mod meanwhile {
    use super::*;

    backend_cases! {
        fn a_manual_classification_made_meanwhile_is_not_overwritten(db) {
            let (groceries, _) = seed(&db, &["Blue Bottle"]);
            let classifier = CorrectsMeanwhile { db: &db, category: groceries };
            let summary = classify_transactions(&db, &["t1"], Some(&classifier), &clock(), &[]).unwrap();
            assert_eq!(summary, ClassifySummary::default());
            assert_eq!(current(&db, "t1").unwrap().source, ClassificationSource::Manual);
            assert_eq!(db.begin().unwrap().classification_history("t1").unwrap().len(), 1);
        }
    }
}
