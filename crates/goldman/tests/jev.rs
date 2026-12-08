//! The Jev client, against a localhost server.

#[path = "support/mock_http.rs"]
mod mock_http;
mod support;

use std::time::Duration;

use goldman::domain::TransactionCategory;
use goldman::domain::classify::{Classifier, ClassifierAnswer, ClassifierError};
use goldman::secrets::Secret;
use goldman::services::jev::JevClient;
use mock_http::{MockServer, Reply};
use serde_json::{Value, json};
use support::*;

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

fn client(server: &MockServer) -> JevClient {
    JevClient::new(Secret::new("test-key".to_owned()))
        .with_base_url(&server.url)
        .with_backoff(Duration::ZERO)
}

fn answering(choice: &str) -> Reply {
    Reply::json(&json!({
        "model": "jev-test",
        "answers": {"category": {"type": "choice", "choice": choice, "confidence": 0.93}},
        "usage": {"input_tokens": 1, "output_tokens": 1},
    }))
}

fn ask(server: &MockServer) -> Result<ClassifierAnswer, ClassifierError> {
    let txn = txn("txn-1", "12.60", day(2026, 11, 20));
    client(server).classify(&txn, &categories(), &account("acct-1", "item-1"))
}

fn sent_state(server: &MockServer) -> Value {
    server.only(PATH).json()["state"].clone()
}

#[test]
fn returns_the_category_the_model_picked() {
    let server = MockServer::start();
    server.reply(PATH, [answering("utility-electric")]);

    assert_eq!(
        ask(&server).unwrap(),
        ClassifierAnswer {
            transaction_category_id: 1,
            confidence: 0.93,
            model: Some("jev-test".to_owned()),
        }
    );
}

#[test]
fn asks_one_choice_among_the_category_names_with_the_key_as_a_bearer_token() {
    let server = MockServer::start();
    server.reply(PATH, [answering("dining")]);

    ask(&server).unwrap();

    let request = server.only(PATH);
    assert_eq!(request.method, "POST");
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
    let server = MockServer::start();
    server.reply(PATH, [answering("dining")]);

    ask(&server).unwrap();

    assert_eq!(
        sent_state(&server),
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
    let server = MockServer::start();
    server.reply(PATH, [answering("dining")]);
    let mut refund = txn("txn-1", "12.40", day(2026, 11, 20));
    refund.amount = -refund.amount;
    refund.merchant_name = None;
    refund.pfc_primary = Some(String::new());
    refund.pfc_detailed = None;
    let mut account = account("acct-1", "item-1");
    account.subtype = None;

    client(&server)
        .classify(&refund, &categories(), &account)
        .unwrap();

    assert_eq!(
        sent_state(&server),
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
    let server = MockServer::start();
    server.reply(PATH, [answering("Gambling")]);

    let error = ask(&server).unwrap_err();

    assert!(error.message.contains("unknown category"), "{error}");
    assert!(!error.transient);
}

#[test]
fn no_categories_is_an_error_without_calling_jev() {
    let server = MockServer::start();

    let error = client(&server)
        .classify(
            &txn("txn-1", "1.00", day(2026, 11, 20)),
            &[],
            &account("acct-1", "item-1"),
        )
        .unwrap_err();

    assert!(error.message.contains("categories"), "{error}");
    assert!(server.received().is_empty());
}

#[test]
fn a_rejected_key_is_blamed_without_echoing_it_and_not_retried() {
    for status in [401, 403] {
        let server = MockServer::start();
        server.reply(
            PATH,
            [Reply::status(status, r#"{"detail": "bad key test-key"}"#)],
        );

        let error = ask(&server).unwrap_err();

        assert_eq!(error.message, "The TypeSafe API key was rejected");
        assert!(!error.transient);
        assert_eq!(server.received().len(), 1);
    }
}

#[test]
fn a_bad_request_is_permanent_and_says_why() {
    let server = MockServer::start();
    server.reply(PATH, [Reply::status(400, r#"{"detail": "no such model"}"#)]);

    let error = ask(&server).unwrap_err();

    assert_eq!(
        error.message,
        "Jev request failed (HTTP 400): no such model"
    );
    assert!(!error.transient);
    assert_eq!(server.received().len(), 1);
}

#[test]
fn rate_limits_and_server_errors_are_retried_twice_then_transient() {
    for status in [408, 429, 500, 503] {
        let server = MockServer::start();
        server.reply(PATH, [Reply::status(status, "busy")]);

        let error = ask(&server).unwrap_err();

        assert!(error.transient, "{status}: {error}");
        assert_eq!(server.received().len(), 3, "{status}");
    }
}

#[test]
fn a_retry_that_succeeds_is_the_answer() {
    let server = MockServer::start();
    server.reply(PATH, [Reply::status(502, "busy"), answering("dining")]);

    assert_eq!(ask(&server).unwrap().transaction_category_id, 2);
}

#[test]
fn a_wait_longer_than_the_retry_budget_gives_up_at_once() {
    let server = MockServer::start();
    server.reply(
        PATH,
        [Reply::status(429, "slow down").header("retry-after", "3600")],
    );

    assert!(ask(&server).unwrap_err().transient);
    assert_eq!(server.received().len(), 1);
}

#[test]
fn an_unreadable_answer_is_transient() {
    let server = MockServer::start();
    server.reply(PATH, [Reply::status(200, r#"{"model": "jev-test"}"#)]);

    let error = ask(&server).unwrap_err();

    assert!(error.transient, "{error}");
}

#[test]
fn no_connection_is_transient() {
    // Nothing listens on port 1.
    let client = JevClient::new(Secret::new("test-key".to_owned()))
        .with_base_url("http://127.0.0.1:1")
        .with_backoff(Duration::ZERO);

    let error = client
        .classify(
            &txn("txn-1", "1.00", day(2026, 11, 20)),
            &categories(),
            &account("acct-1", "item-1"),
        )
        .unwrap_err();

    assert!(error.transient, "{error}");
}
