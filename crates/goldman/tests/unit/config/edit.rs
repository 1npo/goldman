//! Editing one key of `config.toml` in place.
//!
//! CONFIG-B004.

use goldman::config::edit::set_key;

fn text(v: &str) -> toml::Value {
    toml::Value::String(v.to_owned())
}

#[test]
fn a_key_is_replaced_on_its_own_line_and_comments_stay() {
    let before = "# mine\ntimezone = \"UTC\"\n\n[schedule]\n# reports\nreport-weekly = \"07:05\" # Monday\nbackup = \"03:30\"\n";

    let after = set_key(
        before,
        "schedule",
        "report-weekly",
        Some(&text("sun 08:00")),
    )
    .unwrap();

    assert_eq!(
        after,
        "# mine\ntimezone = \"UTC\"\n\n[schedule]\n# reports\nreport-weekly = \"sun 08:00\"\nbackup = \"03:30\"\n"
    );
}

#[test]
fn a_new_key_goes_after_the_tables_last_line_before_the_blank_ones() {
    let before = "[schedule]\nbackup = \"03:30\"\n\n[alerts]\nthresholds = [0.5]\n";

    let after = set_key(
        before,
        "schedule",
        "sync-minute",
        Some(&toml::Value::Integer(5)),
    )
    .unwrap();

    assert_eq!(
        after,
        "[schedule]\nbackup = \"03:30\"\nsync-minute = 5\n\n[alerts]\nthresholds = [0.5]\n"
    );
}

#[test]
fn a_missing_table_is_added_at_the_end() {
    let after = set_key(
        "timezone = \"UTC\"\n",
        "schedule",
        "backup",
        Some(&text("off")),
    )
    .unwrap();

    assert_eq!(
        after,
        "timezone = \"UTC\"\n\n[schedule]\nbackup = \"off\"\n"
    );
}

#[test]
fn an_empty_file_gets_the_table() {
    let after = set_key("", "schedule", "backup", Some(&text("off"))).unwrap();

    assert_eq!(after, "[schedule]\nbackup = \"off\"\n");
}

#[test]
fn no_value_removes_the_key() {
    let before = "[schedule]\nbackup = \"off\"\nrefresh = \"06:00\"\n";

    let after = set_key(before, "schedule", "backup", None).unwrap();

    assert_eq!(after, "[schedule]\nrefresh = \"06:00\"\n");
}

#[test]
fn removing_a_key_that_is_not_there_changes_nothing() {
    let before = "timezone = \"UTC\"\n";

    assert_eq!(set_key(before, "schedule", "backup", None).unwrap(), before);
}

#[test]
fn a_table_written_with_dotted_keys_is_refused() {
    let before = "schedule.backup = \"03:30\"\n";

    let error = set_key(before, "schedule", "backup", Some(&text("off")))
        .unwrap_err()
        .to_string();

    assert!(error.contains("Cannot update schedule.backup"), "{error}");
}
