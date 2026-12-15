//! Parsing Plaid webhooks and deciding what they ask for.

use std::collections::BTreeMap;

use goldman::domain::ItemStatus;
use goldman::domain::webhooks::{Action, Webhook, action_for, parse_webhook};
use serde_json::json;

fn attributes(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn webhook(kind: &str, code: &str, error_code: Option<&str>) -> Webhook {
    Webhook {
        webhook_type: kind.to_owned(),
        webhook_code: code.to_owned(),
        item_id: Some("item-1".to_owned()),
        environment: Some("sandbox".to_owned()),
        error_code: error_code.map(str::to_owned),
    }
}

#[test]
fn reads_the_fields_from_the_attributes() {
    let attributes = attributes(&[
        ("webhook_type", "TRANSACTIONS"),
        ("webhook_code", "SYNC_UPDATES_AVAILABLE"),
        ("item_id", "item-1"),
        ("environment", "sandbox"),
    ]);

    let parsed = parse_webhook(&attributes, b"{}").unwrap();

    assert_eq!(
        parsed,
        webhook("TRANSACTIONS", "SYNC_UPDATES_AVAILABLE", None)
    );
    assert_eq!(parsed.to_string(), "TRANSACTIONS/SYNC_UPDATES_AVAILABLE");
}

#[test]
fn the_body_fills_what_the_attributes_lack_and_loses_to_them() {
    let body = json!({
        "webhook_type": "ITEM", "webhook_code": "ERROR", "item_id": "other",
        "environment": "sandbox",
        "error": {"error_code": "ITEM_LOGIN_REQUIRED", "error_message": "x"},
    })
    .to_string();

    let parsed = parse_webhook(&attributes(&[("item_id", "item-1")]), body.as_bytes()).unwrap();

    assert_eq!(
        parsed,
        webhook("ITEM", "ERROR", Some("ITEM_LOGIN_REQUIRED"))
    );
}

#[test]
fn an_unreadable_body_leaves_the_attributes() {
    let attributes = attributes(&[
        ("webhook_type", "TRANSACTIONS"),
        ("webhook_code", "DEFAULT_UPDATE"),
    ]);
    for body in [
        &b"not json"[..],
        b"[1, 2]",
        b"{\"webhook_type\": \"\xe9\"",
        b"",
    ] {
        let parsed = parse_webhook(&attributes, body).unwrap();

        assert_eq!(parsed.item_id, None);
        assert_eq!(parsed.environment, None);
    }
}

#[test]
fn a_message_without_a_type_and_code_is_not_a_webhook() {
    for body in [
        json!({}),
        json!({"webhook_type": "ITEM"}),
        json!({"webhook_type": "ITEM", "webhook_code": 3}),
    ] {
        let parsed = parse_webhook(&BTreeMap::new(), body.to_string().as_bytes());

        assert_eq!(parsed, None, "{body}");
    }
}

#[test]
fn an_error_that_is_not_an_object_has_no_code() {
    let body = json!({"webhook_type": "ITEM", "webhook_code": "ERROR", "error": "oops"});

    let parsed = parse_webhook(&BTreeMap::new(), body.to_string().as_bytes()).unwrap();

    assert_eq!(parsed.error_code, None);
}

#[test]
fn every_transactions_webhook_syncs() {
    for code in [
        "SYNC_UPDATES_AVAILABLE",
        "DEFAULT_UPDATE",
        "INITIAL_UPDATE",
        "HISTORICAL_UPDATE",
        "TRANSACTIONS_REMOVED",
    ] {
        assert_eq!(
            action_for(&webhook("TRANSACTIONS", code, None)),
            Action::SyncItem
        );
    }
}

#[test]
fn item_webhooks_that_change_the_status() {
    let cases = [
        (
            "ERROR",
            Some("ITEM_LOGIN_REQUIRED"),
            ItemStatus::LoginRequired,
            Some("ITEM_LOGIN_REQUIRED"),
        ),
        (
            "PENDING_DISCONNECT",
            None,
            ItemStatus::PendingDisconnect,
            Some("PENDING_DISCONNECT"),
        ),
        (
            "PENDING_EXPIRATION",
            None,
            ItemStatus::PendingDisconnect,
            Some("PENDING_EXPIRATION"),
        ),
        ("LOGIN_REPAIRED", None, ItemStatus::Ok, None),
    ];
    for (code, error_code, status, recorded) in cases {
        assert_eq!(
            action_for(&webhook("ITEM", code, error_code)),
            Action::SetItemStatus {
                status,
                error_code: recorded.map(str::to_owned),
            }
        );
    }
}

#[test]
fn other_webhooks_are_ignored_and_most_item_ones_warn() {
    let warns = |kind, code, error_code| match action_for(&webhook(kind, code, error_code)) {
        Action::Ignore { warn, .. } => warn,
        other => panic!("{other:?}"),
    };

    assert!(!warns("ITEM", "WEBHOOK_UPDATE_ACKNOWLEDGED", None));
    assert!(!warns("HOLDINGS", "DEFAULT_UPDATE", None));
    assert!(warns("ITEM", "ERROR", Some("INSTITUTION_DOWN")));
    assert!(warns("ITEM", "ERROR", None));
    assert!(warns("ITEM", "USER_PERMISSION_REVOKED", None));
    assert!(warns("ITEM", "NEW_ACCOUNTS_AVAILABLE", None));
    assert!(warns("ITEM", "SOMETHING_NEW", None));
}
