//! Parity with the Python build at the domain level: the Rust domain code must compute
//! from a database what the Python domain code computes from it.
//!
//! `scripts/domain-snapshot.py` prints the Python results (review queue, budgets,
//! analytics, the five reports, alerts, and a reconciliation dry run) as JSON;
//! [`snapshot`] builds the same JSON in Rust.
//!
//! - **The fixture**: `tests/fixtures/fixture-db/goldman.sql`, built through the
//!   Python repositories by `scripts/make-fixture-db.py`, which also writes the
//!   Python snapshot to `expected.json`. Always runs.
//! - **A copy of a real database**: runs when `GOLDMAN_PARITY_DB` names one and
//!   `GOLDMAN_DIFF_PY` names the Python `goldman` in a virtualenv (whose `python` runs
//!   the snapshot script). The database is copied with `VACUUM INTO` through a
//!   read-only connection, so it is never written; each build reads its own copy.
//!   `GOLDMAN_PARITY_TODAY` sets the day (default: today in UTC).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use goldman::domain::alerts::{Alert, AlertSettings, evaluate_alerts};
use goldman::domain::budgets::current_budgets;
use goldman::domain::classify::review_queue;
use goldman::domain::insights::{self, Insights, NetWorth};
use goldman::domain::reconcile::reconcile_database;
use goldman::domain::reports::{REPORT_KINDS, ReportData, build_report, due_report};
use goldman::domain::{FixedClock, Money, Period, PeriodKind, SentLogKey};
use goldman::storage::{Database, SqliteDb, Tx};
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use serde_json::{Value, json};

const MONDAY: Weekday = Weekday::Monday;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fixture-db")
}

// --- The snapshot, as scripts/domain-snapshot.py writes it ---------------------------

fn money(m: Money) -> Value {
    json!([m.cents(), m.currency().as_str()])
}

fn period(p: &Period) -> Value {
    json!([
        p.kind().as_str(),
        p.start().to_string(),
        p.end().to_string()
    ])
}

fn key(k: &SentLogKey) -> Value {
    json!([
        k.kind,
        k.period_start.map(|d| d.to_string()),
        k.category_id,
        k.threshold,
        k.subject_id
    ])
}

fn settings() -> AlertSettings {
    AlertSettings {
        thresholds: vec![0.5, 0.8, 1.0],
        single_charge_over: Money::usd(25000),
        category_limits: BTreeMap::from([("dining".to_owned(), Money::usd(5000))]),
        week_start: MONDAY,
    }
}

/// A report as `domain-snapshot.py` writes it.
fn report(r: &ReportData) -> Value {
    let categories: Vec<_> = r
        .categories
        .iter()
        .map(|c| {
            let budget = c
                .budget
                .as_ref()
                .map(|b| json!([money(b.cap), money(b.spent), money(b.remaining), b.fraction]));
            json!([c.name, money(c.spend), c.count, budget])
        })
        .collect();
    let merchants: Vec<_> = r
        .merchants
        .iter()
        .map(|m| json!([m.name, money(m.spend), m.count]))
        .collect();
    let largest: Vec<_> = r
        .largest
        .iter()
        .map(|t| {
            json!([
                t.date.to_string(),
                t.name,
                t.account,
                t.category,
                money(t.spend)
            ])
        })
        .collect();
    json!({
        "title": r.title(),
        "period": period(&r.period),
        "money_in": money(r.money_in),
        "money_out": money(r.money_out),
        "spend": money(r.spend),
        "previous_spend": money(r.previous_spend),
        "categories": categories,
        "merchants": merchants,
        "largest": largest,
        "budget_period": r.budget_period.as_ref().map(period),
        "review_count": r.review_count,
        "attention": r.attention,
    })
}

