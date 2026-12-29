//! A database's contents, for comparing with what the Python build left.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::types::ValueRef;
use serde_json::{Value, json};

/// [`dump`], as the Python build's last schema would hold it: without what later
/// migrations added, which must be empty or at its default.
pub fn dump_as_python(path: &Path) -> BTreeMap<String, Vec<Value>> {
    let mut tables = dump(path);
    let refunds = tables.remove("refund_links").expect("migration 010");
    assert_eq!(refunds, Vec::<Value>::new(), "refund_links");
    let settings = tables.remove("settings").expect("migration 011");
    assert_eq!(settings, Vec::<Value>::new(), "settings");
    let conditions = tables.remove("rule_conditions").expect("migration 012");
    for row in tables.get_mut("rules").expect("rules") {
        *row = old_rule(row, &conditions);
    }
    for row in tables.get_mut("categories").expect("categories") {
        let added = row.as_array_mut().expect("a row").pop();
        assert_eq!(added, Some(json!(0)), "categories.is_contribution");
    }
    tables
}

/// A `rules` row as it was before migration 012 moved its condition, and its spend range
/// as a second one, to `rule_conditions`.
fn old_rule(row: &Value, conditions: &[Value]) -> Value {
    let [id, priority, category, created_from, enabled] = row.as_array().unwrap().as_slice() else {
        panic!("a rule has five columns: {row}");
    };
    let own: Vec<&Value> = conditions.iter().filter(|c| c[0] == *id).collect();
    assert!((1..=2).contains(&own.len()), "rule {id}: {own:?}");
    // rule_id, group_no, position, field, op, value, min_cents, max_cents, currency
    let text = own[0];
    let range = own
        .get(1)
        .map_or([Value::Null, Value::Null, json!("USD")], |c| {
            assert_eq!((&c[3], &c[4]), (&json!("amount"), &json!("between")));
            [c[6].clone(), c[7].clone(), c[8].clone()]
        });
    let [min, max, currency] = range;
    json!([
        id,
        priority,
        text[3],
        text[5],
        text[4],
        min,
        max,
        currency,
        category,
        created_from,
        enabled
    ])
}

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
