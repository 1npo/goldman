//! `goldman doctor`: the server's checks, then this machine's connection to it.

use std::sync::Arc;

use goldman::secrets::SecretName;

use super::Machine;
use crate::fakes::services::{Setup, setup};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[test]
fn prints_the_servers_checks_then_the_clients() {
    let Setup { services, .. } = setup(false);
    let machine = Machine::connected_with(Arc::new(services));

    let run = machine.run(&["doctor"]);

    assert_eq!((run.code, run.stderr.as_str()), (0, ""), "{run:?}");
    assert_eq!(
        run.stdout,
        format!(
            "OK    config: /fake/config.toml\n\
             OK    plaid-client-id: is set\n\
             OK    plaid-secret: is set\n\
             OK    smtp-password: is set\n\
             OK    typesafe-api-key: is set\n\
             OK    gcp-home-key: is set\n\
             OK    token store: 1 sandbox Item(s) in the fake store\n\
             OK    database: /fake/goldman.db opens and reads\n\
             WARN  items: no linked Items in the database\n\
             SKIP  smtp: no [email] host in config.toml\n\
             SKIP  pubsub: GCP_HOME_KEY is not set (only the webhook listener needs it)\n\
             SKIP  webhook loop: the server runs no webhook loop\n\
             OK    connection: https://server.test:24443 answers as goldman {VERSION} (api v1)\n\
             OK    device token: accepted as 'test'\n\
             OK    versions: both run goldman {VERSION}\n"
        )
    );
}

#[test]
fn a_failed_server_check_exits_1() {
    let Setup { rig, services, .. } = setup(false);
    rig.secrets_missing
        .lock()
        .unwrap()
        .push(SecretName::PlaidSecret);
    let machine = Machine::connected_with(Arc::new(services));

    let run = machine.run(&["doctor"]);

    assert_eq!(run.code, 1, "{run:?}");
    assert!(
        run.stdout
            .contains("FAIL  plaid-secret: is not set (needed for syncing and linking)\n")
    );
    assert!(run.stdout.contains("OK    connection: "));
}

#[test]
fn a_server_that_cannot_run_its_checks_still_shows_the_connection() {
    let run = Machine::connected().run(&["doctor"]);

    assert_eq!(run.code, 1, "{run:?}");
    assert!(
        run.stdout.starts_with(
            "FAIL  server checks: This server has no connection to Plaid or email\n\
         OK    connection: "
        ),
        "{run:?}"
    );
}

#[test]
fn an_unconnected_machine_fails_the_connection_check() {
    let run = Machine::new().run(&["doctor"]);

    assert_eq!(
        (run.code, run.stdout.as_str()),
        (
            1,
            "FAIL  connection: this machine is not connected to a goldman server (run goldman connect)\n"
        )
    );
}

#[test]
fn a_missing_token_fails_the_token_check() {
    let machine = Machine::connected();
    machine.fs.remove(Machine::token_file());

    let run = machine.run(&["doctor"]);

    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(
        run.stdout,
        format!(
            "FAIL  device token: none in {} (run goldman connect)\n",
            Machine::token_file().display()
        )
    );
}

#[test]
fn a_revoked_token_fails_the_token_check() {
    let machine = Machine::connected();
    machine.fs.put(Machine::token_file(), "not-a-token\n");

    let run = machine.run(&["doctor"]);

    assert_eq!(
        (run.code, run.stdout.as_str()),
        (
            1,
            "FAIL  device token: A valid device token is required (run goldman connect again)\n"
        )
    );
}

#[test]
fn a_wrong_pin_fails_the_connection_check() {
    let machine = Machine::connected();
    machine.fs.put(
        Machine::config_file(),
        &format!(
            "[client]\nurl = \"{}\"\nfingerprint = \"00\"\n",
            crate::fakes::remote::URL
        ),
    );

    let run = machine.run(&["doctor"]);

    assert_eq!(
        (run.code, run.stdout.as_str()),
        (
            1,
            "FAIL  connection: The server presented a certificate that does not match\n"
        )
    );
}

mod webhook_loop {
    use goldman::doctor::{Status, webhook_loop};
    use goldman::server::runtime::WebhookState;

    fn ts(text: &str) -> jiff::Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn each_state_is_a_check() {
        let since = ts("2026-12-16T07:00:00Z");
        let cases = [
            (WebhookState::Off, Status::Skip),
            (WebhookState::Starting, Status::Ok),
            (WebhookState::Running { since }, Status::Ok),
            (
                WebhookState::Retrying {
                    message: "reset".to_owned(),
                    failures: 1,
                    since,
                },
                Status::Warn,
            ),
            (
                WebhookState::Retrying {
                    message: "reset".to_owned(),
                    failures: 3,
                    since,
                },
                Status::Fail,
            ),
            (
                WebhookState::Stopped {
                    message: "no credentials".to_owned(),
                    since,
                },
                Status::Fail,
            ),
        ];
        for (state, status) in cases {
            let check = webhook_loop(&state);
            assert_eq!(check.status, status, "{state:?}");
            assert_eq!(check.name, "webhook loop");
        }
    }
}
