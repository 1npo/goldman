//! The API's endpoints, called in-process: the real router over `MemoryDb`, with no socket
//! and no TLS (`tests/fakes/api.rs`). TLS, the scheduler, and the database file are tested
//! in `tests/integration/api.rs`.

use std::sync::Arc;

use goldman::domain::categories::add_category;
use goldman::domain::{
    BalanceSnapshot, Classification, ClassificationSource, Item, ItemStatus, LinkMethod,
    SyncCursor, TransactionLink,
};
use goldman::server::Event;
use goldman::storage::{Database, Tx};
use serde_json::{Value, json};

use crate::fakes::amazon::{export_bytes, export_json, order};
use crate::fakes::api::Api;
use crate::support::*;

impl Api {
    /// Adds a category.
    fn category(&self, name: &str) {
        let mut tx = self.db.begin().unwrap();
        add_category(&mut tx, name, true, false).unwrap();
        tx.commit().unwrap();
    }
}

// --- Budgets -------------------------------------------------------------------------

fn money(amount: &str) -> Value {
    json!({"amount": amount, "currency": "USD"})
}

#[test]
fn budgets_lists_each_cap_with_what_was_spent_in_the_period() {
    let api = Api::start();
    api.category("Groceries");
    let (status, _) = api.put(
        "/budgets",
        &json!({"category": "Groceries", "kind": "month", "cap": "500", "effective": "now"}),
    );
    assert_eq!(status, 200);

    let (status, body) = api.get("/budgets?kind=month&date=2026-11-22");

    assert_eq!(status, 200);
    let [one] = body.as_array().unwrap().as_slice() else {
        panic!("{body}")
    };
    assert_eq!(one["category"]["name"], "Groceries");
    assert_eq!(one["budget"]["cap"], money("500.00"));
    assert_eq!(one["spent"], money("0.00"));
    assert_eq!(one["remaining"], money("500.00"));
    assert_eq!(one["fraction"], 0.0);
}

#[test]
fn a_period_is_the_one_holding_the_date_or_today() {
    let api = Api::start();

    // The server's clock reads Saturday 2026-11-21, and its weeks start on Monday.
    let (status, body) = api.get("/period?kind=week");
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({"kind": "week", "start": "2026-11-16", "end": "2026-11-23"})
    );
    assert_eq!(api.get("/period").1["start"], "2026-11-01");
    assert_eq!(
        api.get("/period?kind=quarter&date=2026-02-10").1,
        json!({"kind": "quarter", "start": "2026-01-01", "end": "2026-04-01"})
    );
    assert_eq!(api.get("/period?kind=fortnight").0, 400);
}

#[test]
fn a_budget_is_set_from_the_next_period_unless_asked_otherwise() {
    let api = Api::start();
    api.category("Dining");

    let (status, body) = api.put(
        "/budgets",
        &json!({"category": "dining", "kind": "month", "cap": "$250"}),
    );

    assert_eq!(status, 200);
    assert_eq!(body["cap"], money("250.00"));
    assert_eq!(body["effective_from"], "2026-12-01");
}

#[test]
fn a_bad_budget_is_refused_with_a_json_error() {
    let api = Api::start();
    api.category("Dining");

    let (status, body) = api.put(
        "/budgets",
        &json!({"category": "Dining", "kind": "month", "cap": "-5"}),
    );
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (422, Some("invalid"))
    );

    let (status, body) = api.put(
        "/budgets",
        &json!({"category": "Nope", "kind": "month", "cap": "5"}),
    );
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (422, Some("invalid"))
    );

    let (status, body) = api.put("/budgets", &json!({"category": "Dining"}));
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (400, Some("bad_request"))
    );
}

// --- Versions ------------------------------------------------------------------------

