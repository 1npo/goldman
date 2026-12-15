//! The differential harness: runs the same read-only command lines through the Python
//! CLI and the Rust CLI and compares what they print.
//!
//! It runs only when `GOLDMAN_DIFF_PY` names the Python `goldman` executable, such as
//! `.venv/bin/goldman` after `uv sync`; otherwise it prints why it skipped and passes.
//! CI sets the variable on Linux. Both builds get the same clean environment: a
//! temporary home, `TZ=UTC`, `LC_ALL=C`, and the fixture config.
//!
//! `python_and_rust_print_the_same_from_the_fixture_database` also runs the commands
//! that read records. Python opens a copy of the fixture database
//! (`tests/fixtures/fixture-db/goldman.sql`); the Rust CLI asks a `goldman server`,
//! started on loopback over another copy, and connected to like any client.
//!
//! The exit status must match. Stdout and stderr must match byte for byte too, except
//! in cases that print help or usage errors, whose text differs by design.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

/// One command line to compare.
struct Case {
    name: &'static str,
    args: &'static [&'static str],
    /// The config file the case uses, relative to `tests/fixtures/diff`, or none.
    config: Option<&'static str>,
    /// Extra environment variables.
    env: &'static [(&'static str, &'static str)],
    /// Rewrites the Rust build's stdout where it differs by design.
    normalize: fn(&str) -> String,
    /// Compare stdout and stderr, not just the exit status.
    compare_output: bool,
}

const fn case(name: &'static str, args: &'static [&'static str]) -> Case {
    Case {
        name,
        args,
        config: None,
        env: &[],
        normalize: same,
        compare_output: true,
    }
}

fn same(text: &str) -> String {
    text.to_owned()
}

/// The Rust build adds the API version: `goldman X.Y.Z (api v1)`.
fn without_api_version(text: &str) -> String {
    text.replace(&format!(" (api v{})", goldman::API_VERSION), "")
}

const CASES: &[Case] = &[
    Case {
        normalize: without_api_version,
        ..case("version", &["--version"])
    },
    Case {
        config: Some("config.toml"),
        ..case("config show, every key set", &["config", "show"])
    },
    case("config show, no file", &["config", "show"]),
    Case {
        env: &[
            ("PLAID_SECRET", "diff-secret-value"),
            ("GOLDMAN_DATABASE", "/srv/goldman/ledger.db"),
            ("PLAID_ENV", "sandbox"),
        ],
        config: Some("config.toml"),
        ..case("config show, environment overrides", &["config", "show"])
    },
    Case {
        config: Some("invalid.toml"),
        ..case("config show, invalid values", &["config", "show"])
    },
    Case {
        compare_output: false,
        ..case("config without a subcommand", &["config"])
    },
    Case {
        compare_output: false,
        ..case("unknown command", &["nosuch"])
    },
];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/diff")
}

