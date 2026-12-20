//! `goldman connect`: finding the server, confirming its certificate, checking the
//! token, and saving both.

use goldman::mdns::Found;

use super::Machine;
use crate::fakes::remote::{FINGERPRINT, URL};

/// What the user types: trust the server, then the token.
fn answers(machine: &Machine) -> String {
    format!("y\n{}\n", machine.api().token)
}

fn saved_config() -> String {
    format!("[client]\nurl = \"{URL}\"\nfingerprint = \"{FINGERPRINT}\"\n")
}

mod with_a_url {
    use super::*;

    #[test]
    fn on_a_terminal_the_token_is_read_without_echoing_it() {
        let mut machine = Machine::new();
        machine.interactive = true;
        machine
            .host
            .secrets
            .lock()
            .unwrap()
            .push(Some(machine.api().token.clone()));

        let run = machine.run_with_input(&["connect", URL], "y\n");

        assert_eq!(run.code, 0, "{}", run.stderr);
        assert!(!run.stdout.contains(&machine.api().token), "{}", run.stdout);
        assert_eq!(
            *machine.host.secret_prompts.lock().unwrap(),
            ["Device token (from goldman server token add DEVICE on the server):"]
        );
        assert_eq!(
            machine.fs.text(Machine::token_file()),
            Some(format!("{}\n", machine.api().token))
        );
    }

    #[test]
    fn giving_up_at_the_token_prompt_saves_nothing() {
        let mut machine = Machine::new();
        machine.interactive = true;
        machine.host.secrets.lock().unwrap().push(None);

        let run = machine.run_with_input(&["connect", URL], "y\n");

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (1, "error: Not connected: no token given.\n")
        );
        assert_eq!(machine.fs.text(Machine::token_file()), None);
    }

    #[test]
    fn confirming_the_fingerprint_and_giving_a_token_connects() {
        let machine = Machine::new();

        let run = machine.run_with_input(&["connect", URL], &answers(&machine));

        assert_eq!((run.code, run.stderr.as_str()), (0, ""));
        assert_eq!(
            run.stdout,
            format!(
                "The server at {URL} presents a certificate with this SHA-256 fingerprint:\n  \
                 {FINGERPRINT}\n\
                 Check that it matches the one `goldman server fingerprint` prints on the server.\n\
                 Trust this server? [y/N]: \
                 Device token (from goldman server token add DEVICE on the server): \
                 Connected to {URL} as 'test' (server goldman {}, API v1).\n",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert_eq!(
            machine.fs.text(Machine::config_file()),
            Some(saved_config())
        );
        assert_eq!(
            machine.fs.text(Machine::token_file()),
            Some(format!("{}\n", machine.api().token))
        );
        assert_eq!(machine.fs.mode(Machine::token_file()), Some(0o600));
    }

    #[test]
    fn after_connecting_commands_reach_the_server() {
        let machine = Machine::new();
        machine.run_with_input(&["connect", URL], &answers(&machine));

        let run = machine.run(&["db", "path"]);

        assert_eq!((run.code, run.stdout.as_str()), (0, "/data/goldman.db\n"));
    }

    #[test]
    fn the_scheme_and_port_may_be_left_out() {
        let machine = Machine::new();

        let run = machine.run_with_input(&["connect", "server.test/"], &answers(&machine));

        assert_eq!(run.code, 0, "{}", run.stderr);
        assert_eq!(*machine.remote.probed.lock().unwrap(), [URL]);
    }

    #[test]
    fn the_rest_of_the_config_file_is_kept() {
        let machine = Machine::new();
        machine
            .fs
            .put(Machine::config_file(), "# mine\n[email]\nhost = \"mail\"\n");

        machine.run_with_input(&["connect", URL], &answers(&machine));

        assert_eq!(
            machine.fs.text(Machine::config_file()).unwrap(),
            format!("# mine\n[email]\nhost = \"mail\"\n\n{}", saved_config())
        );
    }

    #[test]
    fn declining_the_fingerprint_saves_nothing_and_sends_nothing() {
        let machine = Machine::new();

        let run = machine.run_with_input(&["connect", URL], "n\n");

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (1, "error: Not connected.\n")
        );
        assert_eq!(machine.fs.text(Machine::config_file()), None);
        assert!(machine.remote.sent().is_empty());
    }

    #[test]
    fn no_answer_at_all_is_a_no() {
        let run = Machine::new().run_with_input(&["connect", URL], "");

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (1, "error: Not connected.\n")
        );
    }

    #[test]
    fn an_empty_token_saves_nothing() {
        let machine = Machine::new();

        let run = machine.run_with_input(&["connect", URL], "yes\n\n");

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (1, "error: Not connected: no token given.\n")
        );
        assert_eq!(machine.fs.text(Machine::token_file()), None);
    }

    #[test]
    fn a_token_the_server_refuses_saves_nothing() {
        let machine = Machine::new();

        let run = machine.run_with_input(&["connect", URL], "y\nwrong\n");

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (
                1,
                "error: The server refused the token. Make one with goldman server token add \
                 DEVICE on the server.\n"
            )
        );
        assert_eq!(machine.fs.text(Machine::config_file()), None);
        assert_eq!(machine.fs.text(Machine::token_file()), None);
    }

    #[test]
    fn a_server_that_does_not_answer_is_an_error() {
        let run = Machine::new().run_with_input(&["connect", "https://nowhere:1"], "y\n");

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (
                1,
                "error: Cannot reach the server at https://nowhere:1: cannot connect\n"
            )
        );
    }

    #[test]
    fn a_url_that_is_not_https_is_refused() {
        let run = Machine::new().run(&["connect", "http://server.test:24443"]);

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (
                1,
                "error: Not a server URL: http://server.test:24443 (expected https://HOST:PORT)\n"
            )
        );
    }
}

