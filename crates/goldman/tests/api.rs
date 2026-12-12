//! The API's endpoints, called over HTTPS against a server on a temporary database.

mod support;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use goldman::domain::FixedClock;
use goldman::domain::categories::add_category;
use goldman::domain::{Item, ItemStatus, SyncCursor};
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
    _dir: tempfile::TempDir,
}

impl Api {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteDb::open(&dir.path().join("goldman.db")).unwrap();
        let clock = FixedClock::new(t0(), TimeZone::UTC);
        let server = RunningServer::start(&ServerOptions {
            data_dir: dir.path().to_path_buf(),
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            database: db.path().to_path_buf(),
            clock: Arc::new(clock),
            week_start: Weekday::Monday,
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
                name = v.trim().to_owned();
            } else if let Some(v) = line.strip_prefix("data:") {
                data = v.trim().to_owned();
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
    gone.name = "Closed".to_owned();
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
