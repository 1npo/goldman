//! Rules, the classification pipeline, corrections, and the review queue.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::slice::from_ref;
use std::sync::{Barrier, Mutex};

use crate::backends::{backend_cases, unit_only};
use crate::support::*;
use goldman::Error;
use goldman::domain::categories::init_categories;
use goldman::domain::classify::{
    Classifier, ClassifierAnswer, ClassifierError, ClassifySummary, DEFAULT_PFC_SEEDS, Method,
    PfcSeed, PreviewOutcome, Redo, RedoPreview, RedoStage, Sample, Undo, add_rule, apply_rule,
    classify, classify_transactions, correct, correct_many, delete_rule, init_rules, preview_redo,
    preview_rule, redo_transactions, review_queue, rule_for_correction, rule_matches, test_sample,
    undo_corrections, update_rule, validate_rule,
};
use goldman::domain::{
    Account, AllOf, Classification, ClassificationSource, Condition, Conditions, Currency,
    FixedClock, LinkMethod, Money, Period, PeriodKind, Rule, RuleField, RuleOrigin, TextOp,
    Transaction, TransactionCategory, TransactionLink,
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

fn rule(field: RuleField, value: &str, op: TextOp) -> Rule {
    rule_when(Condition::text(field, op, value).into())
}

fn rule_when(when: Conditions) -> Rule {
    Rule {
        id: 7,
        priority: 100,
        when,
        transaction_category_id: 1,
        created_from: RuleOrigin::User,
        enabled: true,
    }
}

/// Groups joined by "or", each of conditions joined by "and".
fn any_of(groups: &[&[Condition]]) -> Conditions {
    Conditions {
        any: groups.iter().map(|g| AllOf { all: g.to_vec() }).collect(),
    }
}

fn name(op: TextOp, value: &str) -> Condition {
    Condition::text(RuleField::Name, op, value)
}

fn amount(min: Option<i64>, max: Option<i64>) -> Condition {
    Condition::Amount {
        min: min.map(Money::usd),
        max: max.map(Money::usd),
    }
}

fn purchase() -> Transaction {
    txn("txn-1", "10.00", day(2026, 11, 20))
}

fn matches(r: &Rule, t: &Transaction) -> bool {
    rule_matches(r, t, "Plaid Checking").unwrap()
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
        ..rule(RuleField::Merchant, "Trader Joe's", TextOp::Exact)
    };
    assert!(!matches(&r, &purchase()));
}

#[test]
fn exact_ignores_case_but_not_extra_text() {
    let r = rule(RuleField::Merchant, "trader joe's", TextOp::Exact);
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
        &rule(RuleField::Merchant, "JOE", TextOp::Contains),
        &purchase()
    ));
    assert!(matches(
        &rule(RuleField::Merchant, "^trader joe.s$", TextOp::Regex),
        &purchase()
    ));
    assert!(matches(
        &rule(RuleField::Merchant, "joe", TextOp::Regex),
        &purchase()
    ));
    assert!(!matches(
        &rule(RuleField::Merchant, "^joe", TextOp::Regex),
        &purchase()
    ));
}

#[test]
fn the_merchant_field_falls_back_to_the_name() {
    let r = rule(RuleField::Merchant, "joes #", TextOp::Contains);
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
    let amazon = rule(RuleField::Merchant, "amazon", TextOp::Contains);
    assert!(!matches(&amazon, &order_line));
    assert!(matches(
        &rule(RuleField::Merchant, "test widget", TextOp::Exact),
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
        &rule(RuleField::Name, "joes #", TextOp::Contains),
        &purchase()
    ));
}

#[test]
fn the_pfc_field_tries_the_primary_and_the_detailed_category() {
    for pattern in ["food_and_drink", "food_and_drink_groceries"] {
        assert!(matches(
            &rule(RuleField::PlaidPfc, pattern, TextOp::Exact),
            &purchase()
        ));
    }
    let none = Transaction {
        pfc_primary: None,
        pfc_detailed: None,
        ..purchase()
    };
    assert!(!matches(
        &rule(RuleField::PlaidPfc, "", TextOp::Contains),
        &none
    ));
}

#[test]
fn the_account_field_matches_the_account_name() {
    assert!(matches(
        &rule(RuleField::Account, "plaid checking", TextOp::Exact),
        &purchase()
    ));
}

#[test]
fn spend_bounds_are_inclusive() {
    let r = rule_when(any_of(&[&[
        Condition::text(RuleField::Merchant, TextOp::Exact, "trader joe's"),
        amount(Some(1000), Some(5000)),
    ]]));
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
}

#[test]
fn bounds_in_another_currency_do_not_match() {
    let cad = Currency::new("CAD").unwrap();
    let r = rule_when(Condition::Amount { min: Some(Money::new(100, cad)), max: None }.into());
    assert!(!matches(&r, &purchase()));
}

