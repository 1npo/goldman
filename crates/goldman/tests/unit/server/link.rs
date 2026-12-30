//! What Link reports, read from the JSON the browser sends.

use goldman::domain::Account;
use goldman::server::link::{metadata_accounts, metadata_institution, takeovers, token_accounts};
use goldman::services::plaid::AccountInfo;
use goldman::services::tokens::{Resume, TokenAccount};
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

mod account_takeovers {
    use super::*;

    fn new(account_id: &str, name: &str, mask: &str) -> TokenAccount {
        TokenAccount {
            account_id: account_id.to_owned(),
            name: Some(name.to_owned()),
            mask: Some(mask.to_owned()),
            kind: Some("depository".to_owned()),
            subtype: Some("checking".to_owned()),
            official_name: None,
        }
    }

    fn old(account_id: &str, item_id: &str, name: &str, mask: &str) -> Account {
        Account {
            name: name.to_owned(),
            mask: Some(mask.to_owned()),
            ..crate::support::account(account_id, item_id)
        }
    }

    fn retired(account: Account) -> Account {
        Account {
            retired_at: Some(crate::support::t0()),
            ..account
        }
    }

    /// The `(new, old)` pairs, and the ids of the new accounts left alone.
    fn run(new: &[TokenAccount], old: &[Account]) -> (Vec<(String, String)>, Vec<String>) {
        let (resumes, unmatched) = takeovers(new, old);
        let pairs = resumes
            .into_iter()
            .map(|r: Resume| (r.account_id, r.takes_over))
            .collect();
        let unmatched = unmatched
            .into_iter()
            .map(|a| a.account_id.clone())
            .collect();
        (pairs, unmatched)
    }

    fn pair(new: &str, old: &str) -> (String, String) {
        (new.to_owned(), old.to_owned())
    }

    #[test]
    fn the_one_account_alike_in_type_subtype_mask_and_name_is_taken_over() {
        let found = run(
            &[new("n-1", "Checking", "1111")],
            &[
                old("o-1", "gone", "Checking", "1111"),
                old("o-2", "gone", "Saving", "2222"),
            ],
        );

        assert_eq!(found, (vec![pair("n-1", "o-1")], vec![]));
    }

    #[test]
    fn a_different_name_mask_type_or_subtype_is_left_alone() {
        let same = || old("o-1", "gone", "Checking", "1111");
        for other in [
            Account {
                name: "Everyday".to_owned(),
                ..same()
            },
            Account {
                mask: Some("9999".to_owned()),
                ..same()
            },
            Account {
                mask: None,
                ..same()
            },
            Account {
                kind: "credit".to_owned(),
                ..same()
            },
            Account {
                subtype: Some("savings".to_owned()),
                ..same()
            },
        ] {
            let found = run(
                &[new("n-1", "Checking", "1111")],
                std::slice::from_ref(&other),
            );

            assert_eq!(found, (vec![], vec!["n-1".to_owned()]), "{other:?}");
        }
    }

    #[test]
    fn a_missing_mask_and_an_empty_one_are_the_same() {
        let account = TokenAccount {
            mask: None,
            ..new("n-1", "Checking", "")
        };

        let found = run(&[account], &[old("o-1", "gone", "Checking", "")]);

        assert_eq!(found, (vec![pair("n-1", "o-1")], vec![]));
    }

    #[test]
    fn two_accounts_that_match_leave_the_new_one_alone() {
        let found = run(
            &[new("n-1", "Checking", "1111")],
            &[
                old("o-1", "gone-1", "Checking", "1111"),
                old("o-2", "gone-2", "Checking", "1111"),
            ],
        );

        assert_eq!(found, (vec![], vec!["n-1".to_owned()]));
    }

    #[test]
    fn two_matches_on_one_item_are_two_accounts_even_when_retired() {
        let found = run(
            &[new("n-1", "Checking", "1111")],
            &[
                retired(old("o-1", "gone", "Checking", "1111")),
                retired(old("o-2", "gone", "Checking", "1111")),
            ],
        );

        assert_eq!(found, (vec![], vec!["n-1".to_owned()]));
    }

    #[test]
    fn two_new_accounts_after_the_same_old_one_are_both_left_alone() {
        let found = run(
            &[
                new("n-1", "Checking", "1111"),
                new("n-2", "Checking", "1111"),
            ],
            &[old("o-1", "gone", "Checking", "1111")],
        );

        assert_eq!(found, (vec![], vec!["n-1".to_owned(), "n-2".to_owned()]));
    }

    #[test]
    fn what_an_account_had_itself_taken_over_comes_along() {
        // Linked, removed, linked again, removed: the first account is retired and still
        // holds the history from before the second one's.
        let found = run(
            &[new("n-1", "Checking", "1111")],
            &[
                retired(old("o-1", "gone-1", "Checking", "1111")),
                old("o-2", "gone-2", "Checking", "1111"),
            ],
        );

        assert_eq!(
            found,
            (vec![pair("n-1", "o-1"), pair("n-1", "o-2")], vec![])
        );
    }

    #[test]
    fn a_retired_account_alone_is_taken_over() {
        let found = run(
            &[new("n-1", "Checking", "1111")],
            &[retired(old("o-1", "gone", "Checking", "1111"))],
        );

        assert_eq!(found, (vec![pair("n-1", "o-1")], vec![]));
    }

    #[test]
    fn with_nothing_to_take_over_no_account_is_named() {
        let found = run(&[new("n-1", "Checking", "1111")], &[]);

        assert_eq!(found, (vec![], vec![]));
    }
}