/// Spend and budget status for recent periods, and the monthly trend.
fn analytics(tx: &impl Tx, today: Date) -> (Value, Value, Value) {
    let month = Period::containing(PeriodKind::Month, today, MONDAY);
    let periods = [
        month.previous().previous(),
        month.previous(),
        month,
        Period::containing(PeriodKind::Week, today, MONDAY),
        Period::containing(PeriodKind::Year, today, MONDAY),
    ];
    let mut spend = serde_json::Map::new();
    let mut status = serde_json::Map::new();
    for p in &periods {
        let rows: Vec<_> = tx
            .spend_by_category(p)
            .unwrap()
            .into_iter()
            .map(|c| json!([c.category_id, c.name, money(c.spend), c.count]))
            .collect();
        spend.insert(p.label(), rows.into());
        let rows: Vec<_> = tx
            .budget_status(p)
            .unwrap()
            .into_iter()
            .map(|s| {
                json!([
                    s.category.name,
                    s.budget.id,
                    money(s.spent),
                    money(s.remaining),
                    s.fraction
                ])
            })
            .collect();
        status.insert(p.label(), rows.into());
    }
    let trend: Vec<_> = tx
        .monthly_trend(12, today)
        .unwrap()
        .into_iter()
        .map(|m| json!([m.month.label(), money(m.spend)]))
        .collect();

    (spend.into(), status.into(), trend.into())
}

fn opt_money(m: Option<Money>) -> Value {
    m.map_or(Value::Null, money)
}

fn insights_json(v: &Insights) -> Value {
    json!({
        "spent": money(v.spent),
        "income": money(v.income),
        "savings_rate": v.savings_rate,
        "budget_remaining": opt_money(v.budget_remaining),
        "pace": v.pace.iter().map(|p| json!([
            p.status.category.name, p.level.as_str(), p.elapsed, p.gap()
        ])).collect::<Vec<_>>(),
        "projection": v.projection.as_ref().map(|p| json!([
            money(p.spent), money(p.upcoming), money(p.daily_rate), p.days_left,
            opt_money(p.budget), money(p.total())
        ])),
        "months": v.months.iter().map(|f| json!([
            f.month.label(), money(f.income), money(f.spend), f.savings_rate
        ])).collect::<Vec<_>>(),
        "cumulative": v.cumulative.iter().map(|m| money(*m)).collect::<Vec<_>>(),
        "trends": v.trends.iter().map(|t| json!([
            t.name, money(t.this), money(t.last), money(t.average), t.history, t.delta()
        ])).collect::<Vec<_>>(),
        "split": v.split.iter().map(|s| json!([
            s.bucket.as_str(), money(s.spend), s.fraction
        ])).collect::<Vec<_>>(),
        "year_over_year": v.year_over_year.as_ref().map(|y| json!([
            y.label, money(y.current), money(y.previous),
            money(y.ytd_current), money(y.ytd_previous)
        ])),
        "recurring": v.recurring.iter().map(|r| json!([
            r.merchant, r.category, r.cadence.as_str(), money(r.amount), money(r.previous),
            r.last.to_string(), r.next.to_string(), money(r.annual()), opt_money(r.increase())
        ])).collect::<Vec<_>>(),
        "anomalies": v.anomalies.iter().map(|a| json!([
            a.entry.txn.transaction_id, money(a.spend), opt_money(a.typical), a.ratio,
            a.first_time, a.flag()
        ])).collect::<Vec<_>>(),
        "weekday": v.weekday,
        "month_day": v.month_day,
        "merchants": v.merchants.iter().map(|m| json!([
            m.merchant, money(m.spend), m.count, money(m.previous),
            money(m.average()), m.change()
        ])).collect::<Vec<_>>(),
        "trend_anchor": v.trend_anchor.label(),
    })
}

fn worth_json(w: &NetWorth) -> Value {
    json!([money(w.assets), money(w.liabilities), money(w.net())])
}

