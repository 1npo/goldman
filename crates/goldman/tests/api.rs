//! The API's endpoints, called over HTTPS against a server on a temporary database.

#[path = "support/amazon.rs"]
mod amazon;
mod support;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use goldman::domain::FixedClock;
use goldman::domain::categories::add_category;
use goldman::domain::{
    BalanceSnapshot, Classification, ClassificationSource, Item, ItemStatus, LinkMethod,
    SyncCursor, TransactionLink,
};
use goldman::server::{DeviceStore, RunningServer, ServerOptions};
use goldman::storage::{Database, SqliteDb, Tx};
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use support::*;

/// A server on a fresh database, a client that trusts it, and a device token.
struct Api {
    server: RunningServer,
    client: Client,
    token: String,
    db: SqliteDb,
    clock: Arc<FixedClock>,
    _dir: tempfile::TempDir,
}

impl Api {
    fn start() -> Self {
        Self::start_with(None)
    }

    fn start_with(jobs: Option<Arc<dyn goldman::server::schedule::JobRunner>>) -> Self {
        Self::start_full(jobs, None)
    }

    fn start_full(
        jobs: Option<Arc<dyn goldman::server::schedule::JobRunner>>,
        ops: Option<Arc<dyn goldman::server::services::Operations>>,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteDb::open(&dir.path().join("goldman.db")).unwrap();
        let clock = Arc::new(FixedClock::new(t0(), TimeZone::UTC));
        let server = RunningServer::start(&ServerOptions {
            data_dir: dir.path().to_path_buf(),
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            database: db.path().to_path_buf(),
            clock: clock.clone(),
            week_start: Weekday::Monday,
            schedule: goldman::server::schedule::Schedule::default(),
            jobs,
            poll: std::time::Duration::from_millis(100),
            events: goldman::server::Bus::new(),
            listen: None,
            ops,
        })
        .unwrap();
        let token = DeviceStore::new(dir.path()).add("test").unwrap();
        let pem = std::fs::read(dir.path().join("server-cert.pem")).unwrap();
        let client = Client::builder()
            .tls_certs_only([reqwest::Certificate::from_pem(&pem).unwrap()])
            .build()
            .unwrap();
        Self {
            server,
            client,
            token,
            db,
            clock,
            _dir: dir,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("https://{}/api/v1{path}", self.server.addr())
    }

    fn get(&self, path: &str) -> (u16, Value) {
        let response = self
            .client
            .get(self.url(path))
            .bearer_auth(&self.token)
            .send()
            .unwrap();
        (response.status().as_u16(), response.json().unwrap())
    }

    fn put(&self, path: &str, body: &Value) -> (u16, Value) {
        let response = self
            .client
            .put(self.url(path))
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .unwrap();
        (response.status().as_u16(), response.json().unwrap())
    }

    /// The server-sent events, one `(event, data)` pair at a time.
    fn events(&self) -> Events {
        let response = self
            .client
            .get(self.url("/events"))
            .bearer_auth(&self.token)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .unwrap();
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        Events(std::io::BufReader::new(response))
    }

    /// Adds a category.
    fn category(&self, name: &str) {
        let mut tx = self.db.begin().unwrap();
        add_category(&mut tx, name, true, false).unwrap();
        tx.commit().unwrap();
    }
}

struct Events(std::io::BufReader<reqwest::blocking::Response>);

impl Events {
    fn next(&mut self) -> (String, Value) {
        use std::io::BufRead;
        let (mut name, mut data) = (String::new(), String::new());
        loop {
            let mut line = String::new();
            assert!(self.0.read_line(&mut line).unwrap() > 0, "the stream ended");
            let line = line.trim_end();
            if let Some(v) = line.strip_prefix("event:") {
                v.trim().clone_into(&mut name);
            } else if let Some(v) = line.strip_prefix("data:") {
                v.trim().clone_into(&mut data);
            } else if line.is_empty() && !name.is_empty() {
                return (name, serde_json::from_str(&data).unwrap());
            }
        }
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
            {"institution": "First Platypus Bank", "last_synced_at": "2026-11-21T14:00:00Z"},
            {"institution": "Second Bank", "last_synced_at": null},
        ])
    );
    assert_eq!(body["attention"].as_array().unwrap().len(), 1);
    assert_eq!(body["attention"][0]["item_id"], "item-2");
    assert_eq!(body["attention"][0]["status"], "login_required");
    assert_eq!(body["review_count"], 1);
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