#[test]
fn a_write_from_a_client_of_api_1_is_not_found_and_changes_nothing() {
    let api = Api::start();

    let (status, headers, _) = api.send_to(
        "POST",
        "/api/v1/categories",
        &api.token,
        Some(("application/json", br#"{"name": "pets"}"#.to_vec())),
    );

    assert_eq!(status, 404);
    assert!(
        headers.contains(&("x-goldman-api-version".to_owned(), "2".to_owned())),
        "{headers:?}"
    );
    assert_eq!(names(&api.get("/categories").1), Vec::<&str>::new());
}

// --- Devices -------------------------------------------------------------------------

#[test]
fn deleting_devices_self_revokes_the_token_that_asked_and_no_other() {
    let api = Api::start();
    let phone = api.devices.add("phone").unwrap();

    let (status, _, body) = api.send("DELETE", "/devices/self", &api.token, None);

    assert_eq!(
        (status, serde_json::from_slice::<Value>(&body).unwrap()),
        (200, json!({"device": "test"}))
    );
    assert_eq!(api.get_with_token("/about", &api.token).status, 401);
    assert_eq!(api.get_with_token("/about", &phone).status, 200);
    assert_eq!(api.devices.list().unwrap().len(), 1);
}

#[test]
fn a_revoked_token_cannot_delete_anything() {
    let api = Api::start();
    let phone = api.devices.add("phone").unwrap();
    api.send("DELETE", "/devices/self", &phone, None);
    let again = api.devices.add("phone").unwrap();

    let (status, _, _) = api.send("DELETE", "/devices/self", &phone, None);

    assert_eq!(status, 401);
    assert_eq!(api.get_with_token("/about", &again).status, 200);
}

#[test]
fn other_clients_hear_that_a_device_lost_its_token() {
    let api = Api::start();
    let phone = api.devices.add("phone").unwrap();
    let mut events = api.events();
    events.next();

    api.send("DELETE", "/devices/self", &phone, None);

    assert_eq!(events.next().0, "clients_changed");
}

// --- Events --------------------------------------------------------------------------

#[test]
fn the_event_stream_says_hello_then_reports_changes() {
    let api = Api::start();
    api.category("Dining");
    let mut events = api.events();
    assert_eq!(
        events.next(),
        ("hello".to_owned(), json!({"type": "hello"}))
    );

    api.put(
        "/budgets",
        &json!({"category": "Dining", "kind": "month", "cap": "250"}),
    );

    assert_eq!(
        events.next(),
        (
            "budget_changed".to_owned(),
            json!({"type": "budget_changed"})
        )
    );
}

// --- Reference data ------------------------------------------------------------------

fn names(body: &Value) -> Vec<&str> {
    body.as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect()
}

#[test]
fn categories_come_by_name_and_archived_ones_only_on_request() {
    let api = Api::start();
    let mut tx = api.db.begin().unwrap();
    seed_category(&mut tx, "Rent");
    seed_category(&mut tx, "Groceries");
    let (old, old_tc) = seed_category(&mut tx, "Old");
    let mut archived = old.clone();
    archived.archived_at = Some(t0());
    tx.update_category(&archived).unwrap();
    let mut archived_tc = old_tc;
    archived_tc.archived_at = Some(t0());
    tx.update_transaction_category(&archived_tc).unwrap();
    tx.commit().unwrap();

    let (_, plain) = api.get("/categories");
    let (_, all) = api.get("/categories?include_archived=true");
    let (_, transaction_categories) = api.get("/transaction-categories");
    let (_, all_transaction_categories) = api.get("/transaction-categories?include_archived=true");

    assert_eq!(names(&plain), ["Groceries", "Rent"]);
    assert_eq!(names(&all), ["Groceries", "Old", "Rent"]);
    assert_eq!(names(&transaction_categories), ["Groceries", "Rent"]);
    assert_eq!(
        names(&all_transaction_categories),
        ["Groceries", "Old", "Rent"]
    );
    assert_eq!(plain[0]["counts_toward_spend"], true);
    assert_eq!(
        transaction_categories[0]["budget_category_id"],
        plain[0]["id"]
    );
}

#[test]
fn transaction_categories_say_how_many_transactions_they_have_on_request() {
    let api = Api::start();
    let mut tx = api.db.begin().unwrap();
    seed_account(&mut tx);
    let (_, rent) = seed_category(&mut tx, "Rent");
    seed_category(&mut tx, "Unused");
    tx.upsert_transaction(&txn("t1", "10", day(2026, 11, 1)))
        .unwrap();
    tx.insert_classification(&Classification::new(
        "t1",
        Some(rent.id),
        ClassificationSource::Manual,
        t0(),
    ))
    .unwrap();
    tx.commit().unwrap();

    let (_, plain) = api.get("/transaction-categories");
    let (_, counted) = api.get("/transaction-categories?counts=true");
    let (_, listed) = api.get(&format!("/transactions?txn_category_id={}", rent.id));

    assert_eq!(plain[0].get("transactions"), None);
    assert_eq!(names(&counted), ["Rent", "Unused"]);
    assert_eq!(counted[0]["transactions"], 1);
    assert_eq!(counted[1]["transactions"], 0);
    assert_eq!(listed.as_array().unwrap().len(), 1, "the list it counts");
}

#[test]
fn accounts_leave_out_retired_ones_unless_asked() {
    let api = Api::start();
    let mut tx = api.db.begin().unwrap();
    seed_account(&mut tx);
    let mut gone = account("acct-2", "item-1");
    "Closed".clone_into(&mut gone.name);
    tx.upsert_account(&gone).unwrap();
    tx.retire_accounts("item-1", t0()).unwrap();
    tx.upsert_account(&account("acct-1", "item-1")).unwrap();
    tx.commit().unwrap();

    let (_, live) = api.get("/accounts");
    let (_, every) = api.get("/accounts?include_retired=true");

    assert_eq!(live.as_array().unwrap().len(), 1);
    assert_eq!(live[0]["account_id"], "acct-1");
    assert_eq!(live[0]["mask"], "0000");
    assert_eq!(every.as_array().unwrap().len(), 2);
}

#[test]
fn status_gives_the_last_sync_per_bank_what_needs_attention_and_the_review_count() {
    let api = Api::start();
    let mut tx = api.db.begin().unwrap();
    seed_account(&mut tx);
    tx.upsert_item(&Item {
        item_id: "item-2".to_owned(),
        institution_name: Some("Second Bank".to_owned()),
        status: ItemStatus::LoginRequired,
        error_code: Some("ITEM_LOGIN_REQUIRED".to_owned()),
        ..item("item-2")
    })
    .unwrap();
    tx.upsert_item(&Item {
        status: ItemStatus::Removed,
        ..item("item-3")
    })
    .unwrap();
    tx.set_sync_cursor(&SyncCursor {
        item_id: "item-1".to_owned(),
        cursor: "c".to_owned(),
        last_synced_at: t(2),
    })
    .unwrap();
    tx.upsert_transaction(&txn("t1", "5.00", day(2026, 11, 20)))
        .unwrap();
    tx.commit().unwrap();

    let (status, body) = api.get("/status");

    assert_eq!(status, 200);
    assert_eq!(
        body["last_sync"],
        json!([
            {"item_id": "item-1", "institution": "First Platypus Bank", "status": "ok",
             "last_synced_at": "2026-11-21T14:00:00Z"},
            {"item_id": "item-2", "institution": "Second Bank", "status": "login_required",
             "last_synced_at": null},
        ])
    );
    assert_eq!(body["attention"].as_array().unwrap().len(), 1);
    assert_eq!(body["attention"][0]["item_id"], "item-2");
    assert_eq!(body["attention"][0]["status"], "login_required");
    assert_eq!(body["review_count"], 1);
}

#[test]
fn status_names_the_plaid_environment_when_the_server_knows_it() {
    let (api, _ops) = with_ops();
    let (_, with) = api.get("/status");
    let (_, without) = Api::start().get("/status");

    assert_eq!(with["environment"], "sandbox");
    assert!(without["environment"].is_null());
}

// --- Transactions --------------------------------------------------------------------

/// Two accounts, two categories, and four transactions:
/// `t1` groceries (rule), `t2` dining (manual), `t3` unclassified, `t4` on the other
/// account.
fn seed_transactions(api: &Api) -> (i64, i64) {
    let mut tx = api.db.begin().unwrap();
    seed_account(&mut tx);
    let mut savings = account("acct-2", "item-1");
    "Savings".clone_into(&mut savings.name);
    tx.upsert_account(&savings).unwrap();
    let (groceries, groceries_tc) = seed_category(&mut tx, "Groceries");
    let (_, dining_tc) = seed_category(&mut tx, "Dining");
    let mut t1 = txn("t1", "10.00", day(2026, 11, 3));
    "TRADER JOES".clone_into(&mut t1.name);
    let mut t2 = txn("t2", "20.00", day(2026, 11, 5));
    "CAFE".clone_into(&mut t2.name);
    t2.merchant_name = Some("Cafe".to_owned());
    let mut t3 = txn("t3", "30.00", day(2026, 11, 7));
    "MYSTERY".clone_into(&mut t3.name);
    t3.merchant_name = None;
    let mut t4 = txn("t4", "40.00", day(2026, 11, 9));
    "acct-2".clone_into(&mut t4.account_id);
    "TRANSFER".clone_into(&mut t4.name);
    t4.merchant_name = None;
    for t in [&t1, &t2, &t3, &t4] {
        tx.upsert_transaction(t).unwrap();
    }
    for (id, tc, source) in [
        ("t1", groceries_tc.id, ClassificationSource::Rule),
        ("t2", dining_tc.id, ClassificationSource::Manual),
    ] {
        tx.insert_classification(&Classification::new(id, Some(tc), source, t0()))
            .unwrap();
    }
    tx.commit().unwrap();
    (groceries.id, groceries_tc.id)
}

fn ids(body: &Value) -> Vec<&str> {
    body.as_array()
        .unwrap()
        .iter()
        .map(|r| r["transaction"]["transaction_id"].as_str().unwrap())
        .collect()
}

#[test]
fn transactions_come_newest_first_with_account_category_and_how_it_was_chosen() {
    let api = Api::start();
    let (groceries_id, _) = seed_transactions(&api);

    let (status, body) = api.get("/transactions");

    assert_eq!(status, 200);
    assert_eq!(ids(&body), ["t4", "t3", "t2", "t1"]);
    let by_id = |id: &str| {
        body.as_array()
            .unwrap()
            .iter()
            .find(|r| r["transaction"]["transaction_id"] == id)
            .unwrap()
    };
    let t1 = by_id("t1");
    assert_eq!(t1["account_name"], "Plaid Checking");
    assert_eq!(t1["category"]["name"], "Groceries");
    assert_eq!(t1["source"], "rule");
    assert_eq!(t1["budget_category"]["id"], groceries_id);
    assert_eq!(t1["transaction"]["amount"], money("-10.00"));
    assert_eq!(t1["transaction"]["date"], "2026-11-03");
    assert!(t1["transaction"].get("raw_json").is_none());
    assert_eq!(by_id("t2")["source"], "manual");
    assert_eq!(by_id("t3")["category"], Value::Null);
    assert_eq!(by_id("t3")["source"], Value::Null);
    assert_eq!(by_id("t4")["account_name"], "Savings");
}

#[test]
fn transactions_can_be_filtered_and_limited() {
    let api = Api::start();
    let (groceries_id, _) = seed_transactions(&api);
    let ids_of = |query: &str| ids(&api.get(&format!("/transactions?{query}")).1).join(",");

    assert_eq!(ids_of("text=cafe"), "t2");
    assert_eq!(ids_of("text=trader%20joes"), "t1");
    assert_eq!(ids_of("text=mystery"), "t3");
    assert_eq!(ids_of(&format!("category_id={groceries_id}")), "t1");
    assert_eq!(ids_of("account_id=acct-2"), "t4");
    assert_eq!(ids_of("since=2026-11-05&until=2026-11-07"), "t3,t2");
    assert_eq!(ids_of("review_only=true"), "t4,t3");
    assert_eq!(ids_of("limit=2"), "t4,t3");
    assert_eq!(ids_of("only_ids=t1,t3"), "t3,t1");
}

#[test]
fn a_charge_paid_for_by_details_is_superseded_and_review_skips_it() {
    let api = Api::start();
    seed_transactions(&api);
    let mut tx = api.db.begin().unwrap();
    let mut amazon = account("amazon-orders", "item-1");
    "Amazon".clone_into(&mut amazon.name);
    tx.upsert_account(&amazon).unwrap();
    let mut detail = txn("d1", "30.00", day(2026, 11, 6));
    "amazon-orders".clone_into(&mut detail.account_id);
    tx.upsert_transaction(&detail).unwrap();
    tx.add_link(&TransactionLink {
        detail_id: "d1".to_owned(),
        settlement_id: "t3".to_owned(),
        method: LinkMethod::Manual,
        created_at: t0(),
        confidence: None,
    })
    .unwrap();
    tx.commit().unwrap();

    let (_, body) = api.get("/transactions");
    let row = |id: &str| {
        body.as_array()
            .unwrap()
            .iter()
            .find(|r| r["transaction"]["transaction_id"] == id)
            .unwrap()
            .clone()
    };

    assert_eq!(row("t3")["covers"], 1);
    assert_eq!(row("d1")["is_detail"], true);
    assert_eq!(row("d1")["linked_to"], "t3");
    assert_eq!(row("t1")["covers"], 0);
    assert_eq!(row("t1")["linked_to"], Value::Null);
    assert_eq!(
        ids(&api.get("/transactions?review_only=true").1),
        ["t4", "d1"]
    );
}

/// Links `details` ([id, category]) of $10 each to the charge `t3`, each in the
/// transaction category named, if any.
fn cover_t3(api: &Api, details: &[(&str, Option<&str>)]) {
    let mut tx = api.db.begin().unwrap();
    let mut amazon = account("amazon-orders", "item-1");
    "Amazon".clone_into(&mut amazon.name);
    tx.upsert_account(&amazon).unwrap();
    for (id, category) in details {
        let mut detail = txn(id, "10.00", day(2026, 11, 6));
        "amazon-orders".clone_into(&mut detail.account_id);
        format!("Item {id}").clone_into(&mut detail.name);
        detail.merchant_name = Some("Amazon".to_owned());
        tx.upsert_transaction(&detail).unwrap();
        if let Some(name) = category {
            let category = tx.transaction_category_by_name(name).unwrap().unwrap();
            tx.insert_classification(&Classification::new(
                id,
                Some(category.id),
                ClassificationSource::Manual,
                t0(),
            ))
            .unwrap();
        }
        tx.add_link(&TransactionLink {
            detail_id: (*id).to_owned(),
            settlement_id: "t3".to_owned(),
            method: LinkMethod::Manual,
            created_at: t0(),
            confidence: None,
        })
        .unwrap();
    }
    tx.commit().unwrap();
}

fn only(api: &Api, id: &str) -> Value {
    api.get(&format!("/transactions?only_ids={id}")).1[0].clone()
}

#[test]
fn a_detail_names_the_charge_that_paid_for_it() {
    let api = Api::start();
    seed_transactions(&api);
    cover_t3(&api, &[("d1", None)]);

    assert_eq!(
        only(&api, "d1")["linked"],
        json!({
            "transaction_id": "t3", "name": "MYSTERY", "merchant_name": null,
            "amount": money("-30.00"), "date": "2026-11-07", "account_name": "Plaid Checking",
        })
    );
    assert_eq!(only(&api, "t3")["linked"], Value::Null);
}

#[test]
fn a_charge_lists_its_live_purchases_with_their_categories() {
    let api = Api::start();
    seed_transactions(&api);
    cover_t3(
        &api,
        &[("d1", Some("Groceries")), ("d2", None), ("d3", None)],
    );
    let mut tx = api.db.begin().unwrap();
    tx.mark_removed("d3", t0()).unwrap();
    tx.commit().unwrap();

    let row = only(&api, "t3");

    assert_eq!(row["covers"], 2);
    assert_eq!(row["covered_more"], 0);
    let covered = row["covered"].as_array().unwrap();
    assert_eq!(covered.len(), 2);
    assert_eq!(covered[0]["transaction_id"], "d1");
    assert_eq!(covered[0]["name"], "Item d1");
    assert_eq!(covered[0]["merchant_name"], "Amazon");
    assert_eq!(covered[0]["amount"], money("-10.00"));
    assert_eq!(covered[0]["date"], "2026-11-06");
    assert_eq!(covered[0]["account_name"], "Amazon");
    assert_eq!(covered[0]["category"]["name"], "Groceries");
    assert_eq!(covered[0]["budget_category"]["name"], "Groceries");
    assert_eq!(covered[1]["category"], Value::Null);
    assert_eq!(covered[1]["budget_category"], Value::Null);
    assert_eq!(only(&api, "t1")["covered"], json!([]));
}

#[test]
fn a_covered_purchase_says_how_its_category_was_chosen() {
    let api = Api::start();
    seed_transactions(&api);
    cover_t3(
        &api,
        &[("d1", Some("Groceries")), ("d2", None), ("d3", None)],
    );
    let mut tx = api.db.begin().unwrap();
    let dining = tx.transaction_category_by_name("Dining").unwrap().unwrap();
    tx.insert_classification(&Classification::new(
        "d2",
        Some(dining.id),
        ClassificationSource::Inherited,
        t0(),
    ))
    .unwrap();
    tx.commit().unwrap();

    let row = only(&api, "t3");

    let covered = row["covered"].as_array().unwrap();
    assert_eq!(covered[0]["source"], "manual");
    assert_eq!(covered[1]["source"], "inherited");
    assert_eq!(covered[2]["source"], Value::Null);
}

#[test]
fn a_charge_with_many_purchases_lists_twenty_and_counts_the_rest() {
    let api = Api::start();
    seed_transactions(&api);
    let ids: Vec<String> = (10..33).map(|n| format!("d{n}")).collect();
    let details: Vec<_> = ids.iter().map(|id| (id.as_str(), None)).collect();
    cover_t3(&api, &details);

    let row = only(&api, "t3");

    assert_eq!(row["covers"], 23);
    assert_eq!(row["covered"].as_array().unwrap().len(), 20);
    assert_eq!(row["covered_more"], 3);
}

#[test]
fn the_search_also_matches_the_categories_a_row_shows() {
    let api = Api::start();
    seed_transactions(&api);
    let mut tx = api.db.begin().unwrap();
    let food = tx
        .insert_category(&goldman::domain::Category::new("Food"))
        .unwrap();
    tx.insert_transaction_category(&goldman::domain::TransactionCategory::new(
        "Snacks", food.id,
    ))
    .unwrap();
    tx.commit().unwrap();
    cover_t3(&api, &[("d1", Some("Snacks"))]);
    let ids_of = |query: &str| ids(&api.get(&format!("/transactions?text={query}")).1).join(",");

    assert_eq!(ids_of("GROCER"), "t1");
    assert_eq!(ids_of("snack"), "t3,d1"); // the purchase, and the charge that shows it
    assert_eq!(ids_of("food"), "t3,d1"); // by the budget category
    assert_eq!(ids_of("savings"), ""); // never the account
}

#[test]
fn transactions_can_be_filtered_by_transaction_category_and_by_link() {
    let api = Api::start();
    let (_, groceries_tc) = seed_transactions(&api);
    cover_t3(&api, &[("d1", None)]);
    let ids_of = |query: &str| ids(&api.get(&format!("/transactions?{query}")).1).join(",");

    assert_eq!(ids_of(&format!("txn_category_id={groceries_tc}")), "t1");
    assert_eq!(ids_of("linked=true"), "t3,d1");
    assert_eq!(ids_of("linked=false"), "t4,t2,t1");
}

#[test]
fn a_bad_filter_is_a_bad_request() {
    let api = Api::start();

    let (status, body) = api.get("/transactions?since=yesterday");

    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (400, Some("bad_request"))
    );
}

// --- Links and re-categorizing -------------------------------------------------------

/// `seed_transactions` plus an Amazon detail `d1` ($30, 11-06) that is not linked.
fn seed_detail(api: &Api) {
    seed_transactions(api);
    let mut tx = api.db.begin().unwrap();
    let mut amazon = account("amazon-orders", "item-1");
    "Amazon".clone_into(&mut amazon.name);
    tx.upsert_account(&amazon).unwrap();
    let mut detail = txn("d1", "30.00", day(2026, 11, 6));
    "amazon-orders".clone_into(&mut detail.account_id);
    tx.upsert_transaction(&detail).unwrap();
    tx.commit().unwrap();
}

#[test]
fn link_candidates_are_charges_near_the_detail_with_the_same_amount_first() {
    let api = Api::start();
    seed_detail(&api);

    let (status, body) = api.get("/transactions/d1/link-candidates");

    assert_eq!(status, 200);
    // t3 ($30) matches the amount; then by distance in days (t2: 1, t4: 3, t1: 3).
    assert_eq!(ids(&body), ["t3", "t2", "t1", "t4"]);
    assert_eq!(
        ids(&api.get("/transactions/d1/link-candidates?limit=1").1),
        ["t3"]
    );
}

#[test]
fn linking_and_unlinking_a_detail_announces_the_change() {
    let api = Api::start();
    seed_detail(&api);
    let mut events = api.events();
    events.next();

    let (status, _) = api.put("/transactions/d1/link", &json!({"settlement_id": "t3"}));
    assert_eq!(status, 200);
    assert_eq!(events.next().0, "link_changed");
    let (_, linked) = api.get("/transactions/t3/linked");
    let (_, rows) = api.get("/transactions?only_ids=t3,d1");

    assert_eq!(linked, json!(["t3", "d1"]));
    assert_eq!(rows[0]["covers"], 1);
    assert_eq!(rows[1]["linked_to"], "t3");

    let (status, body) = api.delete("/transactions/d1/link");
    assert_eq!((status, &body["removed"]), (200, &json!(1)));
    assert_eq!(events.next().0, "link_changed");
    assert_eq!(api.get("/transactions/t3/linked").1, json!(["t3"]));
}

#[test]
fn an_automatic_link_that_is_undone_is_remembered() {
    let api = Api::start();
    seed_detail(&api);
    let mut tx = api.db.begin().unwrap();
    tx.add_link(&TransactionLink {
        detail_id: "d1".to_owned(),
        settlement_id: "t3".to_owned(),
        method: LinkMethod::Auto,
        created_at: t0(),
        confidence: Some(0.9),
    })
    .unwrap();
    tx.commit().unwrap();

    api.delete("/transactions/t3/link");

    let tx = api.db.begin().unwrap();
    assert!(tx.rejected_for(&["d1"]).unwrap().contains("t3"));
}

#[test]
fn linking_to_a_missing_transaction_is_refused() {
    let api = Api::start();
    seed_detail(&api);

    let (status, body) = api.put("/transactions/d1/link", &json!({"settlement_id": "nope"}));

    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (404, Some("not_found"))
    );
}

