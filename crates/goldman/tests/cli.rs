//! The `goldman` binary, end to end.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

/// Runs `goldman` with `args` in a clean environment whose home is `home`.
fn goldman(home: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_goldman"));
    cmd.args(args)
        .env_clear()
        .env("HOME", home)
        .env("USERPROFILE", home);
    cmd.env("APPDATA", home.join("AppData"))
        .env("TZ", "UTC")
        .env("LC_ALL", "C");
    if let Some(root) = std::env::var_os("SYSTEMROOT") {
        cmd.env("SYSTEMROOT", root);
    }
    cmd.envs(env.iter().copied());
    cmd.output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn home() -> TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn version_names_the_app_and_api_versions() {
    let h = home();

    let out = goldman(h.path(), &["--version"], &[]);

    assert!(out.status.success());
    assert_eq!(
        text(&out.stdout),
        format!("goldman {} (api v1)\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn bare_goldman_prints_help() {
    let h = home();

    let out = goldman(h.path(), &[], &[]);

    assert!(out.status.success());
    let stdout = text(&out.stdout);
    assert!(stdout.contains("Usage: goldman"), "{stdout}");
    assert!(stdout.contains("config"), "{stdout}");
}

#[test]
fn config_without_a_subcommand_is_a_usage_error() {
    let h = home();

    let out = goldman(h.path(), &["config"], &[]);

    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("show"));
}

#[test]
fn an_unknown_command_is_a_usage_error() {
    let h = home();

    let out = goldman(h.path(), &["nosuch"], &[]);

    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn config_show_prints_the_effective_config() {
    let h = home();
    let file = h.path().join("goldman.toml");
    fs::write(
        &file,
        "timezone = \"America/New_York\"\n[link]\nport = 9000\n",
    )
    .unwrap();

    let out = goldman(
        h.path(),
        &["config", "show"],
        &[("GOLDMAN_CONFIG", file.to_str().unwrap())],
    );

    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(
        stdout.starts_with(&format!("# Config file: {} (found)\n\n", file.display())),
        "{stdout}"
    );
    assert!(
        stdout.contains("timezone = \"America/New_York\"\n"),
        "{stdout}"
    );
    assert!(stdout.contains("\n[link]\nport = 9000\n"), "{stdout}");
    assert!(
        stdout.ends_with("# gcp-home-key: unset (env GCP_HOME_KEY)\n"),
        "{stdout}"
    );
    assert_eq!(text(&out.stderr), "");
}

#[test]
fn the_config_option_works_before_or_after_the_command() {
    let h = home();
    let file = h.path().join("goldman.toml");
    fs::write(&file, "[link]\nport = 9001\n").unwrap();
    let f = file.to_str().unwrap();

    for args in [
        &["--config", f, "config", "show"][..],
        &["config", "show", "--config", f],
    ] {
        let out = goldman(h.path(), args, &[]);
        assert!(text(&out.stdout).contains("port = 9001"), "{args:?}");
    }
}

#[test]
fn an_invalid_config_fails_with_its_message() {
    let h = home();
    let file = h.path().join("goldman.toml");
    fs::write(&file, "[link]\nport = 0\n").unwrap();

    let out = goldman(
        h.path(),
        &["--config", file.to_str().unwrap(), "config", "show"],
        &[],
    );

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stderr),
        format!(
            "error: Invalid configuration:\n  {}: link.port must be between 1 and 65535 (got 0)\n",
            file.display()
        )
    );
    assert_eq!(text(&out.stdout), "");
}

#[test]
fn config_warnings_are_logged_to_stderr() {
    let h = home();
    let file = h.path().join("goldman.toml");
    fs::write(
        &file,
        "[plaid]\nredirect_uri = \"https://h.example.com/r\"\n",
    )
    .unwrap();

    let out = goldman(
        h.path(),
        &["--config", file.to_str().unwrap(), "config", "show"],
        &[],
    );

    assert!(out.status.success());
    let stderr = text(&out.stderr);
    assert!(stderr.contains("WARN"), "{stderr}");
    assert!(
        stderr.contains("plaid.redirect_uri is no longer used"),
        "{stderr}"
    );
}

#[test]
fn log_level_error_hides_warnings() {
    let h = home();
    let file = h.path().join("goldman.toml");
    fs::write(
        &file,
        "[plaid]\nredirect_uri = \"https://h.example.com/r\"\n",
    )
    .unwrap();
    let f = file.to_str().unwrap();

    let flag = goldman(
        h.path(),
        &["--log-level", "error", "--config", f, "config", "show"],
        &[],
    );
    let env = goldman(
        h.path(),
        &["--config", f, "config", "show"],
        &[("GOLDMAN_LOG_LEVEL", "ERROR")],
    );

    assert_eq!(text(&flag.stderr), "");
    assert_eq!(text(&env.stderr), "");
}

#[test]
fn a_bad_log_level_is_a_usage_error() {
    let h = home();

    let out = goldman(h.path(), &["--log-level", "loud", "config", "show"], &[]);

    assert_eq!(out.status.code(), Some(2));
}