fn delete(api: &Api, path: &str) -> (u16, Value) {
    let response = api
        .client
        .delete(api.url(path))
        .bearer_auth(&api.token)
        .send()
        .unwrap();
    (response.status().as_u16(), response.json().unwrap())
}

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

    let (status, body) = delete(&api, "/transactions/d1/link");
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

    delete(&api, "/transactions/t3/link");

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

    let (status, body) = api.put(
        "/transactions/t3/category",
        &json!({"category_id": dining, "rule": options[2]["rule"]}),
    );

    assert_eq!(status, 200);
    assert_eq!(body["rule"]["pattern"], "Mystery");
    assert_eq!(body["also_classified"], 1);
    let (_, rows) = api.get("/transactions?only_ids=t5");
    assert_eq!(rows[0]["category"]["name"], "Dining");
    assert_eq!(rows[0]["source"], "rule");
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
    assert_eq!(rows[1]["worth"], money("1000.00"));
    assert_eq!(body["net_worth"]["assets"], money("1000.00"));
    assert_eq!(body["net_worth"]["liabilities"], money("250.00"));
    assert_eq!(body["series"].as_array().unwrap().len(), 1);
}

// --- Managing categories and rules ---------------------------------------------------

fn post(api: &Api, path: &str, body: &Value) -> (u16, Value) {
    let response = api
        .client
        .post(api.url(path))
        .bearer_auth(&api.token)
        .json(body)
        .send()
        .unwrap();
    (response.status().as_u16(), response.json().unwrap())
}

#[test]
fn budget_categories_can_be_added_renamed_and_archived() {
    let api = Api::start();
    let mut events = api.events();
    events.next();

    let (status, body) = post(
        &api,
        "/categories",
        &json!({"name": " Pets ", "counts_toward_spend": true, "with_transaction_category": true}),
    );
    assert_eq!((status, body["name"].as_str()), (200, Some("Pets")));
    assert_eq!(events.next().0, "categories_changed");
    assert_eq!(
        post(&api, "/categories", &json!({"name": "pets"})).0,
        409,
        "names are unique ignoring case"
    );
    let (status, body) = post(
        &api,
        "/categories/rename",
        &json!({"old": "Pets", "new": "Animals"}),
    );
    assert_eq!((status, body["name"].as_str()), (200, Some("Animals")));
    let (status, body) = post(&api, "/categories/archive", &json!({"name": "Animals"}));
    assert_eq!(status, 422, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("transaction categories")
    );
    post(
        &api,
        "/transaction-categories/archive",
        &json!({"name": "Pets"}),
    );
    let (status, body) = post(&api, "/categories/archive", &json!({"name": "Animals"}));
    assert_eq!(status, 200, "{body}");
    assert!(body["archived_at"].is_string());
    assert_eq!(names(&api.get("/categories").1), Vec::<&str>::new());
}

