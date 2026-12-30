//! Upgrading a database that is in use: migration 012 keeps what every rule matches, and
//! the database is copied aside first.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Barrier;

use goldman::domain::classify::rule_matches;
use goldman::domain::{Rule, Transaction};
use goldman::storage::{self, Database, MIGRATIONS, SqliteDb, TransactionFilter, Tx};
use regex::RegexBuilder;
use rusqlite::Connection;

/// The last version whose rules had one condition each.
const OLD: usize = 11;

/// Rules of every kind that version could hold, and transactions to tell them apart.
const EDGE_CASES: &str = r"
INSERT INTO rules (rule_id, priority, field, pattern, match_kind, min_cents, max_cents,
    currency, transaction_category_id, created_from, enabled) VALUES
    (201, 100, 'merchant', 'amazon', 'contains', NULL, NULL, 'USD', 8, 'user', 1),
    (202, 100, 'merchant', 'uber', 'contains', 1000, NULL, 'USD', 8, 'user', 1),
    (203, 100, 'merchant', 'UBER', 'contains', NULL, 3000, 'USD', 8, 'user', 0),
    (204, 100, 'plaid_pfc', 'food_and_drink', 'exact', NULL, NULL, 'USD', 4, 'user', 1),
    (205, 100, 'plaid_pfc', 'FOOD_AND_DRINK_COFFEE', 'exact', 500, 700, 'USD', 4, 'user', 1),
    (206, 100, 'plaid_pfc', '', 'contains', NULL, NULL, 'USD', 4, 'user', 1),
    (207, 100, 'name', '', 'contains', NULL, NULL, 'USD', 4, 'user', 1),
    (208, 100, 'name', '(?<=SQ )x', 'regex', NULL, NULL, 'USD', 4, 'user', 1),
    (209, 100, 'name', '^sq \*', 'regex', NULL, NULL, 'USD', 4, 'user', 1),
    (210, 100, 'name', '.', 'regex', NULL, -1, 'USD', 7, 'user', 1),
    (211, 100, 'name', '.', 'regex', 0, 0, 'USD', 7, 'user', 1),
    (212, 100, 'name', '.', 'regex', 0, NULL, 'CAD', 7, 'user', 1),
    (213, 100, 'name', '.', 'regex', 9000, 100, 'USD', 7, 'user', 1),
    (214, 100, 'name', '.', 'regex', NULL, NULL, 'CAD', 7, 'manual_correction', 1),
    (215, 100, 'account', 'check', 'contains', NULL, NULL, 'USD', 7, 'user', 1),
    (216, 900, 'name', 'café', 'contains', NULL, 100000, 'USD', 7, 'user', 1);
CREATE TEMP TABLE edge (id, account, cents, currency, name, merchant, pfc1, pfc2);
INSERT INTO edge VALUES
    ('e1', 'acct-1', -600, 'USD', 'SQ *BLUE CAFÉ', 'Blue Café', 'FOOD_AND_DRINK', 'FOOD_AND_DRINK_COFFEE'),
    ('e2', 'acct-1', -701, 'USD', 'SQ *BLUE CAFÉ', '', 'FOOD_AND_DRINK', 'FOOD_AND_DRINK_COFFEE'),
    ('e3', 'acct-1', 2500, 'USD', 'REFUND', NULL, '', NULL),
    ('e4', 'acct-1', 0, 'USD', 'NOTHING', 'Uber', NULL, NULL),
    ('e5', 'acct-1', -1000, 'CAD', 'UBER CANADA', 'Uber', 'TRAVEL', NULL);
INSERT INTO transactions (transaction_id, account_id, lineage_id, amount_cents, currency, date,
    period_date, name, merchant_name, plaid_pfc_primary, plaid_pfc_detailed, pending, raw_json,
    first_seen_at, updated_at)
