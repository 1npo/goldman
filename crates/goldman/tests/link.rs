//! What Link reports, read from the JSON the browser sends.

use goldman::server::link::{metadata_accounts, metadata_institution, token_accounts};
use goldman::services::plaid::AccountInfo;
use serde_json::json;

#[test]
fn accounts_come_from_the_ones_with_a_string_id() {
    let metadata = json!({"accounts": [
        {"id": "a-1", "name": "Checking", "mask": "1111", "type": "depository", "subtype": "checking"},
        {"id": 7, "name": "Bad id"},
        {"name": "No id"},
        "not an object",
    ]});

    let accounts = metadata_accounts(&metadata);

    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].account_id, "a-1");
    assert_eq!(accounts[0].name.as_deref(), Some("Checking"));
    assert_eq!(accounts[0].mask.as_deref(), Some("1111"));
    assert_eq!(accounts[0].kind.as_deref(), Some("depository"));
    assert_eq!(accounts[0].subtype.as_deref(), Some("checking"));
}

#[test]
fn empty_strings_count_as_missing() {
    let metadata = json!({"accounts": [{"id": "a-1", "name": "", "mask": null}]});

    let accounts = metadata_accounts(&metadata);

    assert_eq!(accounts[0].name, None);
    assert_eq!(accounts[0].mask, None);
}

#[test]
fn metadata_without_accounts_has_none() {
    assert!(metadata_accounts(&json!({})).is_empty());
    assert!(metadata_accounts(&json!({"accounts": "x"})).is_empty());
    assert!(metadata_accounts(&json!(null)).is_empty());
}

#[test]
fn the_institution_is_read_when_it_is_an_object() {
    let metadata = json!({"institution": {"institution_id": "ins_1", "name": "Bank"}});

    assert_eq!(
        metadata_institution(&metadata),
        (Some("ins_1".to_owned()), Some("Bank".to_owned()))
    );
    assert_eq!(
        metadata_institution(&json!({"institution": "x"})),
        (None, None)
    );
    assert_eq!(metadata_institution(&json!({})), (None, None));
}

#[test]
fn plaids_accounts_become_token_accounts() {
    let info = AccountInfo {
        account_id: "a-1".to_owned(),
        name: "Checking".to_owned(),
        official_name: Some("Official".to_owned()),
        mask: Some("1111".to_owned()),
        kind: "depository".to_owned(),
        subtype: None,
        current_balance: None,
        available_balance: None,
        credit_limit: None,
    };

    let accounts = token_accounts(&[info]);

    assert_eq!(accounts[0].account_id, "a-1");
    assert_eq!(accounts[0].name.as_deref(), Some("Checking"));
    assert_eq!(accounts[0].official_name.as_deref(), Some("Official"));
    assert_eq!(accounts[0].kind.as_deref(), Some("depository"));
    assert_eq!(accounts[0].subtype, None);
}