#[test]
fn recategorizing_records_a_manual_choice() {
    let api = Api::start();
    seed_transactions(&api);
    let (_, tcs) = api.get("/transaction-categories");
    let dining = tcs
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Dining")
        .unwrap()["id"]
        .clone();
    let mut events = api.events();
    events.next();

    let (status, body) = api.put("/transactions/t3/category", &json!({"category_id": dining}));

    assert_eq!(status, 200);
    assert_eq!(body["rule"], Value::Null);
    assert_eq!(events.next().0, "categorized");
    let (_, rows) = api.get("/transactions?only_ids=t3");
    assert_eq!(rows[0]["category"]["name"], "Dining");
    assert_eq!(rows[0]["source"], "manual");
}

#[test]
fn a_rule_chosen_with_the_correction_also_sorts_the_review_queue() {
    let api = Api::start();
    seed_transactions(&api);
    let mut tx = api.db.begin().unwrap();
    let mut other = txn("t5", "7.00", day(2026, 11, 8));
    "MYSTERY 2".clone_into(&mut other.name);
    other.merchant_name = Some("Mystery".to_owned());
    tx.upsert_transaction(&other).unwrap();
    let mut t3 = tx.transaction("t3").unwrap().unwrap();
    t3.merchant_name = Some("Mystery".to_owned());
    tx.upsert_transaction(&t3).unwrap();
    tx.commit().unwrap();
    let (_, tcs) = api.get("/transaction-categories");
    let dining = tcs
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Dining")
        .unwrap()["id"]
        .clone();
    let (_, options) = api.get(&format!(
        "/transactions/t3/rule-options?category_id={dining}"
    ));
    assert_eq!(options[0]["label"], "No rule");
    assert_eq!(options[0]["rule"], Value::Null);
    assert_eq!(options[1]["label"], "Exact merchant 'Mystery'");
    assert_eq!(options[2]["label"], "Merchant contains 'Mystery'");
    assert_eq!(options[3]["label"], "Exact name 'MYSTERY'");
    assert_eq!(
        options[3]["rule"],
        json!({"field": "name", "op": "exact", "value": "MYSTERY"})
    );

    let (status, body) = api.put(
        "/transactions/t3/category",
        &json!({"category_id": dining, "rule": options[2]["rule"]}),
    );

    assert_eq!(status, 200);
    assert_eq!(body["rule"]["when"], one("merchant", "contains", "Mystery"));
    assert_eq!(body["also_classified"], 1);
    let (_, rows) = api.get("/transactions?only_ids=t5");
    assert_eq!(rows[0]["category"]["name"], "Dining");
    assert_eq!(rows[0]["source"], "rule");
}

/// A rule's `when` of one text condition.
fn one(field: &str, op: &str, value: &str) -> Value {
    json!({"any": [{"all": [{"field": field, "op": op, "value": value}]}]})
}

/// The id of the transaction category named.
fn tc_id(api: &Api, name: &str) -> Value {
    let (_, tcs) = api.get("/transaction-categories");
    tcs.as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap()["id"]
        .clone()
}

#[test]
fn a_bulk_change_records_a_manual_choice_for_each_and_skips_those_already_chosen() {
    let api = Api::start();
    seed_transactions(&api);
    let dining = tc_id(&api, "Dining");
    let mut events = api.events();
    events.next();

    // t1 groceries by rule, t2 dining by hand, t3 waiting.
    let (status, body) = api.put(
        "/transactions/category",
        &json!({"ids": ["t1", "t2", "t3"], "category_id": dining}),
    );

    assert_eq!(status, 200);
    assert_eq!(body["category"]["name"], "Dining");
    assert_eq!(body["skipped"], json!(["t2"]));
    let changed = body["changed"].as_array().unwrap();
    let changed_ids: Vec<_> = changed.iter().map(|c| &c["transaction_id"]).collect();
    assert_eq!(changed_ids, ["t1", "t3"]);
    assert_eq!(changed[0]["previous"]["source"], "rule");
    assert_eq!(changed[1]["previous"], Value::Null);
    assert_eq!(events.next().0, "categorized");
    let (_, rows) = api.get("/transactions?only_ids=t1,t3");
    for row in rows.as_array().unwrap() {
        assert_eq!(row["category"]["name"], "Dining");
        assert_eq!(row["source"], "manual");
    }
}

#[test]
fn a_bulk_change_takes_the_category_by_name() {
    let api = Api::start();
    seed_transactions(&api);

    let (status, body) = api.put(
        "/transactions/category",
        &json!({"ids": ["t3", "t4"], "category": "groceries"}),
    );

    assert_eq!(status, 200);
    assert_eq!(body["changed"].as_array().unwrap().len(), 2);
}

#[test]
fn a_bulk_change_with_an_unknown_id_changes_nothing_and_names_it() {
    let api = Api::start();
    seed_transactions(&api);
    let dining = tc_id(&api, "Dining");

    let (status, body) = api.put(
        "/transactions/category",
        &json!({"ids": ["t3", "nope", "gone"], "category_id": dining}),
    );

    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (404, Some("not_found"))
    );
    let message = body["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("nope") && message.contains("gone"),
        "{message}"
    );
    let (_, rows) = api.get("/transactions?only_ids=t3");
    assert_eq!(rows[0]["category"], Value::Null);
}

#[test]
fn a_bulk_change_refuses_an_empty_list_too_many_ids_and_an_archived_category() {
    let api = Api::start();
    seed_transactions(&api);
    let dining = tc_id(&api, "Dining");
    let mut tx = api.db.begin().unwrap();
    let (_, old) = seed_category(&mut tx, "Old");
    tx.update_transaction_category(&goldman::domain::TransactionCategory {
        archived_at: Some(t0()),
        ..old.clone()
    })
    .unwrap();
    tx.commit().unwrap();
    let many: Vec<String> = (0..501).map(|i| format!("t{i}")).collect();

    for body in [
        json!({"ids": [], "category_id": dining}),
        json!({"ids": many, "category_id": dining}),
        json!({"ids": ["t3"], "category": "Old"}),
        json!({"ids": ["t3"], "category_id": old.id}),
        json!({"ids": ["t3"]}),
    ] {
        let (status, _) = api.put("/transactions/category", &body);
        assert!(matches!(status, 404 | 422), "{body}: {status}");
    }
    let (_, rows) = api.get("/transactions?only_ids=t3");
    assert_eq!(rows[0]["category"], Value::Null);
}

#[test]
fn undoing_a_bulk_change_puts_back_each_previous_category_and_source() {
    let api = Api::start();
    seed_transactions(&api);
    let dining = tc_id(&api, "Dining");
    let (_, done) = api.put(
        "/transactions/category",
        &json!({"ids": ["t1", "t3"], "category_id": dining}),
    );
    let mut events = api.events();
    events.next();

    let (status, body) = api.post(
        "/transactions/category/undo",
        &json!({"changes": done["changed"]}),
    );

    assert_eq!(status, 200);
    assert_eq!(body["restored"], 2);
    assert_eq!(body["skipped"], json!([]));
    assert_eq!(events.next().0, "categorized");
    let (_, rows) = api.get("/transactions?only_ids=t1");
    assert_eq!(rows[0]["category"]["name"], "Groceries");
    assert_eq!(rows[0]["source"], "rule");
    let (_, rows) = api.get("/transactions?only_ids=t3");
    assert_eq!(rows[0]["category"], Value::Null);
    let (_, queue) = api.get("/review");
    assert!(queue.to_string().contains("\"t3\""), "{queue}");
}

#[test]
fn undo_leaves_alone_a_transaction_changed_again_since() {
    let api = Api::start();
    seed_transactions(&api);
    let dining = tc_id(&api, "Dining");
    let (_, done) = api.put(
        "/transactions/category",
        &json!({"ids": ["t1", "t3"], "category_id": dining}),
    );
    api.put(
        "/transactions/t3/category",
        &json!({"category": "Groceries"}),
    );

    let (status, body) = api.post(
        "/transactions/category/undo",
        &json!({"changes": done["changed"]}),
    );

    assert_eq!(status, 200);
    assert_eq!(body["restored"], 1);
    assert_eq!(body["skipped"], json!(["t3"]));
    let (_, rows) = api.get("/transactions?only_ids=t3");
    assert_eq!(rows[0]["category"]["name"], "Groceries");
}

#[test]
fn recategorizing_with_an_unknown_category_is_refused() {
    let api = Api::start();
    seed_transactions(&api);

    let (status, body) = api.put("/transactions/t3/category", &json!({"category_id": 999}));

    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (404, Some("not_found"))
    );
}

// --- Analytics and balances ----------------------------------------------------------

#[test]
fn analytics_gives_spend_by_category_the_trend_and_the_insights_for_a_period() {
    let api = Api::start();
    seed_transactions(&api);
    api.put(
        "/budgets",
        &json!({"category": "Groceries", "kind": "month", "cap": "100", "effective": "now"}),
    );

    let (status, body) = api.get("/analytics?kind=month&date=2026-11-15");

    assert_eq!(status, 200);
    assert_eq!(body["period"]["start"], "2026-11-01");
    assert_eq!(body["period"]["end"], "2026-12-01");
    let spend: Vec<_> = body["by_category"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap(),
                c["spend"]["amount"].as_str().unwrap(),
            )
        })
        .collect();
    // t4 and t3 have no category yet.
    assert_eq!(
        spend,
        [
            ("unclassified", "70.00"),
            ("Dining", "20.00"),
            ("Groceries", "10.00")
        ]
    );
    let trend = body["trend"].as_array().unwrap();
    assert_eq!(trend.len(), 12);
    assert_eq!(trend[11]["spend"]["amount"], "100.00");
    assert_eq!(body["insights"]["spent"], money("100.00"));
    assert_eq!(body["merchants"].as_array().unwrap().len(), 4);
    assert!(body["by_category"][0].get("payments").is_none());

    let (_, plan) = api.get("/budgets/plan?date=2026-11-15");
    let payments: Vec<_> = plan["unbudgeted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["payments"].as_u64().unwrap()))
        .collect();
    assert_eq!(payments, [("unclassified", 2), ("Dining", 1)]);
    assert_eq!(plan["budgets"][0]["payments"], 1);
}

