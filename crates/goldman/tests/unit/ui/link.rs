//! The Link window's session (`ui::link`): new links, fixed logins, and duplicates,
//! over the real router and `Services` with a fake Plaid and token store, which hold
//! `item-1` at First Platypus Bank (`ins_1`) in the sandbox. The cases follow the
//! `goldman link` page's (`tests/unit/cli/link.rs`).

use std::sync::Arc;

use goldman::ui::link::{Finished, LinkFlow, Start, Step};
use serde_json::{Value, json};

use super::bridge::Setup;
use crate::fakes::api::Api;
use goldman::services::plaid::ItemInfo;

use crate::fakes::plaid::{FAKE_ACCESS_TOKEN, account_info};
use crate::fakes::services::{Rig, setup};

/// Connected to the server; Plaid knows `item-1` and the `item-2` a new link makes.
fn connected() -> (Setup, Arc<Rig>, LinkFlow) {
    let s = setup(false);
    for (item_id, token) in [("item-1", FAKE_ACCESS_TOKEN), ("item-2", "access-2")] {
        s.rig.plaid.script_item(
            token,
            ItemInfo {
                item_id: item_id.to_owned(),
                institution_id: None,
                error_code: None,
            },
        );
        s.rig
            .plaid
            .set_accounts(token, vec![account_info(&format!("acc-{item_id}"))]);
    }
    let api = Api::start_with(Some(Arc::new(s.services)));
    (Setup::connected_to(api), s.rig, LinkFlow::new())
}

fn stored(rig: &Rig) -> Vec<String> {
    rig.linked
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .iter()
        .map(|e| e.item_id.clone())
        .collect()
}

fn at(institution_id: &str, name: &str) -> Value {
    json!({"institution": {"institution_id": institution_id, "name": name}, "accounts": []})
}

fn done(kind: &'static str, message: &str) -> Step {
    Step::Done(Finished {
        kind,
        message: message.to_owned(),
        warnings: Vec::new(),
    })
}

#[test]
fn a_new_link_gets_a_token_that_the_link_window_starts_with() {
    let (setup, rig, link) = connected();

    let opened = link.open(&setup.bridge, None).unwrap();

    let start = Start {
        token: "link-sandbox-1".to_owned(),
        fixing: None,
    };
    assert_eq!(opened, start);
    assert_eq!(link.start().unwrap(), start);
    assert!(link.is_open());
    let tokens: Vec<String> = rig
        .plaid
        .called("create_link_token")
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert_eq!(tokens, [""]);
}

#[test]
fn fixing_a_login_asks_for_a_token_in_update_mode() {
    let (setup, rig, link) = connected();

    let opened = link.open(&setup.bridge, Some("item-1")).unwrap();

    assert_eq!(opened.fixing.as_deref(), Some("item-1"));
    let tokens: Vec<String> = rig
        .plaid
        .called("create_link_token")
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert_eq!(tokens, [FAKE_ACCESS_TOKEN]);
}

#[test]
fn one_session_at_a_time() {
    let (setup, _, link) = connected();
    link.open(&setup.bridge, None).unwrap();

    let error = link.open(&setup.bridge, Some("item-1")).unwrap_err();

    assert_eq!(
        (error.kind, error.message.as_str()),
        ("invalid", "Link is already open.")
    );
    assert_eq!(link.start().unwrap().fixing, None);
}

#[test]
fn without_a_session_the_link_window_can_do_nothing() {
    let (setup, rig, link) = connected();

    let start = link.start().unwrap_err();
    let success = link
        .succeeded(&setup.bridge, "public-1", at("ins_2", "Second Bank"))
        .unwrap_err();
    let choice = link.choose(&setup.bridge, "replace").unwrap_err();

    for error in [start, success, choice] {
        assert_eq!(error.message, "Link is not open.");
    }
    assert!(rig.plaid.called("exchange_public_token").is_empty());
}

#[test]
fn an_unknown_item_to_fix_is_the_servers_refusal_and_opens_nothing() {
    let (setup, _, link) = connected();

    let error = link.open(&setup.bridge, Some("nope")).unwrap_err();

    assert_eq!((error.kind, error.status), ("api", Some(404)));
    assert!(!link.is_open());
}

#[test]
fn a_new_link_is_exchanged_and_saved_and_ends_the_session() {
    let (setup, rig, link) = connected();
    rig.plaid.script_exchange("item-2", "access-2");
    link.open(&setup.bridge, None).unwrap();

    let step = link
        .succeeded(&setup.bridge, "public-1", at("ins_2", "Second Bank"))
        .unwrap();

    assert_eq!(step, done("success", "Linked Second Bank."));
    assert_eq!(stored(&rig), ["item-1", "item-2"]);
    assert!(!link.is_open());
}

#[test]
fn what_went_wrong_after_saving_comes_back_as_warnings() {
    let (setup, rig, link) = connected();
    rig.plaid
        .script_exchange("item-3", "access-unknown-to-plaid");
    link.open(&setup.bridge, None).unwrap();

    let step = link
        .succeeded(&setup.bridge, "public-1", at("ins_2", "Second Bank"))
        .unwrap();

    let Step::Done(finished) = step else {
        panic!("{step:?}");
    };
    assert_eq!(finished.kind, "success");
    assert_eq!(
        finished.warnings,
        [
            "Could not look up account details (the link is saved): Plaid item/get failed (ITEM_NOT_FOUND)"
        ]
    );
    assert_eq!(stored(&rig), ["item-1", "item-3"]);
}

