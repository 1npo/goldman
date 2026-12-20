//! `goldman config show` on a client: this machine's file before it connects, then the
//! server's configuration followed by the client's.

use super::Machine;
use crate::fakes::remote::{FINGERPRINT, URL};

#[test]
fn before_connecting_it_shows_the_local_file_as_before() {
    let run = Machine::new().run(&["config", "show"]);

    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    let first = run.stdout.lines().next().unwrap();
    assert_eq!(
        first,
        format!(
            "# Config file: {} (not found; defaults)",
            Machine::config_file().display()
        )
    );
    assert!(!run.stdout.contains("[client]"));
}

#[test]
fn once_connected_it_shows_the_server_then_the_client() {
    let run = Machine::connected().run(&["config", "show"]);

    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(
        run.stdout,
        format!(
            "# Server: {URL}\n# the server's config\n\n# Client: {}\n[client]\n\
             url = \"{URL}\"\nfingerprint = \"{FINGERPRINT}\"\ntheme = \"system\"\nauto_day_from = \"07:00\"\n\
             auto_dusk_from = \"18:00\"\nauto_night_from = \"21:00\"\n# device token: *** ({})\n",
            Machine::config_file().display(),
            Machine::token_file().display()
        )
    );
}

#[test]
fn an_unreachable_server_is_an_error() {
    let machine = Machine::connected();
    machine.fs.put(
        Machine::config_file(),
        &format!("[client]\nurl = \"https://elsewhere:1\"\nfingerprint = \"{FINGERPRINT}\"\n"),
    );

    let run = machine.run(&["config", "show"]);

    assert_eq!((run.code, run.stdout.as_str()), (1, ""));
    assert_eq!(
        run.stderr,
        "error: Cannot reach the server at https://elsewhere:1: cannot connect\n"
    );
}