#[test]
fn analytics_carries_the_figures_derived_from_the_insights() {
    let api = Api::start();
    seed_transactions(&api);
    api.put(
        "/budgets",
        &json!({"category": "Groceries", "kind": "month", "cap": "100", "effective": "now"}),
    );

    let (_, body) = api.get("/analytics?kind=month&date=2026-11-15");

    let insights = &body["insights"];
    let biggest = &insights["anomalies"][0];
    assert_eq!(
        biggest["merchant"], "TRANSFER",
        "the name, without a merchant"
    );
    assert_eq!(biggest["spend"], money("40.00"));
    assert_eq!(biggest["flagged"], false);
    let cafe = insights["merchants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["merchant"] == "Cafe")
        .unwrap();
    assert_eq!(cafe["average"], money("20.00"));
    assert_eq!(cafe["change"], Value::Null, "nothing the month before");
    assert_eq!(body["merchants"], insights["merchants"]);
    assert!(
        insights["trends"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["delta"].is_null()),
        "every category is new"
    );
    let pace = &insights["pace"][0];
    assert_eq!(pace["status"]["category"]["name"], "Groceries");
    let gap = pace["status"]["fraction"].as_f64().unwrap() - pace["elapsed"].as_f64().unwrap();
    assert!((pace["gap"].as_f64().unwrap() - gap).abs() < 1e-9);
}

#[test]
fn balances_list_each_account_with_its_newest_balance_and_net_worth() {
    let api = Api::start();
    let mut tx = api.db.begin().unwrap();
    seed_account(&mut tx);
    let mut card = account("acct-2", "item-1");
    "Card".clone_into(&mut card.name);
    "credit".clone_into(&mut card.kind);
    tx.upsert_account(&card).unwrap();
    tx.add_balance(&BalanceSnapshot {
        account_id: "acct-1".to_owned(),
        taken_at: t(1),
        current: Some(goldman::domain::Money::parse("1000").unwrap()),
        available: None,
        limit: None,
    })
    .unwrap();
    tx.add_balance(&BalanceSnapshot {
        account_id: "acct-2".to_owned(),
        taken_at: t(1),
        current: Some(goldman::domain::Money::parse("250").unwrap()),
        available: None,
        limit: None,
    })
    .unwrap();
    tx.commit().unwrap();

    let (status, body) = api.get("/balances");

    assert_eq!(status, 200);
    let rows = body["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["institution"], "First Platypus Bank");
    assert_eq!(rows[0]["account"]["name"], "Card");
    assert_eq!(rows[0]["worth"], money("-250.00"));
    assert_eq!(rows[0]["liability"], true);
    assert_eq!(rows[1]["worth"], money("1000.00"));
    assert_eq!(rows[1]["liability"], false);
    assert_eq!(body["net_worth"]["assets"], money("1000.00"));
    assert_eq!(body["net_worth"]["liabilities"], money("250.00"));
    assert_eq!(body["net_worth"]["net"], money("750.00"));
    let series = body["series"].as_array().unwrap();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0]["worth"]["net"], money("750.00"));
}

// --- Managing categories and rules ---------------------------------------------------

#[test]
fn budget_categories_can_be_added_renamed_and_archived() {
    let api = Api::start();
    let mut events = api.events();
    events.next();

    let (status, body) = api.post(
        "/categories",
        &json!({"name": " Pets ", "counts_toward_spend": true, "with_transaction_category": true}),
    );
    assert_eq!((status, body["name"].as_str()), (200, Some("Pets")));
    assert_eq!(events.next().0, "categories_changed");
    assert_eq!(
        api.post("/categories", &json!({"name": "pets"})).0,
        409,
        "names are unique ignoring case"
    );
    let (status, body) = api.post(
        "/categories/rename",
        &json!({"old": "Pets", "new": "Animals"}),
    );
    assert_eq!((status, body["name"].as_str()), (200, Some("Animals")));
    let (status, body) = api.post("/categories/archive", &json!({"name": "Animals"}));
    assert_eq!(status, 422, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("transaction categories")
    );
    api.post("/transaction-categories/archive", &json!({"name": "Pets"}));
    let (status, body) = api.post("/categories/archive", &json!({"name": "Animals"}));
    assert_eq!(status, 200, "{body}");
    assert!(body["archived_at"].is_string());
    assert_eq!(names(&api.get("/categories").1), Vec::<&str>::new());
}

#[test]
fn archived_categories_can_be_restored() {
    let api = Api::start();
    api.post(
        "/categories",
        &json!({"name": "Pets", "with_transaction_category": true}),
    );
    api.post("/transaction-categories/archive", &json!({"name": "Pets"}));
    api.post("/categories/archive", &json!({"name": "Pets"}));
    let mut events = api.events();
    events.next();

    let (status, body) = api.post("/transaction-categories/restore", &json!({"name": "Pets"}));
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (422, Some("invalid")),
        "its budget category is archived"
    );
    let (status, body) = api.post("/categories/restore", &json!({"name": "Pets"}));
    assert_eq!((status, &body["archived_at"]), (200, &Value::Null));
    assert_eq!(events.next().0, "categories_changed");
    let (status, body) = api.post("/transaction-categories/restore", &json!({"name": "Pets"}));
    assert_eq!((status, &body["archived_at"]), (200, &Value::Null));
    assert_eq!(events.next().0, "categories_changed");
    assert_eq!(names(&api.get("/categories").1), ["Pets"]);
    assert_eq!(names(&api.get("/transaction-categories").1), ["Pets"]);
    assert_eq!(
        api.post("/transaction-categories/restore", &json!({"name": "nope"}))
            .0,
        404
    );
}

#[test]
fn the_default_categories_can_be_created_and_the_command_is_safe_to_repeat() {
    let api = Api::start();

    let (_, first) = api.post(
        "/categories/init",
        &json!({"with_transaction_categories": true}),
    );
    let (_, again) = api.post(
        "/categories/init",
        &json!({"with_transaction_categories": true}),
    );

    assert!(!first.as_array().unwrap().is_empty());
    assert!(again.as_array().unwrap().is_empty());
    assert_eq!(
        api.get("/categories").1.as_array().unwrap().len(),
        api.get("/transaction-categories")
            .1
            .as_array()
            .unwrap()
            .len()
    );
}

#[test]
fn transaction_categories_can_be_added_moved_described_and_archived() {
    let api = Api::start();
    api.category("Food");
    api.category("Home");

    let (status, body) = api.post(
        "/transaction-categories",
        &json!({"name": "pizza", "budget_category": "Food", "hint": "takeaway"}),
    );
    assert_eq!(
        (status, body["description"].as_str()),
        (200, Some("takeaway"))
    );
    let (_, moved) = api.post(
        "/transaction-categories/assign",
        &json!({"name": "pizza", "budget_category": "Home"}),
    );
    let home = api
        .get("/categories")
        .1
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Home")
        .unwrap()
        .clone();
    assert_eq!(moved["category"]["budget_category_id"], home["id"]);
    assert_eq!(moved["alerts"], Value::Null);
    let (_, described) = api.post(
        "/transaction-categories/describe",
        &json!({"name": "pizza"}),
    );
    assert_eq!(described["description"], Value::Null);
    let (_, renamed) = api.post(
        "/transaction-categories/rename",
        &json!({"old": "pizza", "new": "takeout"}),
    );
    assert_eq!(renamed["name"], "takeout");
    let (status, _) = api.post(
        "/transaction-categories/archive",
        &json!({"name": "takeout"}),
    );
    assert_eq!(status, 200);
    assert_eq!(
        api.post("/transaction-categories/archive", &json!({"name": "nope"}))
            .0,
        404
    );
}

#[test]
fn rules_are_added_listed_in_order_and_switched_off() {
    let api = Api::start();
    seed_transactions(&api);
    let (_, tcs) = api.get("/transaction-categories");
    let dining = tcs
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Dining")
        .unwrap()["id"]
        .clone();

    let (status, rule) = api.post(
        "/rules",
        &json!({"when": one("merchant", "contains", "cafe"), "category": "Dining", "priority": 5}),
    );
    assert_eq!(status, 200, "{rule}");
    assert_eq!(rule["transaction_category_id"], dining);
    assert_eq!(rule["created_from"], "user");
    api.post(
        "/rules",
        &json!({"when": one("name", "exact", "X"), "category": "Dining", "priority": 1}),
    );
    let bad = api.post(
        "/rules",
        &json!({"when": one("name", "regex", "("), "category": "Dining"}),
    );
    assert_eq!(
        (bad.0, bad.1["error"]["code"].as_str()),
        (422, Some("invalid"))
    );

    let patterns = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|r| {
                r["when"]["any"][0]["all"][0]["value"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    };
    assert_eq!(patterns(&api.get("/rules").1), ["X", "cafe"]);
    let id = rule["id"].as_i64().unwrap();
    api.post(&format!("/rules/{id}/disable"), &json!({}));
    assert_eq!(patterns(&api.get("/rules").1), ["X"]);
    assert_eq!(
        patterns(&api.get("/rules?include_disabled=true").1),
        ["X", "cafe"]
    );
    api.post(&format!("/rules/{id}/enable"), &json!({}));
    assert_eq!(patterns(&api.get("/rules").1), ["X", "cafe"]);
}

/// Adds `name contains "TRANSFER"` for Dining; returns its id.
fn transfer_rule(api: &Api) -> i64 {
    let (status, rule) = api.post(
        "/rules",
        &json!({"when": one("name", "contains", "TRANSFER"), "category": "Dining"}),
    );
    assert_eq!(status, 200, "{rule}");
    rule["id"].as_i64().unwrap()
}

#[test]
fn a_rule_is_edited_in_full_and_checked_like_a_new_one() {
    let api = Api::start();
    let (_, groceries_tc) = seed_transactions(&api);
    let id = transfer_rule(&api);
    let mut events = api.events();
    events.next();

    let when = json!({"any": [
        {"all": [
            {"field": "merchant", "op": "not_exact", "value": "Cafe"},
            {"field": "amount", "op": "between", "min": "1.00", "max": "50.00"},
        ]},
        {"all": [{"field": "amount", "op": "between", "min": "900.00"}]},
    ]});
    let (status, rule) = api.put(
        &format!("/rules/{id}"),
        &json!({"when": when, "category_id": groceries_tc, "priority": 7, "enabled": false}),
    );

    assert_eq!(status, 200, "{rule}");
    assert_eq!(
        (
            &rule["id"],
            &rule["when"],
            &rule["transaction_category_id"],
            &rule["priority"],
            &rule["enabled"]
        ),
        (
            &json!(id),
            &when,
            &json!(groceries_tc),
            &json!(7),
            &json!(false)
        )
    );
    assert_eq!(events.next().0, "rules_changed");
    let edit = |body: Value| api.put(&format!("/rules/{id}"), &body);
    let base = json!({"when": one("name", "regex", "("), "category": "Dining"});
    assert_eq!(edit(base).0, 422);
    for bad in [
        json!({"any": []}),
        json!({"any": [{"all": []}]}),
        json!({"any": [{"all": [{"field": "name", "op": "exact", "value": " "}]}]}),
        json!({"any": [{"all": [{"field": "amount", "op": "between"}]}]}),
        json!({"any": [{"all": [{"field": "amount", "op": "between", "min": "9", "max": "1"}]}]}),
        json!({"any": [{"all": [{"field": "amount", "op": "between", "min": "lots"}]}]}),
        json!({"any": [{"all": [{"field": "nope", "op": "exact", "value": "x"}]}]}),
    ] {
        let (status, body) = edit(json!({"when": bad, "category": "Dining"}));
        assert_eq!(
            (status, &body["error"]["code"]),
            (422, &json!("invalid")),
            "{bad}: {body}"
        );
    }
    // The shape of a rule before it had conditions.
    let flat =
        json!({"field": "name", "match_kind": "exact", "pattern": "x", "category": "Dining"});
    assert_eq!(edit(flat).0, 400);
    let nowhere = json!({"when": one("name", "exact", "x"), "category": "Nope"});
    assert_eq!(edit(nowhere).0, 404);
    let missing = json!({"when": one("name", "exact", "x"), "category": "Dining"});
    assert_eq!(api.put("/rules/999", &missing).0, 404);
    // Leaving out `enabled` keeps it as it was.
    let (_, kept) = edit(missing);
    assert_eq!(kept["enabled"], false);
}

#[test]
fn a_deleted_rule_leaves_its_classifications() {
    let api = Api::start();
    seed_transactions(&api);
    let id = transfer_rule(&api);
    let (status, applied) = api.post(&format!("/rules/{id}/apply"), &json!({}));
    assert_eq!(status, 200, "{applied}");

    let (status, _) = api.delete(&format!("/rules/{id}"));

    assert_eq!(status, 200);
    assert_eq!(api.get("/rules?include_disabled=true").1, json!([]));
    assert_eq!(api.delete(&format!("/rules/{id}")).0, 404);
    let (_, rows) = api.get("/transactions");
    let t4 = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["transaction"]["transaction_id"] == "t4")
        .unwrap();
    assert_eq!(t4["category"]["name"], "Dining", "{t4}");
}