#[test]
fn a_fixed_login_is_refreshed_and_its_public_token_never_exchanged() {
    let (setup, rig, link) = connected();
    link.open(&setup.bridge, Some("item-1")).unwrap();

    let step = link
        .succeeded(
            &setup.bridge,
            "public-1",
            at("ins_1", "First Platypus Bank"),
        )
        .unwrap();

    assert_eq!(step, done("success", "The login is fixed."));
    assert!(rig.plaid.called("exchange_public_token").is_empty());
    assert_eq!(rig.plaid.called("get_accounts").len(), 1);
    assert!(!link.is_open());
}

mod a_duplicate {
    use super::*;

    /// A new link at `ins_1`, where `item-1` is already linked.
    fn asked() -> (Setup, Arc<Rig>, LinkFlow) {
        let (setup, rig, link) = connected();
        rig.plaid.script_exchange("item-2", "access-2");
        link.open(&setup.bridge, None).unwrap();
        let step = link
            .succeeded(
                &setup.bridge,
                "public-1",
                at("ins_1", "First Platypus Bank"),
            )
            .unwrap();
        assert_eq!(
            step,
            Step::Ask {
                item_id: "item-1".to_owned(),
                institution_name: Some("First Platypus Bank".to_owned()),
            }
        );
        (setup, rig, link)
    }

    #[test]
    fn is_asked_about_before_anything_is_saved() {
        let (setup, rig, link) = asked();

        assert!(rig.plaid.called("exchange_public_token").is_empty());
        assert!(link.is_open());
        let again = link
            .succeeded(&setup.bridge, "public-2", at("ins_2", "Second Bank"))
            .unwrap_err();
        assert_eq!(again.message, "Choose what to do with the duplicate first.");
    }

    #[test]
    fn replaced_links_the_new_one_and_removes_the_old() {
        let (setup, rig, link) = asked();

        let step = link.choose(&setup.bridge, "replace").unwrap();

        assert_eq!(step, done("success", "Linked First Platypus Bank."));
        assert_eq!(stored(&rig), ["item-2"]);
        assert!(!link.is_open());
    }

    #[test]
    fn fixed_instead_reopens_link_in_update_mode_for_it() {
        let (setup, rig, link) = asked();

        let step = link.choose(&setup.bridge, "fix").unwrap();
        let fixed = link
            .succeeded(
                &setup.bridge,
                "public-2",
                at("ins_1", "First Platypus Bank"),
            )
            .unwrap();

        assert_eq!(
            step,
            Step::Reopen {
                token: "link-sandbox-1".to_owned()
            }
        );
        assert_eq!(fixed, done("success", "The login is fixed."));
        assert!(rig.plaid.called("exchange_public_token").is_empty());
        let tokens: Vec<String> = rig
            .plaid
            .called("create_link_token")
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        assert_eq!(tokens, ["", FAKE_ACCESS_TOKEN]);
        assert_eq!(stored(&rig), ["item-1"]);
    }

    #[test]
    fn cancelled_saves_nothing() {
        let (setup, rig, link) = asked();

        let step = link.choose(&setup.bridge, "cancel").unwrap();

        assert_eq!(step, done("info", "Nothing was linked or changed."));
        assert!(rig.plaid.called("exchange_public_token").is_empty());
        assert_eq!(stored(&rig), ["item-1"]);
        assert!(!link.is_open());
    }

    #[test]
    fn an_unknown_choice_is_refused_and_the_question_stands() {
        let (setup, _, link) = asked();

        let error = link.choose(&setup.bridge, "remove-everything").unwrap_err();

        assert_eq!(error.message, "No such choice: remove-everything");
        assert!(link.choose(&setup.bridge, "cancel").is_ok());
    }
}

#[test]
fn without_a_duplicate_there_is_nothing_to_choose() {
    let (setup, _, link) = connected();
    link.open(&setup.bridge, None).unwrap();

    let error = link.choose(&setup.bridge, "replace").unwrap_err();

    assert_eq!(error.message, "There is no duplicate to decide on.");
}

#[test]
fn leaving_link_says_why_it_stopped_and_ends_the_session() {
    let (setup, _, link) = connected();
    link.open(&setup.bridge, None).unwrap();

    let stopped = link.exited(Some(&json!({
        "error_code": "INSTITUTION_DOWN",
        "error_message": "the institution is down",
        "display_message": "",
    })));

    assert_eq!(
        stopped,
        Finished {
            kind: "error",
            message: "Link stopped: the institution is down".to_owned(),
            warnings: Vec::new(),
        }
    );
    assert!(!link.is_open());
    link.open(&setup.bridge, None).unwrap();
    assert_eq!(link.exited(None).kind, "info");
}

#[test]
fn closing_the_window_ends_the_session_once() {
    let (setup, _, link) = connected();
    link.open(&setup.bridge, None).unwrap();

    assert!(link.cancel());
    assert!(!link.cancel());
    assert!(link.start().is_err());
}
