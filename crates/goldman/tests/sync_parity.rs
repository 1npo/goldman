//! Phase 3's acceptance check: a sync against canned Plaid answers leaves the database
//! as the Python sync leaves it, given the same answers.
//!
//! `scripts/sync-snapshot.py` runs `tests/fixtures/sync-parity/scenario.json` through
//! the Python build and writes every table to `expected.json`. This runs the same
//! steps through the Rust sync. Each side parses Plaid's JSON with its own code.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use goldman::domain::FixedClock;
use goldman::domain::categories::init_categories;
use goldman::domain::classify::{DEFAULT_PFC_SEEDS, init_rules};
use goldman::domain::recurring::RecurringStream;
use goldman::secrets::Secret;
use goldman::services::plaid::{
    AccountInfo, ItemInfo, Plaid, PlaidError, PlaidResult, SyncPage, sync_page,
};
use goldman::storage::{Database, SqliteDb, Tx};
use goldman::sync::{LinkedItem, classify_synced, sync_items};
use jiff::tz::TimeZone;
use rusqlite::types::ValueRef;
use serde_json::{Value, json};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn read(path: &str) -> Value {
    let text = std::fs::read_to_string(fixtures().join(path)).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// One step's answers: per access token, a login error, or accounts (null when
/// `/accounts/get` fails) and a chain of pages, each a file name or inline.
struct ScriptedPlaid<'a> {
    answers: &'a Value,
    next_page: RefCell<BTreeMap<String, usize>>,
}

impl Plaid for ScriptedPlaid<'_> {
    fn sync_transactions(&self, token: &Secret, _cursor: Option<&str>) -> PlaidResult<SyncPage> {
        let token = token.expose();
        let answer = &self.answers[token];
        if let Some(code) = answer["error"].as_str() {
            let message = format!("Plaid transactions/sync failed: {token}");
            return Err(PlaidError::new(message).with_code(code));
        }
        let mut next_page = self.next_page.borrow_mut();
        let index = next_page.entry(token.to_owned()).or_default();
        let page = &answer["pages"][*index];
        *index += 1;
        let page = match page.as_str() {
            Some(file) => read(&format!("plaid/{file}")),
            None => page.clone(),
        };
        Ok(sync_page(&page).expect("a sync page"))
    }

    fn get_accounts(&self, token: &Secret) -> PlaidResult<Vec<AccountInfo>> {
        let accounts = &self.answers[token.expose()]["accounts"];
        if accounts.is_null() {
            return Err(PlaidError::new("Plaid accounts/get failed").with_code("INTERNAL"));
        }
        let page = sync_page(&json!({ "accounts": accounts })).expect("accounts");
        Ok(page.accounts)
    }

    fn create_link_token(&self, _: &str, _: Option<&Secret>) -> PlaidResult<String> {
        unimplemented!("a sync doesn't link")
    }
    fn exchange_public_token(&self, _: &str) -> PlaidResult<(String, Secret)> {
        unimplemented!("a sync doesn't link")
    }
    fn get_item(&self, _: &Secret) -> PlaidResult<ItemInfo> {
        unimplemented!("a sync doesn't read the Item")
    }
    fn institution_name(&self, _: &str) -> PlaidResult<Option<String>> {
        unimplemented!("a sync doesn't read the institution")
    }
    fn remove_item(&self, _: &Secret) -> PlaidResult<()> {
        unimplemented!("a sync removes nothing at Plaid")
    }
    fn update_webhook(&self, _: &Secret, _: &str) -> PlaidResult<()> {
        unimplemented!("a sync doesn't set webhooks")
    }
    fn refresh_transactions(&self, _: &Secret) -> PlaidResult<()> {
        unimplemented!("a sync doesn't refresh")
    }
    fn recurring_transactions(
        &self,
        _: &Secret,
        _: &[String],
    ) -> PlaidResult<Vec<RecurringStream>> {
        unimplemented!("a sync doesn't read recurring streams")
    }
    fn sandbox_reset_login(&self, _: &Secret) -> PlaidResult<()> {
        unimplemented!("sandbox only")
    }
    fn sandbox_fire_webhook(&self, _: &Secret, _: &str) -> PlaidResult<()> {
        unimplemented!("sandbox only")
    }
}

fn linked(item: &Value) -> LinkedItem {
    let text = |key: &str| item[key].as_str().map(str::to_owned);
    LinkedItem {
        item_id: text("item_id").unwrap(),
        access_token: Secret::new(text("access_token").unwrap()),
        institution_id: text("institution_id"),
        institution_name: text("institution_name"),
        replaces: serde_json::from_value(item["replaces"].clone()).unwrap(),
    }
}

/// Every table's rows as SQLite stores them, in column order.
fn dump(path: &Path) -> BTreeMap<String, Vec<Value>> {
    let conn = rusqlite::Connection::open(path).unwrap();
    let mut tables = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap();
    let names: Vec<String> = tables
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    names
        .into_iter()
        .map(|table| {
            let columns = conn
                .prepare(&format!("SELECT * FROM \"{table}\""))
                .unwrap()
                .column_count();
            let order: Vec<String> = (1..=columns).map(|n| n.to_string()).collect();
            let sql = format!("SELECT * FROM \"{table}\" ORDER BY {}", order.join(", "));
            let mut stmt = conn.prepare(&sql).unwrap();
            let rows = stmt
                .query_map([], |row| {
                    (0..columns)
                        .map(|i| {
                            Ok(match row.get_ref(i)? {
                                ValueRef::Null => Value::Null,
                                ValueRef::Integer(n) => json!(n),
                                ValueRef::Real(n) => json!(n),
                                ValueRef::Text(t) => json!(std::str::from_utf8(t).unwrap()),
                                ValueRef::Blob(_) => panic!("no table holds a blob"),
                            })
                        })
                        .collect::<rusqlite::Result<Vec<_>>>()
                        .map(Value::from)
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            (table, rows)
        })
        .collect()
}

#[test]
fn a_sync_leaves_the_database_as_the_python_sync_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goldman.db");
    let db = SqliteDb::open(&path).unwrap();
    let mut tx = db.begin().unwrap();
    init_categories(&mut tx, true).unwrap();
    init_rules(&mut tx, &DEFAULT_PFC_SEEDS).unwrap();
    tx.commit().unwrap();

    let scenario = read("sync-parity/scenario.json");
    for step in scenario["steps"].as_array().unwrap() {
        let clock = FixedClock::new(step["at"].as_str().unwrap().parse().unwrap(), TimeZone::UTC);
        let plaid = ScriptedPlaid {
            answers: &step["plaid"],
            next_page: RefCell::default(),
        };
        let items: Vec<_> = step["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(linked)
            .collect();
        let outcomes = sync_items(&db, &plaid, &items, &clock, &|_| {}).unwrap();
        let results = outcomes.iter().filter_map(|o| o.result.as_ref().ok());
        classify_synced(&db, results, None, &clock).unwrap();
    }

    let expected: BTreeMap<String, Vec<Value>> =
        serde_json::from_value(read("sync-parity/expected.json")).unwrap();
    let actual = dump(&path);
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (table, rows) in &expected {
        for (python, rust) in rows.iter().zip(&actual[table]) {
            assert_eq!(rust, python, "a row of {table} differs (left: Rust)");
        }
        assert_eq!(actual[table].len(), rows.len(), "rows in {table}");
    }
}