SELECT id, account, id, cents, currency, '2026-11-20', '2026-11-20', name, merchant, pfc1, pfc2,
    0, '{}', '2026-11-20T00:00:00.000000+00:00', '2026-11-20T00:00:00.000000+00:00'
FROM edge;
DROP TABLE edge;
";

/// A database at version `version` (9 or later) with transactions, rules and
/// classifications, in `dir`.
fn old_database(dir: &Path, version: usize) -> PathBuf {
    let path = dir.join("goldman.db");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fixture-db/goldman.sql");
    // `connect` puts it in WAL mode, as every database goldman has opened is.
    let mut conn = storage::connect(&path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    conn.execute_batch(&std::fs::read_to_string(fixture).unwrap())
        .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    storage::migrate(&mut conn, &MIGRATIONS[..version]).unwrap();
    conn.execute_batch(EDGE_CASES).unwrap();
    path
}

fn version(path: &Path) -> usize {
    let version: u32 = Connection::open(path)
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    version as usize
}

fn copy_of(path: &Path) -> PathBuf {
    path.with_file_name("backups").join("pre-v12-goldman.db")
}

/// A rule as version 11 stored it.
struct OldRule {
    id: i64,
    field: String,
    pattern: String,
    kind: String,
    min: Option<i64>,
    max: Option<i64>,
    currency: String,
}

fn old_rules(path: &Path) -> Vec<OldRule> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT * FROM rules ORDER BY rule_id")
        .unwrap();
    stmt.query_map([], |r| {
        Ok(OldRule {
            id: r.get("rule_id")?,
            field: r.get("field")?,
            pattern: r.get("pattern")?,
            kind: r.get("match_kind")?,
            min: r.get("min_cents")?,
            max: r.get("max_cents")?,
            currency: r.get("currency")?,
        })
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

impl OldRule {
    /// Whether version 0.38.0 matched it, written out again from its matcher. `None` for a
    /// pattern that doesn't compile.
    fn matches(&self, t: &Transaction, account: &str) -> Option<bool> {
        let texts: Vec<&str> = match self.field.as_str() {
            "merchant" if t.account_id == "amazon-orders" => vec![&t.name],
            "merchant" => match t.merchant_name.as_deref() {
                Some(m) if !m.is_empty() => vec![m],
                _ => vec![&t.name],
            },
            "name" => vec![&t.name],
            "account" => vec![account],
            "plaid_pfc" => [&t.pfc_primary, &t.pfc_detailed]
                .into_iter()
                .flatten()
                .map(String::as_str)
                .filter(|p| !p.is_empty())
                .collect(),
            other => panic!("field {other}"),
        };
        let pattern = self.pattern.to_lowercase();
        let found = match self.kind.as_str() {
            "exact" => texts.iter().any(|x| x.to_lowercase() == pattern),
            "contains" => texts.iter().any(|x| x.to_lowercase().contains(&pattern)),
            "regex" => {
                let regex = RegexBuilder::new(&self.pattern)
                    .case_insensitive(true)
                    .build()
                    .ok()?;
                texts.iter().any(|x| regex.is_match(x))
            }
            other => panic!("kind {other}"),
        };
        let spend = -t.amount.cents();
        let bounded = self.min.is_some() || self.max.is_some();
        let in_bounds = !bounded
            || (t.amount.currency().as_str() == self.currency
                && self.min.is_none_or(|low| spend >= low)
                && self.max.is_none_or(|high| spend <= high));
        Some(found && in_bounds)
    }
}

/// What `matches` says of every rule and transaction: the pairs that match, and the rules
/// that can't be tried.
fn matched<R>(
    rules: &[R],
    id: impl Fn(&R) -> i64,
    transactions: &[(Transaction, String)],
    matches: impl Fn(&R, &Transaction, &str) -> Option<bool>,
) -> (BTreeSet<(i64, String)>, BTreeSet<i64>) {
    let (mut pairs, mut broken) = (BTreeSet::new(), BTreeSet::new());
    for rule in rules {
        for (t, account) in transactions {
            match matches(rule, t, account) {
                Some(true) => {
                    pairs.insert((id(rule), t.transaction_id.clone()));
                }
                Some(false) => {}
                None => {
                    broken.insert(id(rule));
                }
            }
        }
    }
    (pairs, broken)
}

fn table(path: &Path, sql: &str) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    let columns = stmt.column_count();
    stmt.query_map([], |r| {
        let row: Vec<String> = (0..columns)
            .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
            .collect();
        Ok(row.join("|"))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn is_sound(path: &Path) -> bool {
    let conn = Connection::open(path).unwrap();
    let said: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    said == "ok"
}

/// STORAGE-B006.
#[test]
fn every_rule_matches_the_same_transactions_after_the_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_database(dir.path(), OLD);
    let old = old_rules(&path);
    let kept =
        "SELECT rule_id, priority, transaction_category_id, created_from, enabled FROM rules";
    let (settings, classifications) = (
        table(&path, kept),
        table(&path, "SELECT * FROM classifications"),
    );

    let db = SqliteDb::open(&path).unwrap();

    assert_eq!(version(&path), MIGRATIONS.len());
    let tx = db.begin().unwrap();
    let every = TransactionFilter {
        include_removed: true,
        include_superseded: true,
        ..TransactionFilter::default()
    };
    let transactions: Vec<(Transaction, String)> = tx
        .transactions(&every)
        .unwrap()
        .into_iter()
        .map(|t| {
            let account = tx.account(&t.account_id).unwrap().unwrap().name;
            (t, account)
        })
        .collect();
    let new: Vec<Rule> = tx
        .rules(true)
        .unwrap()
        .into_iter()
        // Compared as if on: a disabled rule must be right when it is enabled again.
        .map(|r| Rule { enabled: true, ..r })
        .collect();
    drop(tx);
    let before = matched(&old, |r| r.id, &transactions, OldRule::matches);
    let after = matched(
        &new,
        |r| r.id,
        &transactions,
        |r, t, a| rule_matches(r, t, a).ok(),
    );
    assert_eq!(after, before);
    // The comparison means something: most rules match some transactions and not others.
    assert_eq!(before.1, BTreeSet::from([208]));
    let telling = old
        .iter()
        .map(|r| before.0.iter().filter(|(id, _)| *id == r.id).count())
        .filter(|n| (1..transactions.len()).contains(n))
        .count();
    assert!(
        telling >= 13,
        "only {telling} of {} rules tell transactions apart",
        old.len()
    );
    assert!(new.iter().all(|r| r.when.simple().is_some()));
    assert_eq!(table(&path, kept), settings);
    assert_eq!(
        table(&path, "SELECT * FROM classifications"),
        classifications
    );
    assert_eq!(
        table(&path, "PRAGMA foreign_key_check"),
        Vec::<String>::new()
    );
}

/// STORAGE-B007.
#[test]
fn an_existing_database_is_copied_before_it_is_upgraded() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_database(dir.path(), OLD);
    let everything = |path: &Path| {
        let names = table(
            path,
            "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name",
        );
        assert!(names.len() > 10);
        ["transactions", "rules", "classifications", "sqlite_schema"]
            .map(|t| table(path, &format!("SELECT * FROM {t}")))
    };
    let before = everything(&path);

    storage::open(&path).unwrap();

    let copy = copy_of(&path);
    assert_eq!(version(&copy), OLD);
    assert_eq!(everything(&copy), before);
    assert!(is_sound(&copy));
    let left: Vec<_> = std::fs::read_dir(copy.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["pre-v12-goldman.db"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&copy), mode(copy.parent().unwrap())), (0o600, 0o700));
    }
}

/// STORAGE-B007.
#[test]
fn a_new_or_current_database_is_not_copied() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goldman.db");

    storage::open(&path).unwrap();
    storage::open(&path).unwrap();

    assert!(!path.with_file_name("backups").exists());
}

