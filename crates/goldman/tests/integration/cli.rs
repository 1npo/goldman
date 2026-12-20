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

// Without a display. On Windows there always is one, and bare `goldman` opens the
// app (tests/unit/cli/ui.rs covers that); here it would wait for its window to close.
#[cfg(not(windows))]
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

// --- server ----------------------------------------------------------------------------

fn data_dir(home: &Path) -> std::path::PathBuf {
    if cfg!(windows) {
        home.join("AppData").join("goldman")
    } else {
        home.join(".local/share/goldman")
    }
}

#[test]
fn token_add_prints_only_the_token() {
    let h = home();

    let out = goldman(h.path(), &["server", "token", "add", "laptop"], &[]);

    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert_eq!(stdout.trim_end().len(), 64, "{stdout}");
    assert!(stdout.ends_with('\n'));
    assert!(data_dir(h.path()).join("devices.json").exists());
    assert!(
        !fs::read_to_string(data_dir(h.path()).join("devices.json"))
            .unwrap()
            .contains(stdout.trim_end())
    );
}

#[test]
fn server_fingerprint_prints_the_start_up_line_for_the_certificate_on_disk() {
    let h = home();
    fs::create_dir_all(data_dir(h.path())).unwrap();
    let made = goldman::server::Identity::load_or_create(&data_dir(h.path())).unwrap();

    let out = goldman(h.path(), &["server", "fingerprint"], &[]);

    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        format!("Certificate fingerprint (SHA-256): {}\n", made.fingerprint)
    );
}

#[test]
fn server_fingerprint_does_not_make_a_certificate() {
    let h = home();

    let out = goldman(h.path(), &["server", "fingerprint"], &[]);

    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(stderr.starts_with("error: "), "{stderr}");
    assert!(stderr.contains("goldman server"), "{stderr}");
    assert!(!data_dir(h.path()).join("server-cert.pem").exists());
}

#[test]
fn token_list_and_revoke_manage_the_devices() {
    let h = home();
    goldman(h.path(), &["server", "token", "add", "laptop"], &[]);
    goldman(h.path(), &["server", "token", "add", "phone"], &[]);

    let list = goldman(h.path(), &["server", "token", "list"], &[]);
    let revoke = goldman(h.path(), &["server", "token", "revoke", "laptop"], &[]);
    let after = goldman(h.path(), &["server", "token", "list"], &[]);

    let lines: Vec<_> = text(&list.stdout).lines().map(str::to_owned).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("laptop ") && lines[1].starts_with("phone "));
    assert_eq!(text(&revoke.stdout), "Revoked 'laptop'\n");
    let names: Vec<_> = text(&after.stdout)
        .lines()
        .map(|l| l.split_whitespace().next().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["phone"]);
}

#[test]
fn an_empty_token_list_says_so() {
    let h = home();

    let out = goldman(h.path(), &["server", "token", "list"], &[]);

    assert!(out.status.success());
    assert_eq!(text(&out.stdout), "No devices have a token\n");
}

#[test]
fn token_errors_exit_with_status_1() {
    let h = home();
    goldman(h.path(), &["server", "token", "add", "laptop"], &[]);

    let again = goldman(h.path(), &["server", "token", "add", "laptop"], &[]);
    let ghost = goldman(h.path(), &["server", "token", "revoke", "ghost"], &[]);

    assert_eq!(again.status.code(), Some(1));
    assert_eq!(
        text(&again.stderr),
        "error: Device 'laptop' already has a token\n"
    );
    assert_eq!(ghost.status.code(), Some(1));
    assert_eq!(text(&ghost.stderr), "error: No device named 'ghost'\n");
}

#[test]
fn listen_is_a_hidden_alias_of_server() {
    let h = home();
    goldman(h.path(), &["server", "token", "add", "laptop"], &[]);

    let out = goldman(h.path(), &["listen", "token", "list"], &[]);
    let help = goldman(h.path(), &["--help"], &[]);

    assert!(text(&out.stdout).starts_with("laptop "));
    assert!(text(&help.stdout).contains("server"));
    assert!(!text(&help.stdout).contains("listen"));
}

#[cfg(unix)]
#[test]
fn the_server_starts_from_the_config_and_stops_on_sigterm() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let h = home();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let file = h.path().join("goldman.toml");
    fs::write(
        &file,
        format!("[server]\nbind = \"127.0.0.1\"\nport = {port}\n"),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_goldman"))
        .arg("server")
        .env_clear()
        .env("HOME", h.path())
        .env("GOLDMAN_CONFIG", &file)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();

    let listening = lines.next().unwrap().unwrap();
    let fingerprint = lines.next().unwrap().unwrap();
    let cert = fs::read_to_string(data_dir(h.path()).join("server-cert.pem")).unwrap();
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    let status = child.wait().unwrap();

    assert_eq!(
        listening,
        format!("goldman server listening on https://127.0.0.1:{port}")
    );
    assert_eq!(
        fingerprint,
        format!(
            "Certificate fingerprint (SHA-256): {}",
            goldman::server::fingerprint_of_pem(&cert).unwrap()
        )
    );
    assert!(status.success());
}
