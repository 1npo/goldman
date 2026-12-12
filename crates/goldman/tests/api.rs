//! The API's endpoints, called over HTTPS against a server on a temporary database.

mod support;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use goldman::domain::FixedClock;
use goldman::domain::budgets::{Effective, NewBudget, set_budget};
use goldman::domain::categories::add_category;
use goldman::domain::{Money, PeriodKind};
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

    fn get(&self, path: &str) -> (u16, Value) {
        let response = self
            .client
            .get(format!("https://{}/api/v1{path}", self.server.addr()))
            .bearer_auth(&self.token)
            .send()
            .unwrap();
        (response.status().as_u16(), response.json().unwrap())
    }
}

// --- Budgets -------------------------------------------------------------------------

#[test]
fn budgets_lists_each_cap_with_what_was_spent_in_the_period() {
    let api = Api::start();
    let mut tx = api.db.begin().unwrap();
    add_category(&mut tx, "Groceries", true, false).unwrap();
    set_budget(
        &mut tx,
        "Groceries",
        NewBudget {
            kind: PeriodKind::Month,
            cap: Money::parse("500").unwrap(),
            when: Effective::CurrentPeriod,
            thresholds: None,
        },
        day(2026, 11, 22),
        Weekday::Monday,
    )
    .unwrap();
    tx.commit().unwrap();

    let (status, body) = api.get("/budgets?kind=month&date=2026-11-22");

    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!([{
            "category": "Groceries",
            "kind": "month",
            "cap": "500.00",
            "spent": "0.00",
            "remaining": "500.00",
            "fraction": 0.0,
        }])
    );
}
