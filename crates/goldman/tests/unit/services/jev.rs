//! The Jev client over an in-memory transport, with a clock that waiting moves forward,
//! so retries cost no time and their waits can be read back.

use std::sync::Arc;
use std::time::Duration;

use goldman::domain::classify::{Classifier, ClassifierAnswer, ClassifierError};
use goldman::domain::{FixedClock, TransactionCategory};
use goldman::secrets::Secret;
use goldman::services::jev::JevClient;
use goldman::system::NetworkError;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::fakes::FakeSleeper;
use crate::fakes::http::{FakeHttp, Reply};
use crate::support::*;

const PATH: &str = "/v1/systemone";

fn categories() -> Vec<TransactionCategory> {
    let category = |id, name: &str, description: Option<&str>| TransactionCategory {
        id,
        description: description.map(str::to_owned),
        ..TransactionCategory::new(name, 9)
    };
    vec![
        category(1, "utility-electric", Some("Power bills")),
        category(2, "dining", None),
    ]
}

struct Rig {
    server: Arc<FakeHttp>,
    sleeper: Arc<FakeSleeper>,
    client: JevClient,
}

fn rig() -> Rig {
    let server = FakeHttp::start();
    let clock = Arc::new(FixedClock::new(t0(), TimeZone::UTC));
    let sleeper = Arc::new(FakeSleeper::new(clock.clone()));
    let client = JevClient::with_system(
        Secret::new("test-key".to_owned()),
        server.clone(),
        clock,
        sleeper.clone(),
    )
    .with_base_url(&server.url);
    Rig {
        server,
        sleeper,
        client,
    }
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn answering(choice: &str) -> Reply {
    Reply::json(&json!({
        "model": "jev-test",
        "answers": {"category": {"type": "choice", "choice": choice, "confidence": 0.93}},
        "usage": {"input_tokens": 1, "output_tokens": 1},
    }))
}

fn ask(rig: &Rig) -> Result<ClassifierAnswer, ClassifierError> {
    let txn = txn("txn-1", "12.60", day(2026, 11, 20));
    rig.client
        .classify(&txn, &categories(), &account("acct-1", "item-1"))
}

fn sent_state(server: &FakeHttp) -> Value {
    server.only(PATH).json()["state"].clone()
}

#[test]
fn returns_the_category_the_model_picked() {
    let rig = rig();
    let server = &rig.server;
    server.reply(PATH, [answering("utility-electric")]);

    assert_eq!(
        ask(&rig).unwrap(),
        ClassifierAnswer {
            transaction_category_id: 1,
            confidence: 0.93,
            model: Some("jev-test".to_owned()),
        }
    );
}

#[test]
fn asks_one_choice_among_the_category_names_with_the_key_as_a_bearer_token() {
    let rig = rig();
    let server = &rig.server;
    server.reply(PATH, [answering("dining")]);

    ask(&rig).unwrap();

    let request = server.only(PATH);
    assert_eq!(request.headers["authorization"], "Bearer test-key");
    let body = request.json();
    assert_eq!(body["model"], "jev-latest");
    assert_eq!(
        body["questions"],
        json!({"category": {
            "type": "choice",
            "instructions": "Pick the transaction category that best fits this bank \
                             transaction. Money going out is spending; money coming in is \
                             income or a refund.",
            "criteria": {"utility-electric": "Power bills", "dining": null},
        }})
    );
}

#[test]
fn describes_the_transaction_with_whole_dollars_and_no_ids_or_dates() {
    let rig = rig();
    let server = &rig.server;
    server.reply(PATH, [answering("dining")]);

    ask(&rig).unwrap();

    assert_eq!(
        sent_state(server),
        json!({
            "merchant": "Trader Joe's",
            "name": "TRADER JOES #123",
            "direction": "spend",
            "amount_usd": "13",
            "plaid_category": "FOOD_AND_DRINK / FOOD_AND_DRINK_GROCERIES",
            "account_type": "depository / checking",
        })
    );
}

#[test]
fn marks_money_in_and_leaves_out_what_plaid_left_empty() {
    let rig = rig();
    let server = &rig.server;
    server.reply(PATH, [answering("dining")]);
    let mut refund = txn("txn-1", "12.40", day(2026, 11, 20));
    refund.amount = -refund.amount;
    refund.merchant_name = None;
    refund.pfc_primary = Some(String::new());
    refund.pfc_detailed = None;
    let mut account = account("acct-1", "item-1");
    account.subtype = None;

    rig.client
        .classify(&refund, &categories(), &account)
        .unwrap();

    assert_eq!(
        sent_state(server),
        json!({
            "name": "TRADER JOES #123",
            "direction": "income or refund",
            "amount_usd": "12",
            "account_type": "depository",
        })
    );
}

#[test]
fn an_unknown_choice_is_a_permanent_error() {
    let rig = rig();
    let server = &rig.server;
    server.reply(PATH, [answering("Gambling")]);

    let error = ask(&rig).unwrap_err();

    assert!(error.message.contains("unknown category"), "{error}");
    assert!(!error.transient);
}

#[test]
fn no_categories_is_an_error_without_calling_jev() {
    let rig = rig();
    let server = &rig.server;

    let error = rig
        .client
        .classify(
            &txn("txn-1", "1.00", day(2026, 11, 20)),
            &[],
            &account("acct-1", "item-1"),
        )
        .unwrap_err();

    assert!(error.message.contains("categories"), "{error}");
    assert!(server.received().is_empty());
}

/// SERVICES-B003.
#[test]
fn a_rejected_key_is_blamed_without_echoing_it_and_not_retried() {
    for status in [401, 403] {
        let rig = rig();
        let server = &rig.server;
        server.reply(
            PATH,
            [Reply::status(status, r#"{"detail": "bad key test-key"}"#)],
        );

        let error = ask(&rig).unwrap_err();

        assert_eq!(
            error.message,
            "The decision model rejected the typesafe-api-key secret"
        );
        assert!(!error.transient);
        assert_eq!(server.received().len(), 1);
    }
}

#[test]
fn a_bad_request_is_permanent_and_says_why() {
    let rig = rig();
    let server = &rig.server;
    server.reply(PATH, [Reply::status(400, r#"{"detail": "no such model"}"#)]);

    let error = ask(&rig).unwrap_err();

    assert_eq!(
        error.message,
        "Request to decision model failed: HTTP 400: no such model"
    );
    assert!(!error.transient);
    assert_eq!(server.received().len(), 1);
}

#[test]
fn timeouts_and_server_errors_are_retried_twice_then_transient() {
    for status in [408, 500, 503] {
        let rig = rig();
        let server = &rig.server;
        server.reply(PATH, [Reply::status(status, "busy")]);

        let error = ask(&rig).unwrap_err();

        assert!(error.transient, "{status}: {error}");
        assert_eq!(server.received().len(), 3, "{status}");
    }
}

#[test]
fn the_wait_between_retries_starts_at_half_a_second_and_doubles() {
    let rig = rig();
    rig.server.reply(PATH, [Reply::status(503, "busy")]);

    ask(&rig).unwrap_err();

    assert_eq!(
        rig.sleeper.slept(),
        [Duration::from_millis(500), Duration::from_secs(1)]
    );
}

#[test]
fn a_wait_the_server_asks_for_replaces_the_backoff() {
    let rig = rig();
    rig.server.reply(
        PATH,
        [
            Reply::status(429, "slow down").header("retry-after", "2"),
            Reply::status(429, "slow down").header("Retry-After-Ms", "250"),
            answering("dining"),
        ],
    );

    ask(&rig).unwrap();

    assert_eq!(
        rig.sleeper.slept(),
        [seconds(2), Duration::from_millis(250)]
    );
}

#[test]
fn throttled_requests_are_retried_six_times_with_a_capped_backoff() {
    for status in [429, 529] {
        let rig = rig();
        rig.server.reply(PATH, [Reply::status(status, "slow down")]);

        assert!(ask(&rig).unwrap_err().transient, "{status}");

        assert_eq!(rig.server.received().len(), 7, "{status}");
        assert_eq!(
            rig.sleeper.slept(),
            [500, 1000, 2000, 4000, 8000, 10000].map(Duration::from_millis),
            "{status}"
        );
    }
}

#[test]
fn after_a_throttle_the_next_requests_are_spaced_out_until_successes_close_the_gap() {
    let rig = rig();
    rig.server.reply(
        PATH,
        [
            Reply::status(429, "slow down").header("retry-after", "1"),
            answering("dining"),
        ],
    );

    ask(&rig).unwrap();
    ask(&rig).unwrap();
    ask(&rig).unwrap();

    // The pause itself, then a turn each: the retry took the first (250 ms spacing),
    // and each success shrinks the spacing by a tenth.
    assert_eq!(
        rig.sleeper.slept(),
        [1000, 250, 225].map(Duration::from_millis)
    );
}

#[test]
fn requests_start_no_closer_together_than_the_spacing() {
    let mut rig = rig();
    rig.client = rig.client.with_spacing(Duration::from_millis(15));
    rig.server.reply(PATH, [answering("dining")]);

    ask(&rig).unwrap();
    ask(&rig).unwrap();

    assert_eq!(rig.sleeper.slept(), [Duration::from_millis(15)]);
}

#[test]
fn retries_stop_when_the_next_wait_would_pass_the_throttle_budget() {
    let rig = rig();
    rig.server.reply(
        PATH,
        [Reply::status(429, "slow down").header("retry-after", "20")],
    );

    let error = ask(&rig).unwrap_err();

    assert!(error.transient);
    assert_eq!(rig.sleeper.slept(), [seconds(20); 5]);
    assert_eq!(rig.server.received().len(), 6);
}

#[test]
fn a_retry_that_succeeds_is_the_answer() {
    let rig = rig();
    let server = &rig.server;
    server.reply(PATH, [Reply::status(502, "busy"), answering("dining")]);

    assert_eq!(ask(&rig).unwrap().transaction_category_id, 2);
}

#[test]
fn a_wait_longer_than_the_retry_budget_gives_up_at_once() {
    let rig = rig();
    let server = &rig.server;
    server.reply(
        PATH,
        [Reply::status(429, "slow down").header("retry-after", "3600")],
    );

    assert!(ask(&rig).unwrap_err().transient);
    assert_eq!(server.received().len(), 1);
}

#[test]
fn an_unreadable_answer_is_transient() {
    let rig = rig();
    let server = &rig.server;
    server.reply(PATH, [Reply::status(200, r#"{"model": "jev-test"}"#)]);

    let error = ask(&rig).unwrap_err();

    assert!(error.transient, "{error}");
}

#[test]
fn no_connection_is_transient_and_retried() {
    let rig = rig();
    rig.server.fail_with(NetworkError {
        connect: true,
        ..NetworkError::default()
    });

    let error = ask(&rig).unwrap_err();

    assert!(error.transient, "{error}");
    assert_eq!(
        error.message,
        "Request to decision model failed: network error (could not connect)"
    );
    assert_eq!(rig.server.received().len(), 3);
}

#[test]
fn a_timeout_is_named() {
    let rig = rig();
    rig.server.fail_with(NetworkError {
        timed_out: true,
        ..NetworkError::default()
    });

    let error = ask(&rig).unwrap_err();

    assert_eq!(
        error.message,
        "Request to decision model failed: network error (timed out)"
    );
}