#[test]
fn rules_are_validated() {
    let refused = |when: Conditions| rule_err(validate_rule(&rule_when(when)));
    let good = name(TextOp::Regex, "a.*b");
    for empty in [any_of(&[]), any_of(&[&[]]), any_of(&[from_ref(&good), &[]])] {
        assert_eq!(
            refused(empty),
            "A rule needs a condition, and so does each \"or\" part of it"
        );
    }
    let blank = name(TextOp::NotContains, "  ");
    assert_eq!(refused(any_of(&[&[good.clone(), blank]])), "A condition needs a value");
    let bad = refused(any_of(&[from_ref(&good), &[name(TextOp::Regex, "a(")]]));
    assert!(bad.starts_with("'a(' is not a valid regular expression: "), "{bad}");
    assert_eq!(
        refused(amount(None, None).into()),
        "An amount condition needs a minimum or a maximum"
    );
    assert_eq!(
        refused(amount(Some(2), Some(1)).into()),
        "A minimum amount is above its maximum"
    );
    let cad = Currency::new("CAD").unwrap();
    assert_eq!(
        refused(Condition::Amount { min: Some(Money::usd(1)), max: Some(Money::new(2, cad)) }.into()),
        "A minimum and maximum amount must use one currency"
    );
    // Only regex values are compiled, and rules of only amount or "not" are allowed.
    for fine in [good, name(TextOp::Contains, "a("), name(TextOp::NotExact, "a"),
                 amount(Some(1), Some(1)), amount(Some(-5), None)] {
        validate_rule(&rule_when(fine.into())).unwrap();
    }
}

/// DOMAIN-B008.
#[test]
fn and_binds_before_or() {
    let (yes, no) = (name(TextOp::Contains, "joes"), name(TextOp::Contains, "costco"));
    let cases: [(&[&[bool]], bool); 8] = [
        (&[&[true, true]], true),
        (&[&[true, false]], false),
        (&[&[false], &[true]], true),
        // A or (B and C), never (A or B) and C.
        (&[&[true], &[true, false]], true),
        (&[&[true, false], &[true]], true),
        (&[&[true, false], &[false, true]], false),
        (&[&[false], &[true, true]], true),
        (&[&[false], &[false]], false),
    ];
    for (groups, expected) in cases {
        let when = Conditions {
            any: groups
                .iter()
                .map(|g| AllOf {
                    all: g.iter().map(|t| if *t { yes.clone() } else { no.clone() }).collect(),
                })
                .collect(),
        };
        assert_eq!(matches(&rule_when(when), &purchase()), expected, "{groups:?}");
    }
}

/// DOMAIN-B009.
#[test]
fn a_not_condition_is_the_opposite_of_its_pair() {
    let nothing_known = Transaction {
        merchant_name: None,
        pfc_primary: None,
        pfc_detailed: None,
        ..purchase()
    };
    let values = ["", "joes", "TRADER JOES #123", "food_and_drink", "FOOD_AND_DRINK_GROCERIES", "plaid checking"];
    for t in [purchase(), nothing_known] {
        for field in RuleField::ALL {
            for value in values {
                for (op, not) in [(TextOp::Contains, TextOp::NotContains), (TextOp::Exact, TextOp::NotExact)] {
                    assert_ne!(
                        matches(&rule(*field, value, op), &t),
                        matches(&rule(*field, value, not), &t),
                        "{field} {op} {value:?}"
                    );
                }
            }
        }
    }
}

/// DOMAIN-B009.
#[test]
fn plaid_category_is_not_means_neither_of_the_two_and_holds_with_none() {
    let is_not = |value: &str| rule(RuleField::PlaidPfc, value, TextOp::NotExact);
    assert!(!matches(&is_not("FOOD_AND_DRINK"), &purchase()));
    assert!(!matches(&is_not("FOOD_AND_DRINK_GROCERIES"), &purchase()));
    assert!(matches(&is_not("TRAVEL"), &purchase()));
    let none = Transaction { pfc_primary: None, pfc_detailed: None, ..purchase() };
    assert!(matches(&is_not("FOOD_AND_DRINK"), &none));
}

/// DOMAIN-B010.
#[test]
fn a_rule_with_no_conditions_matches_nothing() {
    for when in [any_of(&[]), any_of(&[&[]]), any_of(&[&[], &[name(TextOp::Contains, "costco")]])] {
        assert!(!matches(&rule_when(when), &purchase()));
    }
}

/// DOMAIN-B010.
#[test]
fn one_bad_pattern_makes_the_whole_rule_unusable() {
    let r = rule_when(any_of(&[
        &[name(TextOp::Contains, "joes")],
        &[name(TextOp::Regex, "(?<=x)y")],
    ]));
    assert!(rule_err(rule_matches(&r, &purchase(), "x")).contains("not a valid regular expression"));
}

/// DOMAIN-B011.
#[test]
fn each_merchant_condition_reads_the_item_name_on_the_amazon_account() {
    let line = Transaction {
        account_id: "amazon-orders".to_owned(),
        merchant_name: Some("Amazon".to_owned()),
        name: "Test Widget".to_owned(),
        ..purchase()
    };
    let merchant = |op, value: &str| Condition::text(RuleField::Merchant, op, value);
    let r = |conditions: &[Condition]| rule_when(any_of(&[conditions]));
    assert!(matches(&r(&[merchant(TextOp::Contains, "widget"), merchant(TextOp::NotExact, "amazon")]), &line));
    assert!(!matches(&r(&[merchant(TextOp::Contains, "widget"), merchant(TextOp::Exact, "amazon")]), &line));
}