/// STORAGE-B007.
#[test]
fn nothing_is_migrated_when_the_copy_cannot_be_made() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_database(dir.path(), OLD);
    let folder = path.with_file_name("backups");
    std::fs::write(&folder, "in the way").unwrap();

    let error = storage::open(&path).unwrap_err().to_string();

    assert!(error.contains("Cannot back up"), "{error}");
    assert_eq!(version(&path), OLD);
    std::fs::remove_file(&folder).unwrap();
    storage::open(&path).unwrap();
    assert_eq!(
        (version(&path), version(&copy_of(&path))),
        (MIGRATIONS.len(), OLD)
    );
}

/// STORAGE-B003 and STORAGE-B007.
#[test]
fn a_retry_after_the_last_of_two_migrations_failed_keeps_a_copy_of_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_database(dir.path(), OLD - 1);
    // A table of the name migration 012 creates.
    storage::connect(&path)
        .unwrap()
        .execute_batch("CREATE TABLE rule_conditions (x)")
        .unwrap();

    let first = storage::open(&path).unwrap_err().to_string();
    let second = storage::open(&path).unwrap_err().to_string();

    assert!(first.contains("012_"), "{first}");
    assert!(second.contains("012_"), "{second}");
    assert_eq!(
        (version(&path), version(&copy_of(&path))),
        (OLD - 1, OLD - 1)
    );
}