#[test]
fn a_preview_shows_what_a_draft_or_a_stored_rule_would_change() {
    let api = Api::start();
    seed_transactions(&api);

    // t2 (CAFE) is Dining by hand; t3 (MYSTERY) has no category.
    let draft =
        json!({"rule": {"when": one("name", "regex", "^(CAFE|MYSTERY)$"), "category": "Dining"}});
    let (status, preview) = api.post("/rules/preview", &draft);

    assert_eq!(status, 200, "{preview}");
    assert_eq!(
        (
            &preview["matches"],
            &preview["change"],
            &preview["manual"],
            &preview["already"],
            &preview["earlier"]
        ),
        (&json!(2), &json!(1), &json!(1), &json!(0), &json!(0))
    );
    let outcomes: Vec<_> = preview["recent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["transaction"]["transaction_id"].as_str().unwrap(),
                p["outcome"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(outcomes, [("t3", "change"), ("t2", "manual")]);

    let id = transfer_rule(&api);
    let (_, stored) = api.post("/rules/preview", &json!({"id": id}));
    assert_eq!(
        (&stored["matches"], &stored["change"]),
        (&json!(1), &json!(1))
    );
    let bad = json!({"rule": {"when": one("name", "regex", "("), "category": "Dining"}});
    assert_eq!(api.post("/rules/preview", &bad).0, 422);
    assert_eq!(api.post("/rules/preview", &json!({})).0, 422);
    assert_eq!(api.post("/rules/preview", &json!({"id": 999})).0, 404);
}

#[test]
fn a_sample_is_tested_against_the_rules_and_a_draft() {
    let api = Api::start();
    seed_transactions(&api);
    let stored = transfer_rule(&api);
    let test = |body: Value| api.post("/rules/test", &body);

    let (status, none) = test(json!({"text": "Coffee"}));
    assert_eq!(status, 200, "{none}");
    assert_eq!(
        none,
        json!({"depends_on": [], "outcomes": [{"category": null, "rule": null, "draft": false}],
               "draft_matches": null})
    );

    let by_amount = json!({"any": [{"all": [
        {"field": "name", "op": "contains", "value": "transfer"},
        {"field": "amount", "op": "between", "min": "50"},
    ]}]});
    let draft = json!({"when": by_amount, "category": "Groceries", "priority": 1});
    let (_, open) = test(json!({"text": "a TRANSFER", "draft": draft}));
    assert_eq!(open["depends_on"], json!(["amount"]));
    assert_eq!(open["draft_matches"], Value::Null);
    let outcomes: Vec<_> = open["outcomes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| (&o["category"]["name"], &o["rule"]["id"], &o["draft"]))
        .collect();
    assert_eq!(
        outcomes,
        [
            (&json!("Groceries"), &json!(0), &json!(true)),
            (&json!("Dining"), &json!(stored), &json!(false)),
        ]
    );

    for (amount, category, matches) in [("75.00", "Groceries", true), ("$49.99", "Dining", false)] {
        let (_, told) = test(json!({"text": "a TRANSFER", "amount": amount, "draft": draft}));
        assert_eq!(told["depends_on"], json!([]));
        assert_eq!(told["outcomes"][0]["category"]["name"], category);
        assert_eq!(told["draft_matches"], json!(matches));
    }
}

#[test]
fn a_tested_edit_replaces_its_stored_rule_and_blank_fields_are_unknown() {
    let api = Api::start();
    seed_transactions(&api);
    let id = transfer_rule(&api);
    let test = |body: Value| api.post("/rules/test", &body);

    let edit = json!({"when": one("account", "contains", "check"), "category": "Dining"});
    let (_, open) = test(
        json!({"text": "TRANSFER", "account": " ", "plaid_category": "",
                                "amount": "", "draft": edit, "id": id}),
    );
    assert_eq!(open["depends_on"], json!(["account"]));
    assert_eq!(open["outcomes"].as_array().unwrap().len(), 2, "{open}");
    let (_, told) = test(json!({"text": "x", "account": "My Checking", "draft": edit, "id": id}));
    assert_eq!(told["outcomes"][0]["draft"], true);

    // Without a draft, the stored rule is the one asked about, on or off.
    api.post(&format!("/rules/{id}/disable"), &json!({}));
    let (_, own) = test(json!({"text": "TRANSFER", "id": id}));
    assert_eq!(
        (&own["draft_matches"], &own["outcomes"][0]["draft"]),
        (&json!(true), &json!(true))
    );

    let broken = json!({"when": one("name", "regex", "("), "category": "Dining"});
    assert_eq!(test(json!({"text": "x", "draft": broken})).0, 422);
    assert_eq!(test(json!({"text": "x", "amount": "lots"})).0, 422);
    assert_eq!(test(json!({"text": "x", "id": 999})).0, 404);
    assert_eq!(test(json!({})).0, 400);
}

#[test]
fn applying_a_rule_moves_the_transactions_it_decides() {
    let api = Api::start();
    seed_transactions(&api);
    let id = transfer_rule(&api);
    let mut events = api.events();
    events.next();

    let (status, applied) = api.post(&format!("/rules/{id}/apply"), &json!({}));

    assert_eq!(status, 200, "{applied}");
    let moved: Vec<_> = applied["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["transaction_id"].as_str().unwrap(), c["from"].clone()))
        .collect();
    assert_eq!(moved, [("t4", Value::Null)]);
    assert_eq!(events.next().0, "categorized");
    let (_, again) = api.post(&format!("/rules/{id}/apply"), &json!({}));
    assert_eq!(again["changed"], json!([]));
    api.post(&format!("/rules/{id}/disable"), &json!({}));
    assert_eq!(api.post(&format!("/rules/{id}/apply"), &json!({})).0, 422);
}

// --- Reports, reconciling, and the database ------------------------------------------

#[test]
fn a_report_covers_the_period_holding_the_date() {
    let api = Api::start();
    seed_transactions(&api);

    let (status, body) = api.get("/reports?kind=month&date=2026-11-15");

    assert_eq!(status, 200);
    assert_eq!(body["name"], "monthly");
    assert_eq!(body["period"]["start"], "2026-11-01");
    assert_eq!(body["money_out"], money("100.00"));
    assert_eq!(body["review_count"], 2);
}

#[test]
fn the_report_due_is_the_period_that_just_ended() {
    let api = Api::start();

    let (_, body) = api.get("/reports?kind=month");

    // The server's clock reads 2026-11-21, so the last full month is October.
    assert_eq!(body["period"]["start"], "2026-10-01");
}

#[test]
fn a_budget_has_a_history_of_versions() {
    let api = Api::start();
    api.category("Dining");
    api.put(
        "/budgets",
        &json!({"category": "Dining", "kind": "month", "cap": "100", "effective": "2026-10-01"}),
    );
    api.put(
        "/budgets",
        &json!({"category": "Dining", "kind": "month", "cap": "150"}),
    );

    let (status, body) = api.get("/budgets/history?category=dining");

    assert_eq!(status, 200);
    let caps: Vec<_> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["cap"]["amount"].as_str().unwrap())
        .collect();
    assert_eq!(caps, ["100.00", "150.00"]);
    assert_eq!(api.get("/budgets/history?category=Nope").0, 422);
}

#[test]
fn reconciling_reports_what_it_did_and_a_dry_run_writes_nothing() {
    let api = Api::start();
    seed_detail(&api);

    let (status, body) = api.post("/reconcile", &json!({"dry_run": true}));

    assert_eq!(status, 200);
    assert_eq!(body["linked"], json!([]));
    assert_eq!(body["dropped_stale"], 0);
    assert!(body["unmatched_charges"].is_array());
    let (status, _) = api.post("/reconcile", &json!({"since": "2026-01-01"}));
    assert_eq!(status, 200);
    assert_eq!(api.post("/reconcile", &json!({"since": "soon"})).0, 400);
}

#[test]
fn the_database_path_and_migration_state_are_reported() {
    let api = Api::start();

    let (_, path) = api.get("/db/path");
    let (status, migrated) = api.post("/db/migrate", &json!({}));

    assert_eq!(path["path"], "/data/goldman.db");
    assert_eq!(status, 200);
    assert_eq!(
        migrated["databases"][0],
        json!({"environment": "production", "path": "/data/goldman.db", "before": 9, "after": 9})
    );
}

#[test]
fn a_backup_asks_for_a_stamped_copy_and_keeps_the_number_asked() {
    let api = Api::start();

    let (status, body) = api.post("/db/backup", &json!({"keep": 3}));

    assert_eq!(status, 200);
    // Compared as a path: Windows joins with a backslash.
    assert_eq!(
        std::path::Path::new(body["backups"][0]["copy"].as_str().unwrap()),
        std::path::Path::new("/data/backups/goldman-20261121-120000.db")
    );
    assert_eq!(body["backups"][0]["deleted"], json!([]));
    assert_eq!(
        *api.maintenance.backups.lock().unwrap(),
        [("20261121-120000".to_owned(), 3)]
    );
}

#[test]
fn a_backup_keeps_fourteen_copies_unless_told_otherwise_and_at_least_one() {
    let api = Api::start();

    api.post("/db/backup", &json!({}));
    api.post("/db/backup", &json!({"keep": 0}));

    let kept: Vec<usize> = api
        .maintenance
        .backups
        .lock()
        .unwrap()
        .iter()
        .map(|(_, keep)| *keep)
        .collect();
    assert_eq!(kept, [14, 1]);
}

// --- Importing an Amazon export ------------------------------------------------------

#[test]
fn uploaded_amazon_orders_are_imported_and_a_dry_run_writes_nothing() {
    let api = Api::start();
    let export = export_json(&[order(&[])], &[]);

    let (status, dry) = api.upload("/import/amazon?all=true&dry_run=true", export.clone());
    assert_eq!(status, 200, "{dry}");
    assert_eq!(api.get("/transactions").1, json!([]));

    let (status, done) = api.upload("/import/amazon?all=true", export);
    assert_eq!(status, 200, "{done}");
    assert_eq!(done["applied"]["lines"]["added"], 1);
    let (_, rows) = api.get("/transactions");
    assert_eq!(rows[0]["transaction"]["account_id"], "amazon-orders");
    assert_eq!(rows[0]["is_detail"], true);
}

#[test]
fn an_import_of_nothing_answers_the_start_date_it_would_use() {
    let api = Api::start();
    let nothing = json!({"rows_read": 0, "skipped": {}, "lines": [], "refunds": []});

    let (status, body) = api.post("/import/amazon?dry_run=true", &nothing);

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["since"], json!(null));
}

#[test]
fn what_is_not_amazon_orders_is_refused_and_nothing_is_written() {
    let api = Api::start();
    let mut twice: Value = serde_json::from_slice(&export_json(&[order(&[])], &[])).unwrap();
    let line = twice["lines"][0].clone();
    twice["lines"].as_array_mut().unwrap().push(line);
    let mut unnumbered = twice.clone();
    unnumbered["lines"][1]["n"] = json!(0);
    let cases = [
        (b"not json".to_vec(), "The upload is not Amazon orders: "),
        (b"{}".to_vec(), "The upload is not Amazon orders: "),
        (
            export_bytes(&[order(&[])], &[]),
            "This server takes the orders read out of the zip",
        ),
        (
            serde_json::to_vec(&twice).unwrap(),
            "amazon:111-0000001-0000001:B000TEST01:1 is there twice",
        ),
        (
            serde_json::to_vec(&unnumbered).unwrap(),
            "Order 111-0000001-0000001 has a line numbered 0",
        ),
    ];

    for (sent, message) in cases {
        let (status, body) = api.upload("/import/amazon?all=true", sent);

        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (422, Some("invalid")),
            "{body}"
        );
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with(message),
            "{body}"
        );
    }
    assert_eq!(api.get("/transactions").1, json!([]));
}