#[test]
fn an_amount_condition_alone_may_be_open_at_either_end() {
    let spends = |cents: i64| Transaction { amount: Money::usd(-cents), ..purchase() };
    let at_least = rule_when(amount(Some(5000), None).into());
    let at_most = rule_when(amount(None, Some(5000)).into());
    assert_eq!([4999, 5000, 5001].map(|c| matches(&at_least, &spends(c))), [false, true, true]);
    assert_eq!([4999, 5000, 5001].map(|c| matches(&at_most, &spends(c))), [true, true, false]);
    // A refund is a negative amount.
    let refunds = rule_when(amount(None, Some(-1)).into());
    assert!(matches(&refunds, &spends(-2000)));
    assert!(!matches(&refunds, &spends(2000)));
}

#[test]
fn conditions_are_simple_when_one_text_condition_has_at_most_an_amount_range() {
    let text = name(TextOp::Contains, "x");
    let range = amount(Some(1), None);
    for when in [any_of(&[from_ref(&text)]), any_of(&[&[text.clone(), range.clone()]])] {
        assert_eq!(Conditions::from(when.simple().unwrap()), when);
    }
    let swapped = any_of(&[&[range.clone(), text.clone()]]);
    assert_eq!(swapped.simple().unwrap().min, Some(Money::usd(1)));
    for when in [
        any_of(&[]),
        any_of(&[from_ref(&range)]),
        any_of(&[&[text.clone(), text.clone()]]),
        any_of(&[from_ref(&text), from_ref(&text)]),
        any_of(&[&[text, range.clone(), range]]),
    ] {
        assert_eq!(when.simple(), None, "{when:?}");
    }
}