/// STORAGE-B007.
#[test]
fn a_retry_replaces_the_copy_and_what_a_dead_process_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_database(dir.path(), OLD);
    // Migration 012 can't make its table.
    let sabotage = |sql: &str| Connection::open(&path).unwrap().execute_batch(sql).unwrap();
    sabotage("CREATE TABLE rule_conditions (x)");
    let error = storage::open(&path).unwrap_err().to_string();
    assert!(error.contains("012_rule_conditions.sql"), "{error}");
    assert_eq!((version(&path), version(&copy_of(&path))), (OLD, OLD));
    assert_eq!(old_rules(&copy_of(&path)).len(), old_rules(&path).len());
    sabotage("DROP TABLE rule_conditions; DELETE FROM rules WHERE rule_id = 216");
    let folder = path.with_file_name("backups");
    for left in ["", "-journal", "-wal"] {
        std::fs::write(
            folder.join(format!(".pre-v12-goldman.db.partial{left}")),
            "junk",
        )
        .unwrap();
    }

    storage::open(&path).unwrap();

    assert_eq!(version(&path), MIGRATIONS.len());
    let copied = old_rules(&copy_of(&path));
    assert!(
        copied.iter().all(|r| r.id != 216),
        "the first copy is still there"
    );
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
}

/// STORAGE-B007.
#[test]
fn several_openers_make_one_copy_from_before_any_of_them_upgraded_it() {
    // From two versions back: a second opener must not copy a half-upgraded database.
    for from in [OLD - 2, OLD] {
        let dir = tempfile::tempdir().unwrap();
        let path = old_database(dir.path(), from);
        let barrier = Barrier::new(6);

        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    barrier.wait();
                    let (_, (_, after)) = storage::open(&path).unwrap();
                    assert_eq!(after as usize, MIGRATIONS.len());
                });
            }
        });

        assert_eq!(version(&copy_of(&path)), from);
        assert!(is_sound(&copy_of(&path)));
    }
}

/// STORAGE-B007.
#[test]
fn the_nightly_pruning_never_deletes_the_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_database(dir.path(), OLD);
    storage::open(&path).unwrap();
    let folder = path.with_file_name("backups");

    for stamp in ["20261201-000000", "20261202-000000", "20261203-000000"] {
        storage::backup_into(&path, &folder, stamp, 1).unwrap();
    }

    assert!(copy_of(&path).exists());
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 2);
}
