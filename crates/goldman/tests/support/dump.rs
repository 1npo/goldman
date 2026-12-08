//! A database's contents, for comparing with what the Python build left.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::types::ValueRef;
use serde_json::{Value, json};

/// Every table's rows as SQLite stores them, in column order.
pub fn dump(path: &Path) -> BTreeMap<String, Vec<Value>> {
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
