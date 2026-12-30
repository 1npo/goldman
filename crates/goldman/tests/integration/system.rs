//! The real filesystem seam, and logging as a whole process does it.

use std::process::Command;
use std::sync::Arc;

use goldman::config::Env;
use goldman::logging::{self, LogBook, RecentLog};
use goldman::secrets::Secret;
use goldman::system::{Fs, OsFs};

/// SYSTEM-B001.
#[test]
fn a_private_file_is_replaced_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (path, second_name) = (dir.path().join("kept.json"), dir.path().join("old.json"));
    OsFs.write_private(&path, b"the old contents").unwrap();
    // A second name for the old file: writing into that file would change this too.
    std::fs::hard_link(&path, &second_name).unwrap();

    OsFs.write_private(&path, b"new").unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert_eq!(std::fs::read(&second_name).unwrap(), b"the old contents");
    // No temporary file is left.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

/// SYSTEM-B002.
#[cfg(unix)]
#[test]
fn a_private_file_and_folder_are_the_owners_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("outer/private");
    let path = folder.join("secret");

    OsFs.create_private_dir(&folder).unwrap();
    OsFs.write_private(&path, b"x").unwrap();

    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&folder), mode(&path)), (0o700, 0o600));
}

const LOGGING: &str = "GOLDMAN_TEST_LOGS_A_SECRET";
const SECRET: &str = "system-b003-secret";

/// SYSTEM-B003.
///
/// The subscriber and the log book belong to the process, so the test runs itself again
/// as a process of its own that does the logging.
#[test]
fn a_registered_secret_reaches_neither_stderr_nor_the_log_book() {
    if std::env::var_os(LOGGING).is_some() {
        let book = Arc::new(LogBook::new(Box::new(RecentLog::new(10))));
        logging::init(tracing::Level::INFO, &Env::default());
        logging::keep_in(book.clone());
        let _secret = Secret::new(SECRET.to_owned());

        tracing::info!(token = SECRET, "logging {SECRET}");

        for entry in book.query(10, "INFO", None, None) {
            println!("book: {}", entry.message);
        }
        return;
    }

    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "system::a_registered_secret_reaches_neither_stderr_nor_the_log_book",
            "--nocapture",
        ])
        .env(LOGGING, "1")
        .output()
        .unwrap();

    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stdout}{stderr}");
    assert!(stdout.contains("book: logging *** token=***"), "{stdout}");
    assert!(stderr.contains("logging ***"), "{stderr}");
    assert!(!stdout.contains(SECRET), "{stdout}");
    assert!(!stderr.contains(SECRET), "{stderr}");
}