/// The insights of the current and previous month, the week, and the year; and net
/// worth now and over time.
fn insights_and_net_worth(tx: &impl Tx, today: Date) -> (Value, Value, Value) {
    let month = Period::containing(PeriodKind::Month, today, MONDAY);
    let periods = [
        month,
        month.previous(),
        Period::containing(PeriodKind::Week, today, MONDAY),
        Period::containing(PeriodKind::Year, today, MONDAY),
    ];
    let start = periods
        .iter()
        .map(|p| insights::history_start(p, today))
        .min()
        .unwrap();
    let all = insights::entries(tx, start, "2100-01-01".parse().unwrap()).unwrap();
    let mut out = serde_json::Map::new();
    for p in &periods {
        let from = insights::history_start(p, today);
        let entries: Vec<_> = all
            .iter()
            .filter(|e| from <= e.day() && e.day() < p.end())
            .cloned()
            .collect();
        let statuses = tx.budget_status(p).unwrap();
        let view = insights::build_insights(&entries, &statuses, p, today);
        out.insert(p.label(), insights_json(&view));
    }
    let accounts = tx.accounts(None, true).unwrap();
    let types: BTreeMap<_, _> = accounts
        .iter()
        .map(|a| (a.account_id.as_str(), a.kind.as_str()))
        .collect();
    let latest = tx.latest_balances().unwrap();
    let now = insights::net_worth(
        latest
            .iter()
            .filter_map(|b| types.get(b.account_id.as_str()).map(|t| (*t, b))),
    );
    let history = tx.balance_history(None, None).unwrap();
    let series: Vec<_> = insights::net_worth_series(&accounts, &history)
        .iter()
        .map(|p| json!([p.day.to_string(), worth_json(&p.worth)]))
        .collect();
    (out.into(), worth_json(&now), series.into())
}

fn snapshot(db: &SqliteDb, today: Date) -> Value {
    let tx = db.begin().unwrap();
    let review: Vec<_> = review_queue(&tx)
        .unwrap()
        .into_iter()
        .map(|q| {
            json!([
                q.transaction.transaction_id,
                q.account_name,
                q.classification.map(|c| c.source.as_str())
            ])
        })
        .collect();
    let budgets: Vec<_> = current_budgets(&tx, today)
        .unwrap()
        .into_iter()
        .map(|(c, b)| json!([c.name, b.id, b.cap.map(money)]))
        .collect();

    let (spend, status, trend) = analytics(&tx, today);
    let (insights, net_worth, net_worth_series) = insights_and_net_worth(&tx, today);
    let mut reports = serde_json::Map::new();
    for (name, kind) in REPORT_KINDS {
        // The report due today, and one of the period so far.
        let due = due_report(kind, today, MONDAY);
        let so_far = Period::containing(kind, today, MONDAY);
        for (label, p) in [(name.to_owned(), due), (format!("{name} so far"), so_far)] {
            reports.insert(label, report(&build_report(&tx, p).unwrap()));
        }
    }
    drop(tx);

    let alerts: Vec<_> = evaluate_alerts(db, today, &settings())
        .unwrap()
        .iter()
        .map(|a| {
            let covers: Vec<_> = a.covers().iter().map(key).collect();
            let (txn, amount) = match a {
                Alert::Threshold(t) => (t.transaction.as_ref(), t.spent),
                Alert::Charge(c) => (Some(&c.transaction), c.limit),
            };
            json!([
                key(&a.key()),
                covers,
                txn.map(|t| t.transaction_id.clone()),
                money(amount)
            ])
        })
        .collect();

    let clock = FixedClock::new("2000-01-01T00:00:00Z".parse().unwrap(), TimeZone::UTC);
    let result = reconcile_database(db, &clock, None, true).unwrap();
    let reconcile = json!({
        "linked": result.linked.iter().map(|x| json!([
            x.claim.key, x.claim.detail_ids, x.settlement_id, x.confidence
        ])).collect::<Vec<_>>(),
        "ambiguous": result.ambiguous.iter().map(|x| json!([x.claim.key, x.candidate_ids]))
            .collect::<Vec<_>>(),
        "unmatched_claims": result.unmatched_claims.iter().map(|c| c.key.clone())
            .collect::<Vec<_>>(),
        "unmatched_charges": result.unmatched_charges.iter().map(|u| json!([
            u.transaction_id, money(u.amount), u.on.to_string(), u.source.name()
        ])).collect::<Vec<_>>(),
        "dropped_stale": result.dropped_stale,
        "stale_manual": result.stale_manual,
    });

    json!({
        "today": today.to_string(),
        "review_queue": review,
        "current_budgets": budgets,
        "spend_by_category": spend,
        "budget_status": status,
        "monthly_trend": trend,
        "insights": insights,
        "net_worth": net_worth,
        "net_worth_series": net_worth_series,
        "reports": reports,
        "alerts": alerts,
        "reconcile": reconcile,
    })
}

