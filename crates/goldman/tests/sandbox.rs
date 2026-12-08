//! Calls the real Plaid sandbox, Jev, and Pub/Sub. Opt-in:
//! `cargo test --test sandbox -- --ignored`.
//!
//! Credentials come from the environment (`PLAID_CLIENT_ID` and `PLAID_SECRET`, the
//! sandbox secret; `TYPESAFE_API_KEY`; `GCP_HOME_KEY`). A test whose variables are
//! unset says so and passes.

mod support;

use std::time::{Duration, Instant};

use goldman::config::{Env, PlaidEnvironment};
use goldman::domain::TransactionCategory;
use goldman::domain::classify::Classifier;
use goldman::secrets::Secret;
use goldman::services::jev::JevClient;
use goldman::services::plaid::{Plaid, PlaidClient, PlaidSettings, host};
use goldman::services::pubsub::{MessageSource, PubSubClient};
use serde_json::{Value, json};
use support::*;

/// The values of `names`, or None (saying which is missing).
fn variables<const N: usize>(names: [&str; N]) -> Option<[String; N]> {
    let env = Env::from_process();
    let values = names.map(|name| env.get(name).unwrap_or_default().to_owned());
    match names.iter().zip(&values).find(|(_, v)| v.is_empty()) {
        Some((name, _)) => {
            eprintln!("skipped: {name} is not set");
            None
        }
        None => Some(values),
    }
}

fn plaid() -> Option<(PlaidClient, [String; 2])> {
    let keys = variables(["PLAID_CLIENT_ID", "PLAID_SECRET"])?;
    let settings = PlaidSettings {
        environment: PlaidEnvironment::Sandbox,
        country_codes: vec!["US".to_owned()],
        days_requested: 730,
        webhook_url: String::new(),
    };
    let [id, secret] = keys.clone().map(Secret::new);
    Some((PlaidClient::new(settings, id, secret), keys))
}

/// A new sandbox Item's public token. goldman has no use for this endpoint, so the
/// test calls it itself.
fn public_token([client_id, secret]: &[String; 2]) -> String {
    let url = format!(
        "{}/sandbox/public_token/create",
        host(PlaidEnvironment::Sandbox)
    );
    let response: Value = reqwest::blocking::Client::new()
        .post(url)
        .json(&json!({
            "client_id": client_id,
            "secret": secret,
            "institution_id": "ins_109508",
            "initial_products": ["transactions"],
            "options": {"override_username": "user_transactions_dynamic",
                        "override_password": "any"},
        }))
        .send()
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .unwrap();
    response["public_token"].as_str().unwrap().to_owned()
}

#[test]
#[ignore = "calls the Plaid sandbox"]
fn plaid_creates_a_sandbox_link_token() {
    let Some((plaid, _)) = plaid() else { return };

    let token = plaid
        .create_link_token("goldman-sandbox-test", None)
        .unwrap();

    assert!(token.starts_with("link-sandbox-"), "{token}");
}

#[test]
#[ignore = "calls the Plaid sandbox"]
fn plaid_syncs_a_new_sandbox_item() {
    let Some((plaid, keys)) = plaid() else { return };
    let (_, token) = plaid.exchange_public_token(&public_token(&keys)).unwrap();

    // Plaid takes a while to produce a new Item's transactions.
    let deadline = Instant::now() + Duration::from_mins(1);
    let added = loop {
        let mut added = Vec::new();
        let mut cursor = None;
        loop {
            let page = plaid.sync_transactions(&token, cursor.as_deref()).unwrap();
            added.extend(page.added);
            cursor = Some(page.next_cursor);
            if !page.has_more {
                break;
            }
        }
        if !added.is_empty() || Instant::now() > deadline {
            break added;
        }
        std::thread::sleep(Duration::from_secs(2));
    };
    let accounts = plaid.get_accounts(&token);
    let refreshed = plaid.refresh_transactions(&token);
    plaid.remove_item(&token).unwrap();

    assert!(added.iter().any(|t| t.amount.cents() < 0), "no purchases");
    assert!(!accounts.unwrap().is_empty());
    refreshed.unwrap();
}

#[test]
#[ignore = "calls the Jev API"]
fn jev_classifies_a_grocery_purchase() {
    let Some([key]) = variables(["TYPESAFE_API_KEY"]) else {
        return;
    };
    let category = |id, name: &str, description: &str| TransactionCategory {
        id,
        description: Some(description.to_owned()),
        ..TransactionCategory::new(name, id)
    };
    let categories = [
        category(1, "groceries", "Supermarkets and food stores"),
        category(2, "dining", "Restaurants, bars, and coffee shops"),
        category(3, "transport", "Fuel, transit, and rideshare"),
    ];
    let purchase = txn("txn-1", "42.00", day(2026, 11, 20));

    let answer = JevClient::new(Secret::new(key))
        .classify(&purchase, &categories, &account("acct-1", "item-1"))
        .unwrap();

    assert!((1..=3).contains(&answer.transaction_category_id));
    assert!((0.0..=1.0).contains(&answer.confidence));
}

/// Nothing is acked: a message pulled here is handed straight back for redelivery.
#[test]
#[ignore = "reads the real Pub/Sub subscription"]
fn pubsub_reaches_the_subscription() {
    let Some([key]) = variables(["GCP_HOME_KEY"]) else {
        return;
    };
    let source = PubSubClient::new(
        "goldman-plaid",
        Some(&Secret::new(key)),
        &Env::from_process(),
    )
    .unwrap();

    source.check().unwrap();
    let messages = source.pull(1, Duration::from_secs(5)).unwrap();
    let ids: Vec<&str> = messages.iter().map(|m| m.ack_id.as_str()).collect();
    source.extend(&ids, 0).unwrap();
}