fn run(program: &Path, case: &Case, home: &Path) -> Output {
    let mut cmd = Command::new(program);
    cmd.args(case.args).env_clear().current_dir(home);
    cmd.env("HOME", home)
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .env("COLUMNS", "80");
    if let Some(config) = case.config {
        cmd.env("GOLDMAN_CONFIG", home.join(config));
    }
    cmd.envs(case.env.iter().copied());
    cmd.output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", program.display()))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn python_and_rust_print_the_same() {
    let Some(python) = std::env::var_os("GOLDMAN_DIFF_PY").map(PathBuf::from) else {
        eprintln!("skipped: set GOLDMAN_DIFF_PY to the Python goldman executable");
        return;
    };
    let rust = Path::new(env!("CARGO_BIN_EXE_goldman"));
    let mut failures = Vec::new();
    for case in CASES {
        // A fresh home per case, holding copies of the fixture configs.
        let home = tempfile::tempdir().unwrap();
        for entry in fs::read_dir(fixtures()).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), home.path().join(entry.file_name())).unwrap();
        }
        let py = run(&python, case, home.path());
        let rs = run(rust, case, home.path());

        let (py_out, rs_out) = (text(&py.stdout), (case.normalize)(&text(&rs.stdout)));
        if py.status.code() != rs.status.code() {
            failures.push(format!(
                "{}: exit status python {:?}, rust {:?}",
                case.name,
                py.status.code(),
                rs.status.code()
            ));
        }
        if !case.compare_output {
            continue;
        }
        if py_out != rs_out {
            failures.push(format!(
                "{}: stdout differs\n{}",
                case.name,
                diff(&py_out, &rs_out)
            ));
        }
        let (py_err, rs_err) = (text(&py.stderr), text(&rs.stderr));
        if py_err != rs_err {
            failures.push(format!(
                "{}: stderr differs\n{}",
                case.name,
                diff(&py_err, &rs_err)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// The lines that differ, Python's marked `-` and Rust's `+`.
fn diff(python: &str, rust: &str) -> String {
    let (py, rs): (Vec<_>, Vec<_>) = (python.lines().collect(), rust.lines().collect());
    let mut out = Vec::new();
    for i in 0..py.len().max(rs.len()) {
        let (a, b) = (py.get(i), rs.get(i));
        if a != b {
            if let Some(a) = a {
                out.push(format!("  {i:>3} - {a}"));
            }
            if let Some(b) = b {
                out.push(format!("  {i:>3} + {b}"));
            }
        }
    }
    out.join("\n")
}

// --- Cases that read the fixture database ----------------------------------------------

/// Commands that read stored records, with arguments that fix the day, so they print the
/// same whenever they run.
const DB_CASES: &[Case] = &[
    case("accounts", &["accounts"]),
    case("budget category list", &["budget", "category", "list"]),
    case(
        "budget category list --all",
        &["budget", "category", "list", "--all"],
    ),
    case("budget list", &["budget", "list"]),
    case("budget list --json", &["budget", "list", "--json"]),
    case("budget history", &["budget", "history", "groceries"]),
    case(
        "budget history, ended",
        &["budget", "history", "entertainment"],
    ),
    case(
        "budget history --json",
        &["budget", "history", "groceries", "--json"],
    ),
    case(
        "budget history, spaces and case",
        &["budget", "history", " Dining "],
    ),
    case(
        "budget history, no budget",
        &["budget", "history", "health"],
    ),
    case("budget history, unknown", &["budget", "history", "nope"]),
    case(
        "budget status",
        &["budget", "status", "--date", "2026-11-21"],
    ),
    case(
        "budget status --json",
        &["budget", "status", "--date", "2026-11-21", "--json"],
    ),
    case(
        "budget status, earlier month",
        &["budget", "status", "--date", "2026-10-05"],
    ),
    case(
        "budget status, week",
        &[
            "budget",
            "status",
            "--period",
            "week",
            "--date",
            "2026-11-21",
        ],
    ),
    case(
        "budget status, week --json",
        &[
            "budget",
            "status",
            "--period",
            "week",
            "--date",
            "2026-11-21",
            "--json",
        ],
    ),
    case(
        "budget status, quarter",
        &[
            "budget",
            "status",
            "--period",
            "quarter",
            "--date",
            "2026-11-21",
        ],
    ),
    case(
        "budget status, year",
        &[
            "budget",
            "status",
            "--period",
            "year",
            "--date",
            "2026-11-21",
        ],
    ),
    Case {
        compare_output: false,
        ..case(
            "budget status, bad date",
            &["budget", "status", "--date", "soon"],
        )
    },
    case("rules list", &["rules", "list"]),
    case("rules list --all", &["rules", "list", "--all"]),
    case("rules test, a match", &["rules", "test", "Trader Joe's"]),
    case("rules test, no match", &["rules", "test", "zzz nothing"]),
    case("txn-category list", &["txn-category", "list"]),
    case(
        "txn-category list --all",
        &["txn-category", "list", "--all"],
    ),
    case("transactions", &["transactions"]),
    case("transactions --limit", &["transactions", "--limit", "7"]),
    case(
        "transactions --since",
        &["transactions", "--since", "2026-11-10"],
    ),
    case(
        "transactions --since, none",
        &["transactions", "--since", "2030-01-01"],
    ),
    case(
        "transactions --account name",
        &["transactions", "--account", "visa", "--limit", "50"],
    ),
    case(
        "transactions --account id",
        &["transactions", "--account", "acct-1", "--limit", "50"],
    ),
    case(
        "transactions --account retired",
        &["transactions", "--account", "old-1"],
    ),
    case(
        "transactions --account unknown",
        &["transactions", "--account", "nope"],
    ),
    case("review --list", &["review", "--list"]),
    case("review without a terminal", &["review"]),
    case("alerts list", &["alerts", "list"]),
    case(
        "alerts list --since",
        &["alerts", "list", "--since", "2026-11-01"],
    ),
    case(
        "report daily",
        &["report", "daily", "--dry-run", "--period-of", "2026-11-12"],
    ),
    case(
        "report weekly",
        &["report", "weekly", "--dry-run", "--period-of", "2026-11-12"],
    ),
    case(
        "report monthly",
        &[
            "report",
            "monthly",
            "--dry-run",
            "--period-of",
            "2026-10-15",
        ],
    ),
    case(
        "report quarterly",
        &[
            "report",
            "quarterly",
            "--dry-run",
            "--period-of",
            "2026-08-15",
        ],
    ),
    case(
        "report annual",
        &["report", "annual", "--dry-run", "--period-of", "2026-06-15"],
    ),
    case("report, unknown kind", &["report", "hourly", "--dry-run"]),
    case(
        "report, --out without --dry-run",
        &["report", "monthly", "--out", "x.html"],
    ),
    case(
        "report, --dry-run with --force",
        &["report", "monthly", "--dry-run", "--force"],
    ),
    case(
        "report, bad date",
        &["report", "monthly", "--dry-run", "--period-of", "soon"],
    ),
];

/// A `goldman server` on loopback over a copy of the fixture, killed when dropped.
struct Server {
    child: Child,
    /// Keeps the pipe the server prints to open.
    #[allow(dead_code)]
    stdout: Option<BufReader<std::process::ChildStdout>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A home holding the db config and a copy of the fixture database.
fn db_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    fs::copy(fixtures().join("db.toml"), home.path().join("db.toml")).unwrap();
    let sql = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fixture-db/goldman.sql"),
    )
    .unwrap();
    let conn = rusqlite::Connection::open(home.path().join("goldman.db")).unwrap();
    // The dump lists rows by table name, so foreign keys are off while it loads.
    conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    conn.execute_batch(&sql).unwrap();
    home
}

fn rust(home: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_goldman"));
    cmd.args(args).env_clear().current_dir(home);
    cmd.env("HOME", home)
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .env("COLUMNS", "80")
        .env("GOLDMAN_CONFIG", home.join("db.toml"));
    cmd
}

/// Starts the server over `home`'s database and connects `home`'s client to it.
fn serve(home: &Path) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = home.join("db.toml");
    let file = format!(
        "{}\n[server]\nbind = \"127.0.0.1\"\nport = {port}\n",
        fs::read_to_string(&config).unwrap()
    );
    fs::write(&config, file).unwrap();

    let mut child = rust(home, &["server"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let server = Server {
        child,
        stdout: None,
    };
    // The server says where it listens, then prints its certificate's fingerprint.
    let mut listening = String::new();
    stdout.read_line(&mut listening).unwrap();
    assert!(
        listening.contains("listening"),
        "the server said: {listening:?}"
    );
    let mut server = server;
    server.stdout = Some(stdout);

    let added = rust(home, &["server", "token", "add", "harness"])
        .output()
        .unwrap();
    assert!(added.status.success(), "{}", text(&added.stderr));
    let token = text(&added.stdout).trim().to_owned();
    let mut connect = rust(home, &["connect", &format!("https://127.0.0.1:{port}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    connect
        .stdin
        .take()
        .unwrap()
        .write_all(format!("y\n{token}\n").as_bytes())
        .unwrap();
    let done = connect.wait_with_output().unwrap();
    assert!(
        done.status.success(),
        "goldman connect failed: {}",
        text(&done.stderr)
    );
    server
}

/// Paths that differ by design: each build has its own home.
fn without_home(text: &str, home: &Path) -> String {
    text.replace(home.to_str().unwrap(), "<home>")
}

#[test]
fn python_and_rust_print_the_same_from_the_fixture_database() {
    let Some(python) = std::env::var_os("GOLDMAN_DIFF_PY").map(PathBuf::from) else {
        eprintln!("skipped: set GOLDMAN_DIFF_PY to the Python goldman executable");
        return;
    };
    let (py_home, rs_home) = (db_home(), db_home());
    let _server = serve(rs_home.path());
    let mut failures = Vec::new();
    let mut printed = 0;
    for case in DB_CASES {
        let mut py_cmd = Command::new(&python);
        py_cmd
            .args(case.args)
            .env_clear()
            .current_dir(py_home.path())
            .env("HOME", py_home.path())
            .env("TZ", "UTC")
            .env("LC_ALL", "C")
            .env("COLUMNS", "80")
            .env("GOLDMAN_CONFIG", py_home.path().join("db.toml"));
        let py = py_cmd.output().unwrap();
        let rs = rust(rs_home.path(), case.args).output().unwrap();

        if py.status.code() != rs.status.code() {
            failures.push(format!(
                "{}: exit status python {:?}, rust {:?}",
                case.name,
                py.status.code(),
                rs.status.code()
            ));
        }
        if !case.compare_output {
            continue;
        }
        printed += usize::from(!py.stdout.is_empty());
        for (stream, py_text, rs_text) in [
            ("stdout", text(&py.stdout), text(&rs.stdout)),
            ("stderr", text(&py.stderr), text(&rs.stderr)),
        ] {
            let (py_text, rs_text) = (
                without_home(&py_text, py_home.path()),
                without_home(&rs_text, rs_home.path()),
            );
            if py_text != rs_text {
                failures.push(format!(
                    "{}: {stream} differs\n{}",
                    case.name,
                    diff(&py_text, &rs_text)
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    // Guards against two empty outputs agreeing because neither build read anything.
    assert!(printed >= 30, "only {printed} cases printed anything");
}
