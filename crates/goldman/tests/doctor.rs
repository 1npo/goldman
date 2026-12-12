//! The doctor's checks, over facts handed to them.

mod support;

use goldman::doctor::*;
use goldman::domain::{ItemSource, ItemStatus};
use goldman::secrets::SecretName;
use support::item;

#[test]
fn a_missing_config_file_is_a_warning() {
    assert_eq!(check_config("/c.toml", true).status, Status::Ok);
    assert_eq!(check_config("/c.toml", false).status, Status::Warn);
}

#[test]
fn only_plaids_secrets_are_required() {
    let checks = check_secrets(|_| false);

    let failed: Vec<&str> = checks
        .iter()
        .filter(|c| c.status == Status::Fail)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(failed, ["plaid-client-id", "plaid-secret"]);
    assert_eq!(checks.len(), SecretName::ALL.len());
    assert!(checks.iter().all(|c| c.status != Status::Ok));
}

#[test]
fn a_secret_that_is_set_says_so_without_its_value() {
    let checks = check_secrets(|_| true);

    assert!(
        checks
            .iter()
            .all(|c| c.status == Status::Ok && c.detail == "is set")
    );
}

#[test]
fn the_token_store_is_ok_with_items_warns_when_empty_and_fails_when_unreadable() {
    assert_eq!(check_tokens(Ok(2), "pass", "sandbox").status, Status::Ok);
    assert_eq!(check_tokens(Ok(0), "pass", "sandbox").status, Status::Warn);
    let failed = check_tokens(Err("locked".to_owned()), "pass", "sandbox");
    assert_eq!(
        (failed.status, failed.detail.as_str()),
        (Status::Fail, "locked")
    );
}

#[test]
fn the_database_check_names_the_file() {
    assert_eq!(check_database(Ok(()), "/x.db").status, Status::Ok);
    let failed = check_database(Err("busy".to_owned()), "/x.db");
    assert_eq!(failed.status, Status::Fail);
    assert!(failed.detail.contains("/x.db") && failed.detail.contains("busy"));
}

#[test]
fn items_that_need_attention_are_named() {
    let mut bad = item("item-2");
    bad.status = ItemStatus::LoginRequired;

    let check = check_items(&[item("item-1"), bad]);

    assert_eq!(check.status, Status::Warn);
    assert_eq!(
        check.detail,
        "needs attention: First Platypus Bank (login_required)"
    );
}

#[test]
fn removed_and_amazon_items_are_not_counted() {
    let mut removed = item("item-1");
    removed.status = ItemStatus::Removed;
    let mut amazon = item("item-2");
    amazon.source = ItemSource::Amazon;

    assert_eq!(check_items(&[removed, amazon]).status, Status::Warn);
    assert_eq!(check_items(&[item("item-3")]).detail, "1 Item(s), all ok");
}

#[test]
fn a_service_that_is_not_set_up_is_skipped() {
    let check = check_service("smtp", None, "no host");

    assert_eq!(
        (check.status, check.detail.as_str()),
        (Status::Skip, "no host")
    );
    assert_eq!(
        check_service("smtp", Some(Ok("ok".to_owned())), "").status,
        Status::Ok
    );
    assert_eq!(
        check_service("smtp", Some(Err("no".to_owned())), "").status,
        Status::Fail
    );
}

#[test]
fn only_a_failure_fails_the_run() {
    let ok = Check::new("a", Status::Ok, "");
    let warn = Check::new("b", Status::Warn, "");
    let skip = Check::new("c", Status::Skip, "");
    let fail = Check::new("d", Status::Fail, "");

    assert!(all_passed(&[ok.clone(), warn, skip]));
    assert!(!all_passed(&[ok, fail]));
}

#[test]
fn a_check_prints_as_one_aligned_line() {
    assert_eq!(
        Check::new("config", Status::Ok, "/c.toml").to_string(),
        "OK    config: /c.toml"
    );
    assert_eq!(
        Check::new("smtp", Status::Fail, "down").to_string(),
        "FAIL  smtp: down"
    );
}