#[test]
fn the_default_categories_can_be_created_and_the_command_is_safe_to_repeat() {
    let api = Api::start();

    let (_, first) = post(
        &api,
        "/categories/init",
        &json!({"with_transaction_categories": true}),
    );
    let (_, again) = post(
        &api,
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

    let (status, body) = post(
        &api,
        "/transaction-categories",
        &json!({"name": "pizza", "budget_category": "Food", "hint": "takeaway"}),
    );
    assert_eq!(
        (status, body["description"].as_str()),
        (200, Some("takeaway"))
    );
    let (_, moved) = post(
        &api,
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
    assert_eq!(moved["budget_category_id"], home["id"]);
    let (_, described) = post(
        &api,
        "/transaction-categories/describe",
        &json!({"name": "pizza"}),
    );
    assert_eq!(described["description"], Value::Null);
    let (_, renamed) = post(
        &api,
        "/transaction-categories/rename",
        &json!({"old": "pizza", "new": "takeout"}),
    );
    assert_eq!(renamed["name"], "takeout");
    let (status, _) = post(
        &api,
        "/transaction-categories/archive",
        &json!({"name": "takeout"}),
    );
    assert_eq!(status, 200);
    assert_eq!(
        post(
            &api,
            "/transaction-categories/archive",
            &json!({"name": "nope"})
        )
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

    let (status, rule) = post(
        &api,
        "/rules",
        &json!({"field": "merchant", "match_kind": "contains", "pattern": "cafe", "category": "Dining", "priority": 5}),
    );
    assert_eq!(status, 200, "{rule}");
    assert_eq!(rule["transaction_category_id"], dining);
    assert_eq!(rule["created_from"], "user");
    post(
        &api,
        "/rules",
        &json!({"field": "name", "match_kind": "exact", "pattern": "X", "category": "Dining", "priority": 1}),
    );
    let bad = post(
        &api,
        "/rules",
        &json!({"field": "name", "match_kind": "regex", "pattern": "(", "category": "Dining"}),
    );
    assert_eq!(
        (bad.0, bad.1["error"]["code"].as_str()),
        (422, Some("invalid"))
    );

    let patterns = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|r| r["pattern"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(patterns(&api.get("/rules").1), ["X", "cafe"]);
    let id = rule["id"].as_i64().unwrap();
    post(&api, &format!("/rules/{id}/disable"), &json!({}));
    assert_eq!(patterns(&api.get("/rules").1), ["X"]);
    assert_eq!(
        patterns(&api.get("/rules?include_disabled=true").1),
        ["X", "cafe"]
    );
    post(&api, &format!("/rules/{id}/enable"), &json!({}));
    assert_eq!(patterns(&api.get("/rules").1), ["X", "cafe"]);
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

    let (status, body) = post(&api, "/reconcile", &json!({"dry_run": true}));

    assert_eq!(status, 200);
    assert_eq!(body["linked"], json!([]));
    assert_eq!(body["dropped_stale"], 0);
    assert!(body["unmatched_charges"].is_array());
    let (status, _) = post(&api, "/reconcile", &json!({"since": "2026-01-01"}));
    assert_eq!(status, 200);
    assert_eq!(post(&api, "/reconcile", &json!({"since": "soon"})).0, 400);
}

#[test]
fn the_database_path_and_migration_state_are_reported() {
    let api = Api::start();

    let (_, path) = api.get("/db/path");
    let (status, migrated) = post(&api, "/db/migrate", &json!({}));

    assert_eq!(path["path"], api.db.path().to_str().unwrap());
    assert_eq!(status, 200);
    assert!(migrated["version"].as_u64().unwrap() >= 9);
}

#[test]
fn a_backup_is_a_timestamped_copy_beside_the_database() {
    let api = Api::start();

    let (status, body) = post(&api, "/db/backup", &json!({"keep": 3}));

    assert_eq!(status, 200);
    let copy = std::path::PathBuf::from(body["path"].as_str().unwrap());
    assert_eq!(
        copy.parent().unwrap(),
        api.db.path().parent().unwrap().join("backups")
    );
    assert_eq!(copy.file_name().unwrap(), "goldman-20261121-120000.db");
    assert!(copy.exists());
    assert_eq!(body["deleted"], json!([]));
}

// --- Importing an Amazon export ------------------------------------------------------

fn upload(api: &Api, query: &str, file: &std::path::Path) -> (u16, Value) {
    let response = api
        .client
        .post(api.url(&format!("/import/amazon{query}")))
        .bearer_auth(&api.token)
        .body(std::fs::read(file).unwrap())
        .send()
        .unwrap();
    (response.status().as_u16(), response.json().unwrap())
}

#[test]
fn an_uploaded_amazon_export_is_imported_and_a_dry_run_writes_nothing() {
    let api = Api::start();
    let dir = tempfile::tempdir().unwrap();
    let export = amazon::export(dir.path(), &[amazon::order(&[])], &[]);

    let (status, dry) = upload(&api, "?all=true&dry_run=true", &export);
    assert_eq!(status, 200, "{dry}");
    assert_eq!(api.get("/transactions").1, json!([]));

    let (status, done) = upload(&api, "?all=true", &export);
    assert_eq!(status, 200, "{done}");
    assert_eq!(done["applied"]["lines"]["added"], 1);
    let (_, rows) = api.get("/transactions");
    assert_eq!(rows[0]["transaction"]["account_id"], "amazon-orders");
    assert_eq!(rows[0]["is_detail"], true);
}

#[test]
fn something_that_is_not_an_export_is_refused() {
    let api = Api::start();
    let dir = tempfile::tempdir().unwrap();
    let junk = dir.path().join("junk.zip");
    std::fs::write(&junk, "not a zip").unwrap();

    let (status, body) = upload(&api, "?all=true", &junk);

    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (422, Some("invalid"))
    );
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

struct Recorder(std::sync::Mutex<Vec<String>>);

impl goldman::server::schedule::JobRunner for Recorder {
    fn run(&self, job: goldman::server::schedule::Job) -> goldman::server::schedule::JobResult {
        self.0.lock().unwrap().push(job.name());
        goldman::server::schedule::JobResult::Done(format!("ran {}", job.name()))
    }
}

#[test]
fn a_scheduled_job_runs_is_listed_and_announced() {
    let runner = Arc::new(Recorder(std::sync::Mutex::default()));
    let api = Api::start_with(Some(runner.clone()));
    let mut events = api.events();
    assert_eq!(events.next().0, "hello");
    assert_eq!(api.get("/jobs").1["runs"].as_array().unwrap().len(), 0);

    // t0 is 2026-11-22 (UTC) at some time of day; move past the next backup time.
    api.clock.advance(jiff::SignedDuration::from_hours(25));

    assert_eq!(events.next().0, "job_finished");
    let (status, body) = api.get("/jobs");
    assert_eq!(status, 200);
    let runs = body["runs"].as_array().unwrap();
    assert!(!runs.is_empty());
    assert_eq!(runs[0]["status"], "ok");
    assert!(runs.iter().any(|r| r["job"] == "backup"));
    assert!(runner.0.lock().unwrap().contains(&"backup".to_owned()));
}

#[test]
fn jobs_need_a_token() {
    let api = Api::start();
    let response = api.client.get(api.url("/jobs")).send().unwrap();
    assert_eq!(response.status().as_u16(), 401);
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
        let response = api
            .client
            .post(api.url(path))
            .bearer_auth(&api.token)
            .json(&json!({}))
            .send()
            .unwrap();
        assert_eq!(response.status().as_u16(), 503, "{path}");
        let body: Value = response.json().unwrap();
        assert_eq!(body["error"]["code"], "unavailable");
    }
    for path in ["/recurring", "/doctor"] {
        assert_eq!(api.get(path).0, 503, "{path}");
    }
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
    fn sync_now(&self, refresh: bool) -> goldman::Result<goldman::server::services::SyncOutcome> {
        self.note(format!("sync {refresh}"))?;
        Ok(goldman::server::services::SyncOutcome {
            ok: true,
            message: "synced".to_owned(),
        })
    }
    fn email_test(&self) -> goldman::Result<String> {
        self.note("email".to_owned())?;
        Ok("sent".to_owned())
    }
    fn send_report(
        &self,
        kind: goldman::server::schedule::ReportKind,
        period_of: Option<jiff::civil::Date>,
        force: bool,
    ) -> goldman::Result<String> {
        self.note(format!("report {kind:?} {period_of:?} {force}"))?;
        Ok("sent".to_owned())
    }
    fn check_alerts(&self, dry_run: bool) -> goldman::Result<String> {
        self.note(format!("alerts {dry_run}"))?;
        Ok("none".to_owned())
    }
    fn alerts_test(&self) -> goldman::Result<String> {
        self.note("alerts_test".to_owned())?;
        Ok("sample sent".to_owned())
    }
    fn reclassify(
        &self,
        since: Option<jiff::civil::Date>,
        source: Option<goldman::server::services::RedoSource>,
    ) -> goldman::Result<String> {
        self.note(format!("reclassify {since:?} {source:?}"))?;
        Ok("Classified 0".to_owned())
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
    ) -> goldman::Result<goldman::server::services::LinkResult> {
        self.note(format!("exchange {public_token} {metadata} {replaces:?}"))?;
        Ok(goldman::server::services::LinkResult {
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
            updated: 1,
            failed: Vec::new(),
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
}

fn with_ops() -> (Api, Arc<FakeOps>) {
    let ops = Arc::new(FakeOps::default());
    (Api::start_full(None, Some(ops.clone())), ops)
}

impl Api {
    fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        let response = self
            .client
            .post(self.url(path))
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .unwrap();
        (response.status().as_u16(), response.json().unwrap())
    }
}

#[test]
fn classify_passes_the_date_and_source_on() {
    let (api, ops) = with_ops();

    let (status, body) = api.post(
        "/classify",
        &json!({"since": "2026-11-01", "source": "jev"}),
    );

    assert_eq!((status, &body["message"]), (200, &json!("Classified 0")));
    assert_eq!(
        ops.calls.lock().unwrap()[0],
        "reclassify Some(2026-11-01) Some(Jev)"
    );
}

#[test]
fn classify_without_a_body_redoes_everything() {
    let (api, ops) = with_ops();

    assert_eq!(api.post("/classify", &json!({})).0, 200);

    assert_eq!(ops.calls.lock().unwrap()[0], "reclassify None None");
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

    assert_eq!((status, body["updated"].clone()), (200, json!(1)));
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

    assert_eq!((status, &body["message"]), (200, &json!("sample sent")));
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
