//! The differential harness: runs the same read-only command lines through the Python
//! CLI and the Rust CLI and compares what they print.
//!
//! It runs only when `GOLDMAN_DIFF_PY` names the Python `goldman` executable, such as
//! `.venv/bin/goldman` after `uv sync`; otherwise it prints why it skipped and passes.
//! CI sets the variable on Linux. Both builds get the same clean environment: a
//! temporary home, `TZ=UTC`, `LC_ALL=C`, and the fixture config.
//!
//! The exit status must match. Stdout and stderr must match byte for byte too, except
//! in cases that print help or usage errors, whose text differs by design.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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