mod on_the_lan {
    use super::*;

    fn found(name: &str, url: &str) -> Found {
        Found {
            name: name.to_owned(),
            url: url.to_owned(),
            version: Some("0.20.0".to_owned()),
        }
    }

    #[test]
    fn the_only_server_found_is_used() {
        let machine = Machine::new();
        *machine.remote.found.lock().unwrap() = vec![found("homebox", URL)];

        let run = machine.run_with_input(&["connect"], &answers(&machine));

        assert_eq!(run.code, 0, "{}", run.stderr);
        assert!(
            run.stdout.starts_with(&format!(
                "Looking for goldman servers on the LAN...\nFound homebox at {URL}\n"
            )),
            "{}",
            run.stdout
        );
        assert_eq!(
            machine.fs.text(Machine::config_file()),
            Some(saved_config())
        );
    }

    #[test]
    fn among_several_the_user_picks_one() {
        let machine = Machine::new();
        *machine.remote.found.lock().unwrap() = vec![
            found("attic", "https://10.0.0.9:24443"),
            found("homebox", URL),
        ];

        let run = machine.run_with_input(&["connect"], &format!("2\n{}", answers(&machine)));

        assert_eq!(run.code, 0, "{}", run.stderr);
        assert!(run.stdout.contains(&format!(
            "1. attic at https://10.0.0.9:24443\n2. homebox at {URL}\nServer [1-2]: "
        )));
        assert_eq!(*machine.remote.probed.lock().unwrap(), [URL]);
    }

    #[test]
    fn a_choice_out_of_range_connects_to_nothing() {
        let machine = Machine::new();
        *machine.remote.found.lock().unwrap() = vec![
            found("attic", "https://10.0.0.9:24443"),
            found("homebox", URL),
        ];

        let run = machine.run_with_input(&["connect"], "3\n");

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (1, "error: Not connected: no server chosen.\n")
        );
        assert!(machine.remote.probed.lock().unwrap().is_empty());
    }

    #[test]
    fn nothing_found_says_how_to_give_the_url() {
        let run = Machine::new().run(&["connect"]);

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (
                1,
                "error: No goldman server answered on the LAN. Give its URL: \
                 goldman connect https://HOST:24443\n"
            )
        );
    }
}
