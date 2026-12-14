//! Fails when a unit-test file reaches a system boundary. Unit tests (`tests/unit/`),
//! the cases they share with the integration target (`tests/cases/`), and the fakes
//! (`tests/fakes/`) read and write no disk and open no
//! sockets or subprocesses; anything that needs one is an integration test
//! (`tests/integration/`). The fakes stand in for the boundary instead.

use std::fs;
use std::path::{Path, PathBuf};

const FORBIDDEN: &[&str] = &[
    "std::fs",
    "tokio::fs",
    "std::net",
    "tokio::net",
    "std::process",
    "tokio::process",
    "tempfile",
    "reqwest",
    "rusqlite",
    "SqliteDb",
    "TcpListener",
    "TcpStream",
    "Command::new",
];

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.map(|e| e.expect("directory entry").path()) {
        if entry.is_dir() {
            rust_files(&entry, found);
        } else if entry.extension().is_some_and(|e| e == "rs") {
            found.push(entry);
        }
    }
}

#[test]
fn unit_tests_and_fakes_touch_no_system_boundary() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut files = Vec::new();
    rust_files(&root.join("unit"), &mut files);
    rust_files(&root.join("fakes"), &mut files);
    rust_files(&root.join("cases"), &mut files);
    assert!(
        !files.is_empty(),
        "found no unit-test files under {}",
        root.display()
    );

    let mut violations = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("readable source");
        for (number, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for word in FORBIDDEN.iter().filter(|word| line.contains(**word)) {
                violations.push(format!(
                    "{}:{}: `{word}`",
                    file.strip_prefix(&root).unwrap_or(file).display(),
                    number + 1
                ));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "unit tests must use fakes, not the system; move these to tests/integration/ (or write the case against `Database`):\n{}",
        violations.join("\n")
    );
}