#[test]
fn conditions_are_written_and_read_as_json() {
    let when = any_of(&[&[name(TextOp::NotContains, "CREDIT"), amount(Some(5000), None)], &[amount(None, Some(-150))]]);
    let json = serde_json::json!({"any": [
        {"all": [
            {"field": "name", "op": "not_contains", "value": "CREDIT"},
            {"field": "amount", "op": "between", "min": "50.00"},
        ]},
        {"all": [{"field": "amount", "op": "between", "max": "-1.50"}]},
    ]});
    assert_eq!(serde_json::to_value(&when).unwrap(), json);
    assert_eq!(serde_json::from_value::<Conditions>(json).unwrap(), when);
    let read = |condition: serde_json::Value| {
        serde_json::from_value::<Condition>(condition).unwrap_err().to_string()
    };
    for (bad, expected) in [
        (serde_json::json!({"field": "amount", "op": "exact", "value": "5"}), "An amount condition is \"between\""),
        (serde_json::json!({"field": "amount", "op": "between", "min": "lots"}), "Not an amount of money"),
        (serde_json::json!({"field": "name", "op": "between", "value": "5"}), "Unknown TextOp"),
        (serde_json::json!({"field": "name", "op": "exact"}), "A condition on name has a value"),
        (serde_json::json!({"field": "name", "op": "exact", "value": "x", "min": "1"}), "A condition on name has a value"),
        (serde_json::json!({"field": "nope", "op": "exact", "value": "x"}), "Unknown RuleField"),
        (serde_json::json!({"field": "name", "op": "exact", "value": "x", "pattern": "y"}), "unknown field `pattern`"),
    ] {
        let error = read(bad);
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn a_correction_suggests_a_rule_for_the_merchant_or_else_the_name() {
    let r = rule_for_correction(&purchase(), 4);
    assert_eq!(
        (
            r.when,
            r.transaction_category_id,
            r.created_from,
            r.priority,
            r.enabled,
        ),
        (
            Condition::text(RuleField::Merchant, TextOp::Exact, "Trader Joe's").into(),
            4,
            RuleOrigin::ManualCorrection,
            100,
            true,
        )
    );
    let nameless = Transaction {
        merchant_name: None,
        ..purchase()
    };
    let r = rule_for_correction(&nameless, 4);
    assert_eq!(
        r.when,
        name(TextOp::Exact, "TRADER JOES #123").into()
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
        ..rule(RuleField::Name, "trader", TextOp::Contains)
    };
    let second = Rule {
        id: 2,
        transaction_category_id: 20,
        ..rule(RuleField::Name, "joes", TextOp::Contains)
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

/// DOMAIN-B002.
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
            ..rule(RuleField::Name, "ATM", TextOp::Contains)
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
            TextOp::Contains,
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
            ..rule(RuleField::Merchant, "Trader Joe's", TextOp::Exact)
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

const AUTOMATIC: [ClassificationSource; 2] =
    [ClassificationSource::Rule, ClassificationSource::Jev];

fn chosen(ids: &[&str]) -> Redo {
    Redo::Ids(ids.iter().map(|id| (*id).to_owned()).collect())
}

fn between(since: Option<i8>, until: Option<i8>) -> Redo {
    Redo::Between {
        since: since.map(|d| day(2026, 11, d)),
        until: until.map(|d| day(2026, 11, d)),
    }
}

fn preview_of(
    db: &impl Database,
    which: &Redo,
    method: Method,
    has_classifier: bool,
) -> RedoPreview {
    preview_redo(
        &db.begin().unwrap(),
        which,
        &AUTOMATIC,
        method,
        has_classifier,
        t0(),
    )
    .unwrap()
}

/// Puts a transaction of `seed`'s on a day of November, the one it was authorized on
/// when `authorized` is given.
fn dated(db: &impl Database, id: &str, posted: i8, authorized: Option<i8>) {
    let mut tx = db.begin().unwrap();
    let was = tx.transaction(id).unwrap().unwrap();
    tx.upsert_transaction(&Transaction {
        date: day(2026, 11, posted),
        authorized_date: authorized.map(|d| day(2026, 11, d)),
        ..was
    })
    .unwrap();
    tx.commit().unwrap();
}

fn choose(db: &impl Database, id: &str, category: i64, source: ClassificationSource) {
    let mut tx = db.begin().unwrap();
    tx.insert_classification(&Classification::new(id, Some(category), source, t0()))
        .unwrap();
    tx.commit().unwrap();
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
        assert_eq!(summary, ClassifySummary { rule: 1, jev: 1, queued: 1, ..ClassifySummary::default() });
        assert_eq!(summary.to_string(), "Categorized 3: 1 rule, 1 decision model, 1 need a category");
        assert_eq!(fake.asked(), ["Blue Bottle", "Mystery"]);
        assert_eq!(current(&db, "t1").unwrap().transaction_category_id, Some(groceries));
        assert_eq!(current(&db, "t2").unwrap().transaction_category_id, Some(dining));
        assert_eq!(current(&db, "t3").unwrap().transaction_category_id, None);
    }

    fn without_a_classifier_only_rules_apply(db) {
        seed(&db, &["Trader Joe's", "Blue Bottle", "Mystery"]);
        let summary = classify_transactions(&db, &["t1", "t2", "t3"], None, &clock(), &[]).unwrap();
        assert_eq!(summary, ClassifySummary { rule: 1, unclassified: 2, ..ClassifySummary::default() });
        assert_eq!(
            summary.to_string(),
            "Categorized 1: 1 rule, 0 decision model, 0 need a category, 2 left for lack of a classifier"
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

    /// DOMAIN-B001.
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

    /// DOMAIN-B015.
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
        let ids = chosen(&["t1", "t2", "t3"]);

        let preview = preview_of(&db, &ids, Method::Both, true);
        assert_eq!(
            (preview.examined, preview.rule_changes, preview.rule_same, preview.classifier, preview.left),
            (3, 1, 0, 2, 0)
        );
        assert_eq!(current(&db, "t2").unwrap().transaction_category_id, Some(dining));
        assert_eq!(current(&db, "t3"), None);
        assert_eq!(preview_of(&db, &ids, Method::Both, false).left, 2);

        let done = redo_transactions(
            &db,
            &ids,
            Some(&fake),
            &clock(),
            &AUTOMATIC,
            Method::Both,
            &|_| {},
        )
        .unwrap();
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

    /// DOMAIN-B002.
    fn a_classifier_failure_does_not_take_a_category_away(db) {
        let (_, dining) = seed(&db, &["Blue Bottle"]);
        let fake = FakeClassifier::answering(dining, 0.8);
        classify_transactions(&db, &["t1"], Some(&fake), &clock(), &[]).unwrap();
        let seen = RefCell::new(Vec::new());

        let done = redo_transactions(
            &db,
            &chosen(&["t1"]),
            Some(&FakeClassifier::failing()),
            &clock(),
            &[ClassificationSource::Jev],
            Method::Both,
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

    /// DOMAIN-B014.
    fn a_range_covers_both_of_its_ends_and_nothing_outside_them(db) {
        let (_, dining) = seed(&db, &["Before", "First", "Last", "After"]);
        for (id, posted) in [("t1", 9), ("t2", 10), ("t3", 12), ("t4", 13)] {
            dated(&db, id, posted, None);
        }
        let range = between(Some(10), Some(12));

        let preview = preview_of(&db, &range, Method::Both, true);
        let fake = FakeClassifier::answering(dining, 0.8);
        let done = redo_transactions(
            &db,
            &range,
            Some(&fake),
            &clock(),
            &AUTOMATIC,
            Method::Both,
            &|_| {},
        )
        .unwrap();

        assert_eq!((preview.examined, done.examined), (2, 2));
        let mut asked = fake.asked();
        asked.sort();
        assert_eq!(asked, ["First", "Last"]);
        assert_eq!((current(&db, "t1"), current(&db, "t4")), (None, None));
    }

    /// DOMAIN-B014.
    fn a_range_with_an_end_left_out_is_open_on_that_side(db) {
        seed(&db, &["One", "Two", "Three"]);
        for (id, posted) in [("t1", 9), ("t2", 10), ("t3", 11)] {
            dated(&db, id, posted, None);
        }

        let count = |since, until| preview_of(&db, &between(since, until), Method::Both, true).examined;

        assert_eq!(
            [count(None, None), count(Some(10), None), count(None, Some(10)), count(Some(10), Some(10))],
            [3, 2, 2, 1]
        );
    }

    /// DOMAIN-B014.
    fn a_range_goes_by_the_authorized_day_and_else_the_posted_one(db) {
        seed(&db, &["Authorized inside", "Posted inside", "Authorized outside"]);
        dated(&db, "t1", 15, Some(10));
        dated(&db, "t2", 10, None);
        dated(&db, "t3", 10, Some(8));

        let ids = between(Some(10), Some(10)).ids(&db.begin().unwrap()).unwrap();

        assert_eq!(ids, ["t1", "t2"]);
    }

    /// DOMAIN-B014.
    fn a_range_that_ends_before_it_starts_is_refused(db) {
        let (_, dining) = seed(&db, &["Blue Bottle"]);
        let fake = FakeClassifier::answering(dining, 0.8);
        let backwards = between(Some(12), Some(11));

        let previewed =
            preview_redo(&db.begin().unwrap(), &backwards, &AUTOMATIC, Method::Both, true, t0());
        let ran = redo_transactions(
            &db,
            &backwards,
            Some(&fake),
            &clock(),
            &AUTOMATIC,
            Method::Both,
            &|_| {},
        );

        for refused in [previewed.map(drop), ran.map(drop)] {
            assert!(
                matches!(&refused, Err(Error::Invalid(m)) if m == "The end date 2026-11-11 is before the start date 2026-11-12"),
                "{refused:?}"
            );
        }
        assert!(fake.asked().is_empty());
        assert_eq!(current(&db, "t1"), None);
    }

    /// DOMAIN-B014.
    fn rules_only_leaves_what_no_rule_matches_alone(db) {
        let (groceries, dining) = seed(&db, &["Trader Joe's", "Blue Bottle", "Mystery"]);
        choose(&db, "t1", dining, ClassificationSource::Jev);
        choose(&db, "t2", dining, ClassificationSource::Jev);
        let ids = chosen(&["t1", "t2", "t3"]);
        let fake = FakeClassifier::answering(groceries, 0.8);

        let preview = preview_of(&db, &ids, Method::Rules, true);
        let done = redo_transactions(
            &db,
            &ids,
            Some(&fake),
            &clock(),
            &AUTOMATIC,
            Method::Rules,
            &|_| {},
        )
        .unwrap();

        assert_eq!(
            (preview.examined, preview.rule_changes, preview.rule_same, preview.classifier, preview.left),
            (3, 1, 0, 0, 2)
        );
        assert_eq!((done.examined, done.changed, done.summary.rule, done.summary.jev), (3, 1, 1, 0));
        assert!(done.summary.to_string().ends_with(", 2 left with no matching rule"), "{}", done.summary);
        assert!(fake.asked().is_empty());
        assert_eq!(current(&db, "t2").unwrap().source, ClassificationSource::Jev);
        assert_eq!(current(&db, "t3"), None);
    }

    /// DOMAIN-B014.
    fn the_model_alone_is_asked_about_every_one_and_no_rule_is_tried(db) {
        let (groceries, dining) = seed(&db, &["Trader Joe's", "Blue Bottle"]);
        choose(&db, "t1", groceries, ClassificationSource::Rule);
        let ids = chosen(&["t1", "t2"]);
        let fake = FakeClassifier::answering(dining, 0.8);

        let preview = preview_of(&db, &ids, Method::Model, true);
        let done = redo_transactions(
            &db,
            &ids,
            Some(&fake),
            &clock(),
            &AUTOMATIC,
            Method::Model,
            &|_| {},
        )
        .unwrap();

        assert_eq!(
            (preview.examined, preview.rule_changes, preview.rule_same, preview.classifier, preview.left),
            (2, 0, 0, 2, 0)
        );
        assert_eq!((done.summary.rule, done.summary.jev), (0, 2));
        let mut asked = fake.asked();
        asked.sort();
        assert_eq!(asked, ["Blue Bottle", "Trader Joe's"]);
        assert_eq!(current(&db, "t1").unwrap().source, ClassificationSource::Jev);
    }

    /// DOMAIN-B015.
    fn the_model_alone_without_a_model_leaves_everything(db) {
        let (groceries, dining) = seed(&db, &["Trader Joe's", "Blue Bottle"]);
        choose(&db, "t1", dining, ClassificationSource::Rule);
        let ids = chosen(&["t1", "t2"]);

        let preview = preview_of(&db, &ids, Method::Model, false);
        let done =
            redo_transactions(&db, &ids, None, &clock(), &AUTOMATIC, Method::Model, &|_| {}).unwrap();

        assert_eq!((preview.classifier, preview.left), (0, 2));
        assert_eq!((done.changed, done.summary.total()), (0, 0));
        assert_eq!(current(&db, "t1").unwrap().transaction_category_id, Some(dining));
        assert_ne!(dining, groceries);
    }

    /// DOMAIN-B015.
    fn a_preview_counts_the_hand_chosen_and_inherited_it_leaves(db) {
        let (groceries, _) = seed(&db, &["Hand", "Inherited", "By rule", "Gone", "Old hand"]);
        choose(&db, "t1", groceries, ClassificationSource::Manual);
        choose(&db, "t2", groceries, ClassificationSource::Inherited);
        choose(&db, "t3", groceries, ClassificationSource::Rule);
        choose(&db, "t4", groceries, ClassificationSource::Manual);
        choose(&db, "t5", groceries, ClassificationSource::Manual);
        dated(&db, "t5", 1, None);
        let mut tx = db.begin().unwrap();
        tx.mark_removed("t4", t0()).unwrap();
        tx.commit().unwrap();

        let in_range = preview_of(&db, &between(Some(10), None), Method::Both, true);
        let selected = preview_of(&db, &chosen(&["t1", "t2", "t3", "t4", "t1"]), Method::Both, true);
        let of_the_model = preview_redo(
            &db.begin().unwrap(),
            &between(None, None),
            &[ClassificationSource::Jev],
            Method::Rules,
            true,
            t0(),
        )
        .unwrap();

        assert_eq!((in_range.examined, in_range.by_hand, in_range.inherited), (1, 1, 1));
        assert_eq!((selected.examined, selected.by_hand, selected.inherited), (1, 1, 1));
        assert_eq!((of_the_model.examined, of_the_model.by_hand, of_the_model.inherited), (0, 2, 1));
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
            ..rule(RuleField::Merchant, "Power Co", TextOp::Exact)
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
        let bad = Rule { transaction_category_id: tc.id, ..rule(RuleField::Name, " ", TextOp::Exact) };
        assert_eq!(rule_err(add_rule(&mut tx, &bad)), "A condition needs a value");
        assert!(tx.rules(true).unwrap().is_empty());
        let err = add_rule(&mut tx, &Rule { transaction_category_id: 99, ..rule(RuleField::Name, "x", TextOp::Exact) })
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
            ..rule(RuleField::Merchant, "Cafe", TextOp::Exact)
        })
        .unwrap();
        let when = any_of(&[&[name(TextOp::Contains, "COFFEE"), amount(Some(100), None)], &[amount(Some(900), None)]]);
        let edited = update_rule(&mut tx, &Rule {
            when: when.clone(),
            transaction_category_id: dining.id,
            priority: 5,
            enabled: false,
            created_from: RuleOrigin::User,
            ..stored.clone()
        })
        .unwrap();
        assert_eq!(
            (edited.id, &edited.when, edited.transaction_category_id, edited.priority,
             edited.enabled, edited.created_from),
            (stored.id, &when, dining.id, 5, false, RuleOrigin::ManualCorrection)
        );
        assert_eq!(tx.rule(stored.id).unwrap(), Some(edited.clone()));
        let bad = rule_err(update_rule(&mut tx, &Rule { when: name(TextOp::Regex, "a(").into(), ..edited.clone() }));
        assert!(bad.starts_with("'a(' is not a valid regular expression: "), "{bad}");
        assert_eq!(tx.rule(stored.id).unwrap().unwrap().when, when);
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

    /// DOMAIN-B012.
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
        let made: Vec<_> = created
            .iter()
            .map(|r| (r.when.simple().unwrap().value, r.priority))
            .collect();
        assert_eq!(made, [("FOOD_AND_DRINK", 1000), ("FOOD_AND_DRINK_GROCERIES", 900)]);
        assert!(created.iter().all(|r| {
            let only = r.when.simple().unwrap();
            (only.field, only.op, only.min, only.max) == (RuleField::PlaidPfc, TextOp::Exact, None, None)
                && r.created_from == RuleOrigin::User
        }));
        assert_eq!(missing, ["travel"]);
        tx.set_rule_enabled(created[0].id, false).unwrap();
        let (again, _) = init_rules(&mut tx, &seeds).unwrap();
        assert!(again.is_empty());
    }

    /// DOMAIN-B012.
    fn init_rules_makes_again_a_rule_that_was_given_other_conditions(db) {
        let mut tx = db.begin().unwrap();
        seed_category(&mut tx, "dining");
        let seeds = [PfcSeed { pfc: "FOOD_AND_DRINK", category: "dining", priority: 1000 }];
        let (created, _) = init_rules(&mut tx, &seeds).unwrap();
        let plaid = Condition::text(RuleField::PlaidPfc, TextOp::Exact, "food_and_drink");
        for (when, again) in [
            (any_of(&[&[plaid.clone(), amount(Some(1), None)]]), 0),
            (any_of(&[&[plaid.clone(), name(TextOp::Contains, "x")]]), 1),
        ] {
            tx.update_rule(&Rule { when, ..created[0].clone() }).unwrap();
            assert_eq!(init_rules(&mut tx, &seeds).unwrap().0.len(), again);
        }
        // And one "or" part of a rule doesn't stand in for the seed either.
        for r in tx.rules(true).unwrap() {
            tx.delete_rule(r.id).unwrap();
        }
        let either = any_of(&[&[plaid], &[name(TextOp::Contains, "x")]]);
        tx.insert_rule(&Rule { when: either, ..created[0].clone() }).unwrap();
        assert_eq!(init_rules(&mut tx, &seeds).unwrap().0.len(), 1);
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

    /// DOMAIN-B001.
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
        ..rule(RuleField::Name, "(?<=TRADER) JOES", TextOp::Regex)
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
        /// DOMAIN-B001.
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

// --- Testing a sample ------------------------------------------------------------------

fn sample(text: &str) -> Sample {
    Sample {
        text: text.to_owned(),
        ..Sample::default()
    }
}

/// Stores rules, first tried first, each sending to a category of its own named
/// `c1`, `c2`, …; returns the categories' ids.
fn seed_rules(tx: &mut impl Tx, rules: &[Conditions]) -> Vec<i64> {
    rules
        .iter()
        .enumerate()
        .map(|(i, when)| {
            let (_, category) = seed_category(tx, &format!("c{}", i + 1));
            tx.insert_rule(&Rule {
                priority: i64::try_from(i).unwrap() * 10,
                transaction_category_id: category.id,
                ..rule_when(when.clone())
            })
            .unwrap();
            category.id
        })
        .collect()
}

/// The verdict, as the category names (`-` for none, `*` after the draft's) and fields.
fn verdict(tx: &impl Tx, sample: &Sample, draft: Option<&Rule>) -> (String, Vec<&'static str>) {
    let found = test_sample(tx, sample, draft).unwrap();
    assert_eq!(
        found.outcomes.len() == 1,
        found.depends_on.is_empty(),
        "{found:?}"
    );
    let outcomes: Vec<String> = found
        .outcomes
        .iter()
        .map(|o| {
            assert_eq!(o.category.is_some(), o.rule.is_some());
            let name = o.category.as_ref().map_or("-", |c| c.name.as_str());
            format!("{name}{}", if o.draft { "*" } else { "" })
        })
        .collect();
    (outcomes.join(" "), found.depends_on)
}

backend_cases! {
    fn a_sample_goes_to_the_first_rule_that_matches_its_text(db) {
        let mut tx = db.begin().unwrap();
        seed_rules(&mut tx, &[
            name(TextOp::Contains, "tea").into(),
            Condition::text(RuleField::Merchant, TextOp::Contains, "coffee").into(),
            name(TextOp::Contains, "coffee").into(),
        ]);
        assert_eq!(verdict(&tx, &sample("BLUE COFFEE"), None), ("c2".to_owned(), vec![]));
        assert_eq!(verdict(&tx, &sample("green tea"), None), ("c1".to_owned(), vec![]));
        assert_eq!(verdict(&tx, &sample("water"), None), ("-".to_owned(), vec![]));
    }

    /// DOMAIN-B013.
    fn a_sample_depends_only_on_the_unknown_fields_that_could_change_the_answer(db) {
        let mut tx = db.begin().unwrap();
        let account = Condition::text(RuleField::Account, TextOp::Contains, "checking");
        seed_rules(&mut tx, &[
            // Settled by its name: the unknown account can't make it match.
            any_of(&[&[name(TextOp::Contains, "tea"), account]]),
            any_of(&[&[name(TextOp::Contains, "coffee"), amount(Some(1000), None)]]),
            name(TextOp::Contains, "coffee").into(),
            // Never reached.
            Condition::text(RuleField::PlaidPfc, TextOp::Exact, "TRAVEL").into(),
        ]);
        let unknown = sample("coffee");
        assert_eq!(verdict(&tx, &unknown, None), ("c2 c3".to_owned(), vec!["amount"]));
        let cheap = Sample { amount: Some(Money::usd(999)), ..unknown.clone() };
        assert_eq!(verdict(&tx, &cheap, None), ("c3".to_owned(), vec![]));
        let dear = Sample { amount: Some(Money::usd(1000)), ..unknown };
        assert_eq!(verdict(&tx, &dear, None), ("c2".to_owned(), vec![]));
        assert_eq!(verdict(&tx, &sample("water"), None), ("c4 -".to_owned(), vec!["plaid_pfc"]));
    }

    /// DOMAIN-B013.
    fn an_or_that_already_holds_makes_unknown_conditions_moot(db) {
        let mut tx = db.begin().unwrap();
        seed_rules(&mut tx, &[any_of(&[
            &[amount(Some(1000), None)],
            &[name(TextOp::Contains, "coffee")],
        ])]);
        assert_eq!(verdict(&tx, &sample("coffee"), None), ("c1".to_owned(), vec![]));
        assert_eq!(verdict(&tx, &sample("tea"), None), ("c1 -".to_owned(), vec!["amount"]));
    }

    /// DOMAIN-B013.
    fn a_not_condition_on_an_unknown_field_is_unknown_too(db) {
        let mut tx = db.begin().unwrap();
        seed_rules(&mut tx, &[
            Condition::text(RuleField::PlaidPfc, TextOp::NotExact, "TRAVEL").into(),
            Condition::text(RuleField::Account, TextOp::NotContains, "x").into(),
        ]);
        let (outcomes, fields) = verdict(&tx, &sample("coffee"), None);
        assert_eq!((outcomes.as_str(), fields), ("c1 c2 -", vec!["plaid_pfc", "account"]));
    }

    fn a_detailed_plaid_category_has_its_primary_too(db) {
        let mut tx = db.begin().unwrap();
        seed_rules(&mut tx, &[Condition::text(RuleField::PlaidPfc, TextOp::Exact, "FOOD_AND_DRINK").into()]);
        let of = |category: &str| Sample { plaid_category: Some(category.to_owned()), ..sample("x") };
        assert_eq!(verdict(&tx, &of("food_and_drink_coffee"), None).0, "c1");
        assert_eq!(verdict(&tx, &of("FOOD_AND_DRINK"), None).0, "c1");
        assert_eq!(verdict(&tx, &of("TRAVEL_FLIGHTS"), None).0, "-");
    }

    fn a_draft_takes_its_place_among_the_stored_rules(db) {
        let mut tx = db.begin().unwrap();
        let categories = seed_rules(&mut tx, &[
            name(TextOp::Contains, "tea").into(),
            name(TextOp::Contains, "coffee").into(),
        ]);
        let draft = |id, priority| Rule {
            id,
            priority,
            transaction_category_id: categories[0],
            // Judged as if it were on.
            enabled: false,
            ..rule_when(name(TextOp::Contains, "coffee").into())
        };
        // A new one goes after those of its priority.
        assert_eq!(verdict(&tx, &sample("coffee"), Some(&draft(0, 10))).0, "c2");
        assert_eq!(verdict(&tx, &sample("coffee"), Some(&draft(0, 9))).0, "c1*");
        // An edited one replaces the stored one: rule 2 no longer decides.
        let second = tx.rules(true).unwrap()[1].id;
        assert_eq!(verdict(&tx, &sample("coffee"), Some(&draft(second, 10))).0, "c1*");
        let matches = |draft: Option<&Rule>, text: &str| {
            test_sample(&tx, &sample(text), draft).unwrap().draft_matches
        };
        assert_eq!(matches(Some(&draft(0, 10)), "coffee"), Some(true));
        assert_eq!(matches(Some(&draft(0, 10)), "tea"), Some(false));
        assert_eq!(matches(None, "coffee"), None);
        let by_amount = Rule { when: amount(Some(1), None).into(), ..draft(0, 10) };
        assert_eq!(matches(Some(&by_amount), "coffee"), None);
        let broken = Rule { when: name(TextOp::Regex, "(").into(), ..draft(0, 10) };
        rule_err(test_sample(&tx, &sample("coffee"), Some(&broken)));
    }

    fn a_sample_skips_disabled_and_broken_rules(db) {
        let mut tx = db.begin().unwrap();
        seed_rules(&mut tx, &[
            name(TextOp::Contains, "coffee").into(),
            any_of(&[&[name(TextOp::Contains, "coffee")], &[name(TextOp::Regex, "(?<=x)y")]]),
            name(TextOp::Contains, "coffee").into(),
        ]);
        let first = tx.rules(true).unwrap()[0].id;
        tx.set_rule_enabled(first, false).unwrap();
        assert_eq!(verdict(&tx, &sample("coffee"), None).0, "c3");
    }

    /// DOMAIN-B013: with every field given, a sample is judged as that transaction is.
    fn a_complete_sample_agrees_with_classifying(db) {
        let mut tx = db.begin().unwrap();
        let conditions = [
            name(TextOp::Contains, "joe"),
            name(TextOp::NotExact, "trader joe's"),
            Condition::text(RuleField::Merchant, TextOp::Regex, "^trader"),
            Condition::text(RuleField::PlaidPfc, TextOp::Exact, "food_and_drink"),
            Condition::text(RuleField::PlaidPfc, TextOp::NotContains, "groceries"),
            Condition::text(RuleField::Account, TextOp::NotExact, "plaid checking"),
            amount(Some(1000), Some(1000)),
            amount(None, Some(999)),
        ];
        let (_, category) = seed_category(&mut tx, "c");
        let t = Transaction { name: "Trader Joe's".to_owned(), ..purchase() };
        let whole = Sample {
            text: "Trader Joe's".to_owned(),
            amount: Some(t.spend()),
            account: Some("Plaid Checking".to_owned()),
            plaid_category: t.pfc_detailed.clone(),
        };
        for a in &conditions {
            for b in &conditions {
                for when in [any_of(&[&[a.clone(), b.clone()]]), any_of(&[from_ref(a), from_ref(b)])] {
                    let draft = Rule { id: 0, transaction_category_id: category.id, ..rule_when(when) };
                    let found = test_sample(&tx, &whole, Some(&draft)).unwrap();
                    assert_eq!(found.draft_matches, Some(matches(&draft, &t)), "{:?}", draft.when);
                }
            }
        }
    }
}