// --- Comparing -----------------------------------------------------------------------

/// Where the two values differ, one line per difference, at most 40.
fn differences(python: &Value, rust: &Value) -> Vec<String> {
    fn walk(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                    let child = format!("{path}.{k}");
                    match (x.get(k), y.get(k)) {
                        (Some(a), Some(b)) => walk(&child, a, b, out),
                        (a, b) => out.push(format!("{child}: python {a:?}, rust {b:?}")),
                    }
                }
            }
            (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
                for (i, (a, b)) in x.iter().zip(y).enumerate() {
                    walk(&format!("{path}[{i}]"), a, b, out);
                }
            }
            _ if a != b => out.push(format!("{path}:\n    python {a}\n    rust   {b}")),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk("", python, rust, &mut out);
    out.truncate(40);
    out
}

fn assert_same(python: &Value, rust: &Value) {
    let diffs = differences(python, rust);
    let mut message = String::new();
    for d in &diffs {
        let _ = writeln!(message, "{d}");
    }
    assert!(diffs.is_empty(), "Rust differs from Python:\n{message}");
}

// --- The fixture ---------------------------------------------------------------------

/// The fixture loaded into a new file at `path`. The dump lists rows by table name, so
/// foreign keys are off while it loads.
fn load_fixture(path: &Path) -> rusqlite::Connection {
    let sql = std::fs::read_to_string(fixtures().join("goldman.sql")).unwrap();
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    conn.execute_batch(&sql).unwrap();
    conn
}

#[test]
fn the_fixture_gives_what_python_gives() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goldman.db");
    drop(load_fixture(&path));
    let db = SqliteDb::open(&path).unwrap();
    let expected: Value =
        serde_json::from_str(&std::fs::read_to_string(fixtures().join("expected.json")).unwrap())
            .unwrap();
    let today: Date = expected["today"].as_str().unwrap().parse().unwrap();

    assert_same(&expected, &snapshot(&db, today));
}

#[test]
fn the_fixture_has_rows_in_every_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goldman.db");
    let conn = load_fixture(&path);
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap();
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let empty: Vec<_> = tables
        .iter()
        .filter(|t| {
            conn.query_row(&format!("SELECT count(*) FROM \"{t}\""), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
                == 0
        })
        .collect();
    assert!(empty.is_empty(), "empty tables: {empty:?}");
}

// --- A copy of a real database -------------------------------------------------------

#[test]
fn a_copy_of_a_real_database_gives_what_python_gives() {
    let (Some(source), Some(goldman_py)) = (
        std::env::var_os("GOLDMAN_PARITY_DB").map(PathBuf::from),
        std::env::var_os("GOLDMAN_DIFF_PY").map(PathBuf::from),
    ) else {
        eprintln!("skipped: set GOLDMAN_PARITY_DB and GOLDMAN_DIFF_PY to compare a real database");
        return;
    };
    let python = goldman_py.with_file_name("python");
    let today: Date = std::env::var("GOLDMAN_PARITY_TODAY").map_or_else(
        |_| {
            jiff::Timestamp::now()
                .to_zoned_datetime(TimeZone::UTC)
                .date()
        },
        |d| d.parse().expect("GOLDMAN_PARITY_TODAY is YYYY-MM-DD"),
    );
    let dir = tempfile::tempdir().unwrap();
    let source =
        rusqlite::Connection::open_with_flags(&source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let copy = |name: &str| {
        let path = dir.path().join(name);
        source
            .execute("VACUUM INTO ?1", [path.to_str().unwrap()])
            .unwrap();
        path
    };
    let (for_python, for_rust) = (copy("python.db"), copy("rust.db"));

    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/domain-snapshot.py");
    let output = Command::new(&python)
        .arg(&script)
        .arg(&for_python)
        .arg(today.to_string())
        .env("TZ", "UTC")
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", python.display()));
    assert!(
        output.status.success(),
        "the Python snapshot failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    let db = SqliteDb::open(&for_rust).unwrap();

    assert_same(&expected, &snapshot(&db, today));
}