#[test]
fn an_older_clients_large_zip_is_told_to_update() {
    let api = Api::start();
    let mut zip = b"PK".to_vec();
    zip.resize(36 << 20, 0);

    let (status, body) = api.upload("/import/amazon", zip);

    assert_eq!(status, 422, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .ends_with("update goldman on the computer that sent it"),
        "{body}"
    );
}

#[test]
fn more_than_32_mib_of_orders_is_refused() {
    let api = Api::start();

    let (status, body) = api.upload("/import/amazon?all=true", vec![b' '; (32 << 20) + 1]);

    assert_eq!(
        (status, body["error"]["message"].as_str()),
        (
            413,
            Some("More than 32 MiB of orders: import fewer at a time")
        )
    );
    assert_eq!(api.get("/transactions").1, json!([]));
}

// --- Alerts sent ---------------------------------------------------------------------

#[test]
fn alerts_lists_what_was_sent_since_a_day_and_nothing_else() {
    use goldman::domain::SentLogKey;
    let api = Api::start();
    let mut tx = api.db.begin().unwrap();
    for (kind, at) in [
        ("budget_threshold", t(-48)),
        ("single_charge", t(1)),
        ("report", t(1)),
    ] {
        let key = SentLogKey::new(kind);
        assert!(tx.claim(&key, at).unwrap());
        tx.mark_sent(&key, at).unwrap();
    }
    tx.commit().unwrap();

    let kinds = |body: &Value| -> Vec<String> {
        body.as_array()
            .unwrap()
            .iter()
            .map(|e| e["key"]["kind"].as_str().unwrap().to_owned())
            .collect()
    };

    assert_eq!(
        kinds(&api.get("/alerts").1),
        ["budget_threshold", "single_charge"]
    );
    assert_eq!(
        kinds(&api.get("/alerts?since=2026-11-21").1),
        ["single_charge"]
    );
    assert_eq!(api.get("/alerts?since=never").0, 400);
}

// --- Jobs ----------------------------------------------------------------------------

fn job_run(job: &str, minute: u32) -> goldman::server::schedule::JobRun {
    let at: jiff::Timestamp = format!("2026-12-16T07:{minute:02}:00Z").parse().unwrap();
    goldman::server::schedule::JobRun {
        job: job.to_owned(),
        started_at: at,
        finished_at: at,
        status: goldman::server::schedule::RunStatus::Ok,
        message: "done".to_owned(),
        detail: None,
    }
}

#[test]
fn jobs_lists_the_newest_runs_first_up_to_the_limit() {
    let api = Api::start();
    for (i, job) in ["backup", "sync", "report-daily"].into_iter().enumerate() {
        api.server
            .history
            .record(job_run(job, u32::try_from(i).unwrap()));
    }

    let (status, body) = api.get("/jobs?limit=2");

    assert_eq!(status, 200);
    let jobs: Vec<&str> = body["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["job"].as_str().unwrap())
        .collect();
    assert_eq!(jobs, ["report-daily", "sync"]);
}

// --- Logs ----------------------------------------------------------------------------

fn log_line(time: &str, level: &str, message: &str) -> goldman::logging::LogEntry {
    goldman::logging::LogEntry {
        time: time.parse().unwrap(),
        level: level.to_owned(),
        message: message.to_owned(),
    }
}

#[test]
fn logs_answers_entries_at_the_level_and_worse_oldest_first() {
    let api = Api::start();
    let book = api.server.log.clone().unwrap();
    book.record(&log_line(
        "2026-12-16T07:00:00Z",
        "INFO",
        "Job backup started",
    ));
    book.record(&log_line("2026-12-16T07:00:01Z", "DEBUG", "noise"));
    book.record(&log_line(
        "2026-12-16T07:00:02Z",
        "ERROR",
        "Job backup failed: disk full",
    ));

    let (status, all) = api.get("/logs");
    let (_, errors) = api.get("/logs?level=error");
    let (_, since) = api.get("/logs?since=2026-12-16T07:00:01Z");
    let (_, until) = api.get("/logs?until=2026-12-16T07:00:01Z");

    assert_eq!(status, 200);
    assert_eq!(
        all["entries"],
        json!([
            {"time": "2026-12-16T07:00:00Z", "level": "INFO", "message": "Job backup started"},
            {"time": "2026-12-16T07:00:02Z", "level": "ERROR", "message": "Job backup failed: disk full"},
        ])
    );
    assert_eq!(errors["entries"].as_array().unwrap().len(), 1);
    assert_eq!(since["entries"].as_array().unwrap().len(), 1);
    assert_eq!(until["entries"][0]["message"], "Job backup started");
    assert_eq!(until["entries"].as_array().unwrap().len(), 1);
}

#[test]
fn the_log_stream_starts_with_the_newest_entries_and_goes_on_with_new_ones() {
    let api = Api::start();
    let book = api.server.log.clone().unwrap();
    let line = |level, message| log_line("2026-12-16T07:00:00Z", level, message);
    book.record(&line("INFO", "older"));
    book.record(&line("INFO", "old"));

    let mut log = api.stream("/logs/stream?limit=1");
    let (name, start) = log.next();
    assert_eq!(name, "start");
    assert_eq!(start["entries"].as_array().unwrap().len(), 1);
    assert_eq!(start["entries"][0]["message"], "old");

    book.record(&line("DEBUG", "noise"));
    book.record(&line("INFO", "new"));
    book.record(&line("ERROR", "bad"));
    let (name, more) = log.next();
    assert_eq!(name, "lines");
    assert_eq!(more["missed"], 0);
    let messages: Vec<_> = more["entries"].as_array().unwrap().iter().collect();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["message"], "new");
    assert_eq!(messages[1]["message"], "bad");

    let (status, _) = api.get("/logs/stream?level=loud");
    assert_eq!(status, 400);
}

#[test]
fn the_log_stream_of_a_revoked_token_ends_without_the_new_entries() {
    let api = Api::start();
    let book = api.server.log.clone().unwrap();
    let mut log = api.stream("/logs/stream");
    assert_eq!(log.next().0, "start");

    api.devices.revoke("test").unwrap();
    book.record(&log_line("2026-12-16T07:00:00Z", "INFO", "private"));

    log.end();
}

#[test]
fn the_event_stream_of_a_revoked_token_ends_without_the_next_event() {
    let api = Api::start();
    let mut events = api.events();
    assert_eq!(events.next().0, "hello");

    api.devices.revoke("test").unwrap();
    api.events.send(Event::RulesChanged);

    events.end();
}

#[test]
fn a_quiet_event_stream_of_a_revoked_token_ends() {
    let api = Api::start();
    let mut events = api.events();
    assert_eq!(events.next().0, "hello");

    api.devices.revoke("test").unwrap();

    events.end();
}

// --- The server and its clients -------------------------------------------------------

#[test]
fn a_client_is_listed_as_connected_while_it_follows_the_events() {
    let api = Api::start();
    let (_, before) = api.get("/clients");
    assert_eq!(before["clients"][0]["device"], "test");
    assert_eq!(before["clients"][0]["connected_since"], json!(null));
    assert_eq!(before["devices"][0]["name"], "test");

    let mut watching = api.events();
    assert_eq!(watching.next().0, "hello");
    let other = api.events();
    assert_eq!(watching.next().0, "clients_changed", "another one opened");
    assert!(api.get("/clients").1["clients"][0]["connected_since"].is_string());

    drop(other);
    assert_eq!(watching.next().0, "clients_changed", "and closed");
    drop(watching);
    let (_, after) = api.get("/clients");
    assert_eq!(after["clients"][0]["connected_since"], json!(null));
}

#[test]
fn the_server_describes_itself_and_its_database() {
    let (status, body) = Api::start().get("/server");
    assert_eq!(status, 200);
    assert_eq!(
        body["database"],
        json!({"path": "/data/goldman.db", "bytes": null})
    );
    assert!(body["pid"].is_number());
}

#[test]
fn logs_refuses_an_unknown_level() {
    let api = Api::start();

    let (status, body) = api.get("/logs?level=loud");

    assert_eq!(status, 400);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("level must be")
    );
}

// --- Schedule ------------------------------------------------------------------------

#[test]
fn schedule_lists_every_key_with_its_next_run() {
    let api = Api::start();

    let (status, body) = api.get("/schedule");

    assert_eq!(status, 200);
    let entries = body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), goldman::server::schedule::KEYS.len());
    let weekly = entries
        .iter()
        .find(|e| e["key"] == "report-weekly")
        .unwrap();
    assert_eq!(weekly["value"], "mon 07:05");
    assert_eq!(weekly["default"], true);
    assert!(weekly["next"].is_string());
}

#[test]
fn putting_a_key_saves_the_config_file_and_tells_the_clients() {
    let api = Api::start();
    let mut events = api.events();
    events.next();

    let (status, body) = api.put(
        "/schedule",
        &json!({"key": "report-weekly", "value": "fri 18:00"}),
    );

    assert_eq!(status, 200);
    let weekly = body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "report-weekly")
        .unwrap()
        .clone();
    assert_eq!(weekly["value"], "fri 18:00");
    assert_eq!(weekly["default"], false);
    assert_eq!(events.next().0, "schedule_changed");
    assert_eq!(
        api.fs.text(crate::fakes::api::CONFIG_FILE).unwrap(),
        "[schedule]\nreport-weekly = \"fri 18:00\"\n"
    );
    assert!(api.server.schedule.take_pending().is_some());
}

#[test]
fn putting_null_puts_the_key_back_to_its_default() {
    let api = Api::start();
    api.put("/schedule", &json!({"key": "backup", "value": "off"}));

    let (status, body) = api.put("/schedule", &json!({"key": "backup", "value": null}));

    assert_eq!(status, 200);
    let backup = body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "backup")
        .unwrap()
        .clone();
    assert_eq!(backup["value"], "03:30");
    assert_eq!(backup["default"], true);
}

#[test]
fn a_bad_schedule_value_is_refused_and_nothing_changes() {
    let api = Api::start();

    let (status, body) = api.put("/schedule", &json!({"key": "backup", "value": "25:00"}));

    assert_eq!(status, 422);
    assert_eq!(body["error"]["code"], "invalid");
    assert_eq!(api.fs.text(crate::fakes::api::CONFIG_FILE), None);
}

// --- Webhook health ------------------------------------------------------------------

#[test]
fn status_reports_the_webhook_loop() {
    let api = Api::start();

    let (_, before) = api.get("/status");
    api.server
        .health
        .pulled("2026-12-16T07:00:00Z".parse().unwrap());
    let (_, after) = api.get("/status");

    assert_eq!(before["webhooks"], json!({"state": "off"}));
    assert_eq!(
        after["webhooks"],
        json!({"state": "running", "since": "2026-12-16T07:00:00Z"})
    );
}

#[test]
fn every_answer_carries_a_warning_while_the_webhook_loop_is_failing() {
    let api = Api::start();
    let warning = |api: &Api| {
        let (_, headers, _) = api.send("GET", "/categories", &api.token, None);
        headers
            .into_iter()
            .find(|(n, _)| n == goldman::protocol::WARNING_HEADER)
            .map(|(_, v)| v)
    };

    let healthy = warning(&api);
    for _ in 0..3 {
        api.server.health.pull_failed(
            "PERMISSION_DENIED\non the subscription",
            "2026-12-16T07:00:00Z".parse().unwrap(),
        );
    }
    let failing = warning(&api).unwrap();

    assert_eq!(healthy, None);
    assert!(
        failing.contains("PERMISSION_DENIED on the subscription"),
        "{failing}"
    );
}

#[test]
fn jobs_need_a_token() {
    let api = Api::start();

    let reply = api.get_without_token("/jobs");

    assert_eq!(reply.status, 401);
    assert_eq!(reply.json()["error"]["code"], "unauthorized");
}

#[test]
fn the_endpoints_that_need_secrets_are_unavailable_without_them() {
    let api = Api::start();
    for path in [
        "/sync",
        "/email/test",
        "/alerts/check",
        "/alerts/test",
        "/classify",
        "/link/token",
        "/items/webhook",
        "/items/item-1/fire-webhook",
    ] {
        let (status, body) = api.post(path, &json!({}));
        assert_eq!(status, 503, "{path}");
        assert_eq!(body["error"]["code"], "unavailable");
    }
    for path in [
        "/link/duplicates",
        "/link/update-done",
        "/link/items/item-1/reset-login",
        "/link/import",
    ] {
        assert_eq!(api.post(path, &json!({"item_id": "x"})).0, 503, "{path}");
    }
    for path in ["/recurring", "/doctor", "/link/items", "/link/status"] {
        assert_eq!(api.get(path).0, 503, "{path}");
    }
    assert_eq!(api.delete("/link/items/item-1").0, 503);
}

#[test]
fn the_link_endpoints_pass_their_arguments_on() {
    let (api, ops) = with_ops();

    let items = api.get("/link/items");
    let duplicates = api.post("/link/duplicates", &json!({"metadata": {"a": 1}}));
    let done = api.post("/link/update-done", &json!({"item_id": "item-1"}));
    let status = api.get("/link/status");
    let removed = api.delete("/link/items/item%201");
    let reset = api.post("/link/items/item-1/reset-login", &json!({}));
    let preview = api.upload("/link/import?dry_run=true", b"{}".to_vec());
    let imported = api.upload("/link/import", b"{}".to_vec());

    assert_eq!(
        items,
        (
            200,
            json!({"environment": "sandbox", "location": "the store", "items": []})
        )
    );
    assert_eq!(duplicates, (200, json!({"duplicates": []})));
    assert_eq!(
        done,
        (200, json!({"item_id": "item-1", "warnings": ["a warning"]}))
    );
    assert_eq!(
        status,
        (
            200,
            json!({"items": [{"item_id": "item-1", "status": "ok"}]})
        )
    );
    assert_eq!(removed, (200, json!({"item_id": "item 1"})));
    assert_eq!(reset, (200, json!({"item_id": "item-1"})));
    assert_eq!((preview.0, imported.0), (200, 200));
    assert_eq!(
        *ops.calls.lock().unwrap(),
        [
            "link_items",
            r#"duplicates {"a":1}"#,
            "update_done item-1",
            "status",
            "remove item 1",
            "reset_login item-1",
            "import {} true",
            "import {} false",
        ]
    );
}

#[test]
fn an_upload_that_is_not_text_is_refused() {
    let (api, ops) = with_ops();

    let (status, body) = api.upload("/link/import", vec![0xff, 0xfe]);

    assert_eq!(status, 422);
    assert_eq!(body["error"]["message"], "The upload is not valid JSON");
    assert!(ops.calls.lock().unwrap().is_empty());
}

#[test]
fn a_query_runs_on_the_database_and_a_bad_one_is_unprocessable() {
    let api = Api::start();

    let (status, body) = api.post("/db/query", &json!({"sql": "select 1"}));
    let (bad, error) = api.post("/db/query", &json!({"sql": "nonsense"}));

    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({"columns": ["id", "name"], "rows": [[1, "groceries"], [22, null]], "truncated": false})
    );
    assert_eq!(bad, 422);
    assert_eq!(error["error"]["message"], "near \"nonsense\": syntax error");
}

#[test]
fn a_download_is_the_database_file() {
    let api = Api::start();

    let (status, headers, body) = api.send("GET", "/db/download", &api.token, None);

    assert_eq!(status, 200);
    assert!(headers.contains(&(
        "content-type".to_owned(),
        "application/octet-stream".to_owned()
    )));
    assert_eq!(body, crate::fakes::api::SNAPSHOT);
}

/// An `Operations` that records its calls and answers from fixed values.
#[derive(Default)]
struct FakeOps {
    calls: std::sync::Mutex<Vec<String>>,
    fail_with: std::sync::Mutex<Option<goldman::Error>>,
}

impl FakeOps {
    fn note(&self, call: String) -> goldman::Result<()> {
        self.calls.lock().unwrap().push(call);
        match self.fail_with.lock().unwrap().take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl goldman::server::services::Operations for FakeOps {
    fn environment(&self) -> Option<String> {
        Some("sandbox".to_owned())
    }
    fn sync_now(
        &self,
        item_id: Option<&str>,
        refresh: bool,
    ) -> goldman::Result<goldman::server::services::SyncReport> {
        self.note(format!("sync {item_id:?} {refresh}"))?;
        Ok(goldman::server::services::SyncReport {
            ok: true,
            ..Default::default()
        })
    }
    fn email_test(&self) -> goldman::Result<Vec<String>> {
        self.note("email".to_owned())?;
        Ok(vec!["me@example.com".to_owned()])
    }
    fn send_report(
        &self,
        kind: goldman::server::schedule::ReportKind,
        period_of: Option<jiff::civil::Date>,
        force: bool,
    ) -> goldman::Result<goldman::server::services::ReportSent> {
        self.note(format!("report {kind:?} {period_of:?} {force}"))?;
        Ok(goldman::server::services::ReportSent {
            outcome: goldman::server::services::ReportOutcome::Sent,
            period: "November 2026".to_owned(),
        })
    }
    fn check_alerts(
        &self,
        dry_run: bool,
    ) -> goldman::Result<goldman::server::services::AlertReport> {
        self.note(format!("alerts {dry_run}"))?;
        Ok(goldman::server::services::AlertReport::default())
    }
    fn alerts_test(&self) -> goldman::Result<Vec<String>> {
        self.note("alerts_test".to_owned())?;
        Ok(vec!["me@example.com".to_owned()])
    }
    fn reclassify(
        &self,
        which: goldman::domain::classify::Redo,
        source: Option<goldman::server::services::RedoSource>,
        method: goldman::domain::classify::Method,
    ) -> goldman::Result<goldman::server::services::Reclassified> {
        self.note(format!(
            "reclassify {} {source:?} {method:?}",
            named(&which)
        ))?;
        Ok(goldman::server::services::Reclassified {
            summary: "Categorized 0".to_owned(),
            alerts: None,
            examined: 0,
            changed: 0,
            waiting: 0,
            failed: 0,
            moves: Vec::new(),
        })
    }
    fn reclassify_progress(&self) -> goldman::server::services::RedoState {
        let counts = |done| goldman::domain::classify::RedoProgress {
            total: 9,
            done,
            ..Default::default()
        };
        goldman::server::services::RedoState {
            progress: Some(counts(4)),
            last: Some(counts(9)),
        }
    }
    fn preview_reclassify(
        &self,
        which: goldman::domain::classify::Redo,
        source: Option<goldman::server::services::RedoSource>,
        method: goldman::domain::classify::Method,
    ) -> goldman::Result<goldman::domain::classify::RedoPreview> {
        self.note(format!("preview {} {source:?} {method:?}", named(&which)))?;
        Ok(goldman::domain::classify::RedoPreview {
            examined: 3,
            by_hand: 2,
            inherited: 1,
            ..Default::default()
        })
    }
    fn link_token(&self, item_id: Option<&str>) -> goldman::Result<String> {
        self.note(format!("link_token {item_id:?}"))?;
        Ok("link-token-1".to_owned())
    }
    fn link_exchange(
        &self,
        public_token: &str,
        metadata: &Value,
        replaces: &[String],
    ) -> goldman::Result<goldman::protocol::LinkResult> {
        self.note(format!("exchange {public_token} {metadata} {replaces:?}"))?;
        Ok(goldman::protocol::LinkResult {
            item_id: "item-9".to_owned(),
            institution_name: Some("Bank".to_owned()),
            accounts: vec!["Checking".to_owned()],
            warnings: Vec::new(),
        })
    }
    fn set_webhooks(
        &self,
        item_ids: Option<&[String]>,
    ) -> goldman::Result<goldman::server::services::WebhookOutcome> {
        self.note(format!("webhooks {item_ids:?}"))?;
        Ok(goldman::server::services::WebhookOutcome {
            url: "https://relay.example/w".to_owned(),
            environment: "sandbox".to_owned(),
            items: vec![goldman::server::services::WebhookItem {
                name: "Bank (item-1)".to_owned(),
                error: None,
            }],
        })
    }
    fn fire_webhook(&self, item_id: &str, code: &str) -> goldman::Result<String> {
        self.note(format!("fire {item_id} {code}"))?;
        Ok("fired".to_owned())
    }
    fn recurring(
        &self,
        inflows: bool,
        include_ended: bool,
    ) -> goldman::Result<goldman::server::services::RecurringReport> {
        self.note(format!("recurring {inflows} {include_ended}"))?;
        Ok(goldman::server::services::RecurringReport {
            streams: Vec::new(),
            monthly_total: "$0.00".to_owned(),
            errors: Vec::new(),
        })
    }
    fn doctor(&self) -> Vec<goldman::doctor::Check> {
        self.calls.lock().unwrap().push("doctor".to_owned());
        vec![
            goldman::doctor::Check::new("config", goldman::doctor::Status::Ok, "/c.toml"),
            goldman::doctor::Check::new("smtp", goldman::doctor::Status::Fail, "down"),
        ]
    }
    fn link_items(&self) -> goldman::Result<goldman::server::services::LinkedItems> {
        self.note("link_items".to_owned())?;
        Ok(goldman::server::services::LinkedItems {
            environment: "sandbox".to_owned(),
            location: "the store".to_owned(),
            items: Vec::new(),
        })
    }
    fn link_duplicates(
        &self,
        metadata: &Value,
    ) -> goldman::Result<Vec<goldman::protocol::LinkedView>> {
        self.note(format!("duplicates {metadata}"))?;
        Ok(Vec::new())
    }
    fn link_update_done(&self, item_id: &str) -> goldman::Result<Vec<String>> {
        self.note(format!("update_done {item_id}"))?;
        Ok(vec!["a warning".to_owned()])
    }
    fn link_status(&self) -> goldman::Result<Vec<goldman::server::services::ItemState>> {
        self.note("status".to_owned())?;
        Ok(vec![goldman::server::services::ItemState {
            item_id: "item-1".to_owned(),
            status: "ok".to_owned(),
        }])
    }
    fn link_remove(&self, item_id: &str) -> goldman::Result<()> {
        self.note(format!("remove {item_id}"))
    }
    fn link_reset_login(&self, item_id: &str) -> goldman::Result<()> {
        self.note(format!("reset_login {item_id}"))
    }
    fn link_import(
        &self,
        document: &str,
        dry_run: bool,
    ) -> goldman::Result<goldman::server::services::LinkImport> {
        self.note(format!("import {document} {dry_run}"))?;
        Ok(goldman::server::services::LinkImport::default())
    }
}

fn named(which: &goldman::domain::classify::Redo) -> String {
    match which {
        goldman::domain::classify::Redo::Between { since, until } => {
            format!("{since:?}..{until:?}")
        }
        goldman::domain::classify::Redo::Ids(ids) => ids.join(","),
    }
}

fn with_ops() -> (Api, Arc<FakeOps>) {
    let ops = Arc::new(FakeOps::default());
    (Api::start_with(Some(ops.clone())), ops)
}

#[test]
fn classify_passes_the_date_and_source_on() {
    let (api, ops) = with_ops();

    let (status, body) = api.post(
        "/classify",
        &json!({"since": "2026-11-01", "source": "jev"}),
    );

    assert_eq!((status, &body["summary"]), (200, &json!("Categorized 0")));
    assert_eq!(
        ops.calls.lock().unwrap()[0],
        "reclassify Some(2026-11-01)..None Some(Jev) Both"
    );
}

#[test]
fn classify_and_its_preview_take_an_end_date_and_a_method() {
    let (api, ops) = with_ops();
    let body = json!({"since": "2026-11-01", "until": "2026-11-30", "method": "rules"});

    assert_eq!(api.post("/classify", &body).0, 200);
    assert_eq!(api.post("/classify/preview", &body).0, 200);

    let asked = "Some(2026-11-01)..Some(2026-11-30) None Rules";
    assert_eq!(
        *ops.calls.lock().unwrap(),
        [format!("reclassify {asked}"), format!("preview {asked}")]
    );
}

#[test]
fn classify_refuses_an_unknown_method() {
    let (api, ops) = with_ops();

    let (status, body) = api.post("/classify", &json!({"method": "neither"}));

    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "bad_request");
    assert!(ops.calls.lock().unwrap().is_empty());
}

#[test]
fn classify_without_a_body_redoes_everything() {
    let (api, ops) = with_ops();

    assert_eq!(api.post("/classify", &json!({})).0, 200);

    assert_eq!(
        ops.calls.lock().unwrap()[0],
        "reclassify None..None None Both"
    );
}

#[test]
fn classify_progress_says_how_far_the_run_has_got() {
    let (api, _) = with_ops();

    let (status, body) = api.get("/classify/progress");

    assert_eq!(status, 200);
    assert_eq!(body["progress"]["stage"], "collecting");
    assert_eq!(
        (&body["progress"]["done"], &body["progress"]["total"]),
        (&json!(4), &json!(9))
    );
    assert_eq!(body["last"]["done"], 9);
}

#[test]
fn classify_selected_redoes_only_the_chosen_ones() {
    let (api, ops) = with_ops();

    assert_eq!(
        api.post("/classify/selected", &json!({"ids": ["a", "b"]}))
            .0,
        200
    );
    assert_eq!(
        api.post(
            "/classify/selected/preview",
            &json!({"ids": ["a"], "method": "model"})
        )
        .0,
        200
    );
    assert_eq!(api.post("/classify/selected", &json!({"ids": []})).0, 422);

    assert_eq!(
        *ops.calls.lock().unwrap(),
        ["reclassify a,b None Both", "preview a None Model"]
    );
}

#[test]
fn previewing_classify_runs_nothing() {
    let (api, ops) = with_ops();

    let (status, body) = api.post("/classify/preview", &json!({"source": "rule"}));

    assert_eq!((status, &body["examined"]), (200, &json!(3)));
    assert_eq!(
        (&body["by_hand"], &body["inherited"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(
        *ops.calls.lock().unwrap(),
        ["preview None..None Some(Rule) Both"]
    );
}

#[test]
fn classify_refuses_an_unknown_source() {
    let (api, _) = with_ops();

    let (status, body) = api.post("/classify", &json!({"source": "manual"}));

    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "bad_request");
}

#[test]
fn a_link_token_is_returned_for_a_new_or_an_existing_item() {
    let (api, ops) = with_ops();

    let (status, body) = api.post("/link/token", &json!({}));
    api.post("/link/token", &json!({"item_id": "item-1"}));

    assert_eq!((status, &body["link_token"]), (200, &json!("link-token-1")));
    let calls = ops.calls.lock().unwrap();
    assert_eq!(calls[0], "link_token None");
    assert_eq!(calls[1], "link_token Some(\"item-1\")");
}

#[test]
fn an_exchange_passes_the_token_metadata_and_replaced_items_on() {
    let (api, ops) = with_ops();

    let (status, body) = api.post(
        "/link/exchange",
        &json!({"public_token": "p-1", "metadata": {"a": 1}, "replaces": ["item-1"]}),
    );

    assert_eq!(status, 200);
    assert_eq!(body["item_id"], "item-9");
    assert_eq!(body["accounts"], json!(["Checking"]));
    assert_eq!(
        ops.calls.lock().unwrap()[0],
        "exchange p-1 {\"a\":1} [\"item-1\"]"
    );
}

#[test]
fn an_exchange_needs_a_public_token() {
    let (api, _) = with_ops();

    assert_eq!(api.post("/link/exchange", &json!({})).0, 400);
}

#[test]
fn webhooks_go_to_every_item_unless_some_are_named() {
    let (api, ops) = with_ops();

    let (status, body) = api.post("/items/webhook", &json!({}));
    api.post("/items/webhook", &json!({"item_ids": ["item-1"]}));

    assert_eq!(
        (status, body["items"][0]["name"].clone()),
        (200, json!("Bank (item-1)"))
    );
    let calls = ops.calls.lock().unwrap();
    assert_eq!(calls[0], "webhooks None");
    assert_eq!(calls[1], "webhooks Some([\"item-1\"])");
}

#[test]
fn a_fired_webhook_defaults_to_the_sync_code() {
    let (api, ops) = with_ops();

    api.post("/items/item-1/fire-webhook", &json!({}));
    api.post(
        "/items/item-1/fire-webhook",
        &json!({"code": "DEFAULT_UPDATE"}),
    );

    let calls = ops.calls.lock().unwrap();
    assert_eq!(calls[0], "fire item-1 SYNC_UPDATES_AVAILABLE");
    assert_eq!(calls[1], "fire item-1 DEFAULT_UPDATE");
}

#[test]
fn recurring_takes_its_options_from_the_query() {
    let (api, ops) = with_ops();

    let (status, body) = api.get("/recurring?inflows=true&all=true");

    assert_eq!((status, &body["monthly_total"]), (200, &json!("$0.00")));
    assert_eq!(ops.calls.lock().unwrap()[0], "recurring true true");
    assert_eq!(api.get("/recurring").0, 200);
    assert_eq!(ops.calls.lock().unwrap()[1], "recurring false false");
}

#[test]
fn the_sample_alert_endpoint_calls_through() {
    let (api, ops) = with_ops();

    let (status, body) = api.post("/alerts/test", &json!({}));

    assert_eq!((status, &body["to"]), (200, &json!(["me@example.com"])));
    assert_eq!(ops.calls.lock().unwrap()[0], "alerts_test");
}

#[test]
fn the_doctor_lists_every_check_and_says_whether_all_passed() {
    let (api, _) = with_ops();

    let (status, body) = api.get("/doctor");

    assert_eq!(status, 200);
    assert_eq!(body["ok"], false);
    assert_eq!(body["checks"][1]["name"], "smtp");
    assert_eq!(body["checks"][1]["status"], "fail");
}

#[test]
fn operation_errors_map_to_statuses() {
    let (api, ops) = with_ops();
    let cases = [
        (
            goldman::Error::NotFound("No sandbox Item x".to_owned()),
            404,
            "not_found",
        ),
        (
            goldman::Error::Invalid("bad code".to_owned()),
            422,
            "invalid",
        ),
        (
            goldman::Error::Config("no url".to_owned()),
            422,
            "not_configured",
        ),
        (
            goldman::Error::Plaid(goldman::services::plaid::PlaidError::new("down")),
            502,
            "plaid",
        ),
        (
            goldman::Error::Secret("locked".to_owned()),
            503,
            "unavailable",
        ),
    ];

    for (error, status, code) in cases {
        *ops.fail_with.lock().unwrap() = Some(error);
        let (got, body) = api.post("/link/token", &json!({}));
        assert_eq!(
            (got, body["error"]["code"].as_str().unwrap()),
            (status, code)
        );
    }
}

// --- The month's plan and refunds ----------------------------------------------------

#[test]
fn the_plan_judges_each_budget_and_a_category_can_become_a_contribution() {
    let api = Api::start();
    api.category("Savings");
    api.put(
        "/budgets",
        &json!({"category": "Savings", "kind": "month", "cap": "100", "effective": "now"}),
    );
    let (status, body) = api.get("/budgets/plan");
    assert_eq!(status, 200);
    assert_eq!(body["budgets"][0]["standing"], "ok");
    assert_eq!(body["budgets"][0]["payments"], 0);
    assert_eq!(body["period"]["start"], "2026-11-01");

    let (status, body) = api.post(
        "/categories/contribution",
        &json!({"name": "savings", "contribution": true}),
    );
    assert_eq!((status, &body["is_contribution"]), (200, &json!(true)));
    let (_, body) = api.get("/budgets/plan");
    assert_eq!(body["budgets"][0]["standing"], "short");
    assert_eq!(body["contribution_target"], money("100.00"));
}

#[test]
fn the_paydays_are_read_changed_and_kept() {
    let api = Api::start();
    let (status, body) = api.get("/paydays");
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({
            "every": "two_weeks", "day": "2027-01-01",
            "next": ["2026-12-04", "2026-12-18", "2027-01-01"],
            "early_days": 2,
            "windows": [
                {"payday": "2026-12-04", "from": "2026-12-02", "until": "2026-12-06"},
                {"payday": "2026-12-18", "from": "2026-12-16", "until": "2026-12-20"},
                {"payday": "2027-01-01", "from": "2026-12-30", "until": "2027-01-03"},
            ],
        })
    );

    let (status, body) = api.put(
        "/paydays",
        &json!({"every": "month", "day": "2026-01-15", "early_days": 0}),
    );
    assert_eq!((status, &body["next"][0]), (200, &json!("2026-12-15")));
    assert_eq!(body["windows"][0]["from"], "2026-12-15");
    assert_eq!(api.get("/paydays").1, body);

    for bad in [
        json!({"every": "daily", "day": "2026-01-15"}),
        json!({"every": "month", "day": "soon"}),
        json!({"every": "month"}),
        json!({"every": "month", "day": "0001-01-01"}),
        json!({"every": "month", "day": "2026-01-15", "early_days": 6}),
    ] {
        let (status, _) = api.put("/paydays", &bad);
        assert!((400..500).contains(&status), "{bad}: {status}");
    }
    assert_eq!(api.get("/paydays").1, body);
}

#[test]
fn a_refund_is_linked_shown_on_both_rows_and_unlinked() {
    let api = Api::start();
    let mut tx = api.db.begin().unwrap();
    seed_account(&mut tx);
    tx.upsert_transaction(&txn("buy", "15.00", day(2026, 11, 3)))
        .unwrap();
    tx.upsert_transaction(&txn("back", "-15.00", day(2026, 11, 9)))
        .unwrap();
    tx.commit().unwrap();

    let (_, body) = api.get("/transactions/back/refund-candidates");
    assert_eq!(body[0]["transaction"]["transaction_id"], "buy");
    assert_eq!(body[0]["likeness"], "same_merchant_and_amount");

    let (status, _) = api.put("/transactions/back/refund", &json!({"purchase_id": "buy"}));
    assert_eq!(status, 200);
    let (_, rows) = api.get("/transactions?linked=true");
    assert_eq!(rows[0]["refund_of"]["transaction_id"], "buy");
    assert_eq!(rows[1]["refunds"][0]["transaction_id"], "back");
    assert_eq!(
        api.get("/transactions/buy/linked").1,
        json!(["buy", "back"])
    );

    let (_, body) = api.delete("/transactions/buy/refund");
    assert_eq!(body, json!({"removed": 1}));
    assert_eq!(api.get("/transactions?linked=true").1, json!([]));
    let (status, _) = api.put("/transactions/buy/refund", &json!({"purchase_id": "back"}));
    assert_eq!(status, 422);
}
