//! The bridge: what the webview can ask of the Rust side, over the real router and
//! files in memory.

use std::path::PathBuf;
use std::sync::Arc;

use goldman::client::Remote;
use goldman::client::{Method, TokenCommands};
use goldman::config::Env;
use goldman::mdns::Found;
use goldman::system::Fs;
use goldman::ui::bridge::{Bridge, Server, UiError, allowed, documents};
use serde_json::json;

use crate::fakes::MemFs;
use crate::fakes::api::Api;
use crate::fakes::remote::{
    Answer, FINGERPRINT, OTHER_FINGERPRINT, OTHER_URL, RouterRemote, ScriptedRemote,
    ScriptedTransport, URL,
};

fn root() -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"C:\m" } else { "/m" })
}

fn config_file() -> PathBuf {
    root().join("config.toml")
}

fn token_file() -> PathBuf {
    root().join("client-token")
}

fn keys_file() -> PathBuf {
    root().join("keybindings.toml")
}

fn identity_file() -> PathBuf {
    root().join("client-about.json")
}

pub(super) fn bridge(fs: Arc<dyn Fs>, remote: Arc<dyn Remote + Send + Sync>) -> Bridge {
    let home = root().join("home");
    let mut env = Env::from_pairs([("TZ", "UTC")]);
    for name in ["HOME", "USERPROFILE"] {
        env.set(name, home.to_str().unwrap());
    }
    env.set("APPDATA", home.join("AppData").to_str().unwrap());
    Bridge::new(Some(config_file()), env, "UTC".to_owned(), fs, remote)
}

pub(super) struct Setup {
    pub(super) fs: Arc<MemFs>,
    pub(super) remote: Arc<RouterRemote>,
    pub(super) bridge: Bridge,
}

impl Setup {
    fn new() -> Self {
        Self::with_api(Api::start())
    }

    fn with_api(api: Api) -> Self {
        let fs = Arc::new(MemFs::new());
        let remote = Arc::new(RouterRemote::new(api));
        let bridge = bridge(fs.clone(), remote.clone());
        Self { fs, remote, bridge }
    }

    pub(super) fn connected() -> Self {
        Self::connected_to(Api::start())
    }

    /// Connected to `api` (a server with real services over fakes, say).
    pub(super) fn connected_to(api: Api) -> Self {
        let setup = Self::with_api(api);
        setup.fs.put(
            config_file(),
            &format!("[client]\nurl = \"{URL}\"\nfingerprint = \"{FINGERPRINT}\"\n"),
        );
        setup
            .fs
            .put(token_file(), &format!("{}\n", setup.remote.api.token));
        setup
    }
}

mod state {
    use super::*;

    #[test]
    fn without_a_connection_has_no_server() {
        let state = Setup::new().bridge.state().unwrap();
        assert_eq!(state.server, None);
        assert_eq!(state.theme, "system");
        assert_eq!(state.app_version, env!("CARGO_PKG_VERSION"));
        assert!(!state.build.is_empty());
        assert_eq!(state.author, "Nick OMalley");
        assert_eq!(state.repository, "https://github.com/1npo/goldman");
        assert_eq!(state.license, "Apache-2.0");
        assert_eq!(state.api_version, 2);
        assert_eq!(state.config_file, config_file().display().to_string());
    }

    #[test]
    fn the_details_name_the_apps_files() {
        let details = Setup::new()
            .bridge
            .details(Some("2.54".to_owned()))
            .unwrap();
        assert_eq!(details.config_file, config_file().display().to_string());
        assert!(details.keybindings_file.ends_with("keybindings.toml"));
        assert_eq!(details.webview.as_deref(), Some("2.54"));
    }

    #[test]
    fn follows_the_log_only_at_a_level_there_is() {
        let refused = Setup::connected().bridge.follow_logs("INFO&limit=9", 5);
        assert_eq!(refused.err().unwrap().kind, "invalid");
        let nowhere = Setup::new().bridge.follow_logs("INFO", 5);
        assert_eq!(nowhere.err().unwrap().kind, "not_connected");
    }

    #[test]
    fn names_this_machine_for_the_connect_instructions() {
        let state = Setup::new().bridge.state().unwrap();
        assert!(!state.hostname.trim().is_empty());
        assert!(!state.hostname.contains(char::is_whitespace));
    }

    #[test]
    fn names_the_saved_server_and_theme() {
        let setup = Setup::connected();
        setup.fs.put(
            config_file(),
            &format!(
                "[client]\nurl = \"{URL}\"\nfingerprint = \"{FINGERPRINT}\"\ntheme = \"dark\"\n"
            ),
        );
        let state = setup.bridge.state().unwrap();
        assert_eq!(state.server.unwrap().url, URL);
        assert_eq!(state.theme, "night"); // what the old word `dark` means now
    }

    #[test]
    fn a_server_without_a_token_is_no_connection() {
        let setup = Setup::connected();
        setup.fs.put(token_file(), "\n");
        let state = setup.bridge.state().unwrap();
        assert_eq!(state.server, None);
        assert_eq!(state.saved_url.as_deref(), Some(URL));
    }

    #[test]
    fn a_machine_never_connected_has_no_saved_address() {
        assert_eq!(Setup::new().bridge.state().unwrap().saved_url, None);
    }

    #[test]
    fn a_device_the_server_has_not_named_yet_gets_the_command_that_lists_them() {
        let server = Setup::connected().bridge.state().unwrap().server.unwrap();
        assert_eq!(
            server,
            Server {
                url: URL.to_owned(),
                fingerprint: FINGERPRINT.to_owned(),
                version: None,
                commands: TokenCommands::for_device(None),
            }
        );
    }

    #[test]
    fn asking_about_the_server_records_the_devices_name_and_the_servers_version() {
        for ask in [
            |setup: &Setup| setup.bridge.learn(),
            |setup: &Setup| drop(setup.bridge.call("GET", "/about", None).unwrap()),
        ] {
            let setup = Setup::connected();

            ask(&setup);

            let server = setup.bridge.state().unwrap().server.unwrap();
            assert_eq!(server.version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
            assert_eq!(server.commands, TokenCommands::for_device(Some("test")));
        }
    }

    #[test]
    fn what_was_recorded_for_another_token_is_not_used() {
        let setup = Setup::connected();
        setup.bridge.learn();

        setup.fs.put(token_file(), "another\n");

        let server = setup.bridge.state().unwrap().server.unwrap();
        assert_eq!(server.version, None);
        assert_eq!(server.commands, TokenCommands::for_device(None));
    }
}

mod connecting {
    use super::*;

    #[test]
    fn lists_the_servers_on_the_lan() {
        let setup = Setup::new();
        setup.remote.found.lock().unwrap().push(Found {
            name: "globule".to_owned(),
            url: URL.to_owned(),
            version: Some("0.21.1".to_owned()),
        });
        let found = setup.bridge.browse().unwrap();
        assert_eq!(
            (found[0].name.as_str(), found[0].url.as_str()),
            ("globule", URL)
        );
    }

    #[test]
    fn probing_fills_in_the_scheme_and_port() {
        let setup = Setup::new();
        let probe = setup.bridge.probe("server.test").unwrap();
        assert_eq!(
            (probe.url.as_str(), probe.fingerprint.as_str()),
            (URL, FINGERPRINT)
        );
        let error = setup.bridge.probe("ftp://server.test").unwrap_err();
        assert_eq!(error.kind, "unreachable");
        assert!(
            error.message.starts_with("Not a server URL"),
            "{}",
            error.message
        );
    }

    #[test]
    fn saves_the_server_and_the_token_once_the_server_accepts_it() {
        let setup = Setup::new();
        setup
            .fs
            .put(config_file(), "# mine\n[email]\nto = [\"a@example.com\"]\n");
        let token = setup.remote.api.token.clone();
        let about = setup
            .bridge
            .connect(URL, FINGERPRINT, &format!(" {token} "))
            .unwrap();
        assert!(!about.about.device.is_empty());
        assert_eq!(setup.fs.text(token_file()), Some(format!("{token}\n")));
        assert_eq!(
            setup.fs.text(config_file()).unwrap(),
            format!(
                "# mine\n[email]\nto = [\"a@example.com\"]\n\n[client]\nurl = \"{URL}\"\nfingerprint = \"{FINGERPRINT}\"\n"
            )
        );
        if cfg!(unix) {
            assert_eq!(setup.fs.mode(token_file()), Some(0o600));
        }
        assert!(setup.bridge.state().unwrap().server.is_some());
    }

    /// UI-B003.
    #[test]
    fn a_refused_token_saves_nothing() {
        let setup = Setup::new();
        let error = setup.bridge.connect(URL, FINGERPRINT, "wrong").unwrap_err();
        assert_eq!(error.kind, "invalid");
        assert!(error.message.starts_with("The server refused the token"));
        assert_eq!(setup.fs.text(token_file()), None);
        assert_eq!(setup.fs.text(config_file()), None);
    }

    #[test]
    fn the_new_tokens_device_is_recorded() {
        let setup = Setup::new();

        let connected = setup
            .bridge
            .connect(URL, FINGERPRINT, &setup.remote.api.token)
            .unwrap();

        assert_eq!(connected.old_token, None);
        let server = setup.bridge.state().unwrap().server.unwrap();
        assert_eq!(server.commands, TokenCommands::for_device(Some("test")));
    }

    #[test]
    fn an_empty_token_is_not_sent() {
        let setup = Setup::new();
        let error = setup.bridge.connect(URL, FINGERPRINT, "  ").unwrap_err();
        assert_eq!(
            (error.kind, error.message.as_str()),
            ("invalid", "Give the device token.")
        );
        assert!(setup.remote.sent().is_empty());
    }
}

/// Connected to the server at [`URL`] as `test`, with a second server at [`OTHER_URL`]
/// that has a token for `laptop`.
fn with_two_servers() -> (Setup, Arc<Api>, String) {
    let setup = Setup::connected();
    let other = setup.remote.add_other(Api::start());
    let token = other.devices.add("laptop").unwrap();
    (setup, other, token)
}

/// Whether `api` still accepts `token`.
fn accepts(api: &Api, token: &str) -> bool {
    api.get_with_token("/about", token).status == 200
}

fn deletions(setup: &Setup) -> usize {
    let sent = setup.remote.sent();
    sent.iter().filter(|s| s.method == Method::Delete).count()
}

mod connecting_elsewhere {
    use super::*;

    #[test]
    fn deletes_the_old_token_on_the_old_server() {
        let (setup, other, token) = with_two_servers();

        let connected = setup
            .bridge
            .connect(OTHER_URL, OTHER_FINGERPRINT, &token)
            .unwrap();

        assert_eq!(connected.old_token, None);
        assert!(!accepts(&setup.remote.api, &setup.remote.api.token));
        assert!(accepts(&other, &token));
        assert_eq!(setup.fs.text(token_file()), Some(format!("{token}\n")));
    }

    #[test]
    fn a_new_token_on_the_same_server_replaces_the_old_one_there() {
        let setup = Setup::connected();
        let again = setup.remote.api.devices.add("again").unwrap();

        setup.bridge.connect(URL, FINGERPRINT, &again).unwrap();

        assert!(!accepts(&setup.remote.api, &setup.remote.api.token));
        assert!(accepts(&setup.remote.api, &again));
    }

    #[test]
    fn the_same_token_entered_again_is_kept() {
        let setup = Setup::connected();
        let token = setup.remote.api.token.clone();

        let connected = setup.bridge.connect(URL, FINGERPRINT, &token).unwrap();

        assert_eq!(connected.old_token, None);
        assert_eq!(deletions(&setup), 0);
        assert!(accepts(&setup.remote.api, &token));
    }

    #[test]
    fn a_refused_new_token_deletes_nothing() {
        let (setup, _, _) = with_two_servers();

        setup
            .bridge
            .connect(OTHER_URL, OTHER_FINGERPRINT, "wrong")
            .unwrap_err();

        assert_eq!(deletions(&setup), 0);
        assert!(accepts(&setup.remote.api, &setup.remote.api.token));
    }

    #[test]
    fn a_server_that_moved_has_the_old_token_deleted_at_its_new_address() {
        let setup = Setup::connected();
        setup.fs.put(
            config_file(),
            &format!(
                "[client]\nurl = \"https://gone.test:24443\"\nfingerprint = \"{FINGERPRINT}\"\n"
            ),
        );
        let new = setup.remote.api.devices.add("new").unwrap();

        let connected = setup.bridge.connect(URL, FINGERPRINT, &new).unwrap();

        assert_eq!(connected.old_token, None);
        assert!(!accepts(&setup.remote.api, &setup.remote.api.token));
    }

    #[test]
    fn an_old_server_that_cannot_be_reached_leaves_you_connected_and_says_so() {
        let setup = Setup::connected();
        setup.bridge.learn();
        setup.fs.put(
            config_file(),
            &format!(
                "[client]\nurl = \"https://gone.test:24443\"\nfingerprint = \"{OTHER_FINGERPRINT}\"\n"
            ),
        );

        let connected = setup
            .bridge
            .connect(
                URL,
                FINGERPRINT,
                &setup.remote.api.devices.add("new").unwrap(),
            )
            .unwrap();

        let left = connected.old_token.unwrap();
        assert_eq!(left.url, "https://gone.test:24443");
        assert_eq!(left.version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(left.reason, "cannot connect");
        assert_eq!(left.commands, TokenCommands::for_device(Some("test")));
        assert_eq!(setup.bridge.state().unwrap().server.unwrap().url, URL);
    }

    #[test]
    fn an_old_token_never_named_is_looked_up_with_the_list() {
        let setup = Setup::connected();
        setup.fs.put(
            config_file(),
            &format!(
                "[client]\nurl = \"https://gone.test:24443\"\nfingerprint = \"{OTHER_FINGERPRINT}\"\n"
            ),
        );

        let connected = setup
            .bridge
            .connect(
                URL,
                FINGERPRINT,
                &setup.remote.api.devices.add("new").unwrap(),
            )
            .unwrap();

        let left = connected.old_token.unwrap();
        assert_eq!(left.version, None);
        assert_eq!(left.commands, TokenCommands::for_device(None));
    }

    #[test]
    fn from_disconnected_has_no_old_token_to_delete() {
        let setup = Setup::connected();
        setup.bridge.disconnect(true).unwrap();
        let again = setup.remote.api.devices.add("again").unwrap();

        let connected = setup.bridge.connect(URL, FINGERPRINT, &again).unwrap();

        assert_eq!(connected.old_token, None);
        assert_eq!(deletions(&setup), 0);
    }
}

/// UI-B006.
mod disconnecting {
    use super::*;

    /// A bridge whose server answers with what `transport` is scripted to.
    fn scripted() -> (Arc<MemFs>, ScriptedTransport, Bridge) {
        let setup = Setup::connected();
        let remote = ScriptedRemote::default();
        let transport = remote.0.clone();
        let bridge = bridge(setup.fs.clone(), Arc::new(remote));
        (setup.fs, transport, bridge)
    }

    #[test]
    fn deletes_the_token_on_the_server_and_then_here() {
        let setup = Setup::connected();
        let token = setup.remote.api.token.clone();
        let phone = setup.remote.api.devices.add("phone").unwrap();
        setup.bridge.learn();

        setup.bridge.disconnect(false).unwrap();

        assert!(!accepts(&setup.remote.api, &token));
        assert!(accepts(&setup.remote.api, &phone));
        assert_eq!(setup.fs.text(token_file()), None);
        assert_eq!(setup.fs.text(identity_file()), None);
        let state = setup.bridge.state().unwrap();
        assert_eq!(state.server, None);
        assert_eq!(state.saved_url.as_deref(), Some(URL));
        let after = setup.bridge.call("GET", "/about", None).unwrap_err();
        assert_eq!(after.kind, "not_connected");
        let after = setup.bridge.events(std::time::Duration::ZERO);
        assert_eq!(after.err().unwrap().kind, "not_connected");
    }

    #[test]
    fn a_token_the_server_does_not_accept_is_already_deleted() {
        let setup = Setup::connected();
        setup.remote.api.devices.revoke("test").unwrap();

        setup.bridge.disconnect(false).unwrap();

        assert_eq!(setup.fs.text(token_file()), None);
    }

    #[test]
    fn any_other_failure_changes_nothing() {
        let failures = [
            (
                Err("Cannot reach the server at https://server.test:24443: cannot connect"),
                "unreachable",
            ),
            (
                Ok(Answer::json(
                    500,
                    r#"{"error": {"code": "internal", "message": "The server could not handle the request"}}"#,
                )),
                "api",
            ),
            (
                Ok(Answer::versions(404, "{}", "0.38.0", "1")),
                "unreachable",
            ),
            (
                Ok(Answer::versions(401, "{}", "0.38.0", "1")),
                "unreachable",
            ),
            (Ok(Answer::bare(401, "")), "unreachable"),
        ];
        for (answer, kind) in failures {
            let (fs, transport, bridge) = scripted();
            let token = fs.text(token_file());
            match answer {
                Ok(answer) => transport.answer(answer),
                Err(message) => transport.fail(message),
            };

            let error = bridge.disconnect(false).unwrap_err();

            assert_eq!(error.kind, kind, "{}", error.message);
            assert_eq!(fs.text(token_file()), token);
            assert!(bridge.state().unwrap().server.is_some());
        }
    }

    #[test]
    fn a_server_that_cannot_be_reached_says_why() {
        let setup = Setup::connected();
        setup.fs.put(
            config_file(),
            &format!(
                "[client]\nurl = \"https://gone.test:24443\"\nfingerprint = \"{OTHER_FINGERPRINT}\"\n"
            ),
        );

        let error = setup.bridge.disconnect(false).unwrap_err();

        assert_eq!(
            error.message,
            "Cannot reach the server at https://gone.test:24443: cannot connect"
        );
        assert!(setup.fs.text(token_file()).is_some());
    }

    #[test]
    fn forced_it_forgets_the_token_here_and_tells_the_server_nothing() {
        let setup = Setup::connected();
        let token = setup.remote.api.token.clone();

        setup.bridge.disconnect(true).unwrap();

        assert_eq!(setup.fs.text(token_file()), None);
        assert_eq!(setup.bridge.state().unwrap().server, None);
        assert!(setup.remote.sent().is_empty());
        assert!(accepts(&setup.remote.api, &token));
    }

    #[test]
    fn a_token_that_cannot_be_deleted_here_is_reported() {
        let setup = Setup::connected();
        setup
            .fs
            .fail_removes_with(std::io::ErrorKind::PermissionDenied);

        let error = setup.bridge.disconnect(false).unwrap_err();

        assert_eq!(error.kind, "config");
        assert!(
            error.message.starts_with("Cannot delete "),
            "{}",
            error.message
        );
        assert!(setup.fs.text(token_file()).is_some());
    }

    #[test]
    fn with_no_token_there_is_nothing_to_do() {
        let setup = Setup::new();

        setup.bridge.disconnect(false).unwrap();

        assert!(setup.remote.sent().is_empty());
    }

    #[test]
    fn deletes_the_saved_token_not_the_one_the_app_started_with() {
        let setup = Setup::connected();
        setup.bridge.call("GET", "/about", None).unwrap();
        let replaced = setup.remote.api.devices.add("replaced").unwrap();
        setup.fs.put(token_file(), &format!("{replaced}\n"));

        setup.bridge.disconnect(false).unwrap();

        assert!(!accepts(&setup.remote.api, &replaced));
        assert!(accepts(&setup.remote.api, &setup.remote.api.token));
    }

    #[test]
    fn the_page_cannot_delete_a_token_by_calling_the_api() {
        assert!(!allowed(Method::Delete, "/devices/self"));
    }
}

/// UI-B007.
mod a_token_replaced_from_outside {
    use super::*;

    #[test]
    fn the_call_is_made_again_with_the_saved_one() {
        let setup = Setup::connected();
        setup.bridge.call("GET", "/about", None).unwrap();
        // What `goldman connect` does while the app runs.
        let new = setup.remote.api.devices.add("new").unwrap();
        setup.fs.put(token_file(), &format!("{new}\n"));
        setup.remote.api.devices.revoke("test").unwrap();

        let answer = setup.bridge.call("GET", "/about", None).unwrap();

        assert_eq!(answer.data["device"], json!("new"));
    }

    #[test]
    fn a_refused_token_that_is_still_the_saved_one_is_not_retried() {
        let setup = Setup::connected();
        setup.remote.api.devices.revoke("test").unwrap();

        let error = setup.bridge.call("GET", "/about", None).unwrap_err();

        assert_eq!(error.status, Some(401));
        assert_eq!(setup.remote.sent().len(), 1);
    }
}

mod calling_the_api {
    use super::*;

    #[test]
    fn answers_with_the_json_and_sends_the_token() {
        let setup = Setup::connected();
        let answer = setup.bridge.call("GET", "/about", None).unwrap();
        assert_eq!(answer.data["api_version"], json!(2));
        assert_eq!(answer.notice, None);
        let sent = setup.remote.sent();
        assert_eq!(
            (
                sent[0].method,
                sent[0].path.as_str(),
                sent[0].token.as_str()
            ),
            (Method::Get, "/about", setup.remote.api.token.as_str())
        );
    }

    #[test]
    fn sends_a_body_with_a_write() {
        let setup = Setup::connected();
        setup
            .bridge
            .call("POST", "/sync", Some(&json!({"refresh": false})))
            .ok();
        let sent = setup.remote.sent();
        let (kind, body) = sent[0].body.clone().unwrap();
        assert_eq!(
            (sent[0].method, kind.as_str(), body),
            (
                Method::Post,
                "application/json",
                br#"{"refresh":false}"#.to_vec()
            )
        );
    }

    /// UI-B001.
    #[test]
    fn makes_only_the_calls_the_ui_needs() {
        let setup = Setup::connected();
        for (method, path) in [
            ("POST", "/db/query"),
            ("GET", "/db/download"),
            ("POST", "/link/token"),
            ("POST", "/link/exchange"),
            ("POST", "/link/update-done"),
            ("POST", "/link/items/item-1/reset-login"),
            ("POST", "/link/import"),
            ("DELETE", "/budgets"),
            ("PATCH", "/about"),
        ] {
            let error = setup.bridge.call(method, path, None).unwrap_err();
            assert_eq!(error.kind, "refused", "{method} {path}");
        }
        assert!(setup.remote.sent().is_empty());
    }

    #[test]
    fn says_what_the_server_refused() {
        let setup = Setup::connected();
        let budget = json!({"category": "Nope", "kind": "month", "cap": "10"});
        let error = setup
            .bridge
            .call("PUT", "/budgets", Some(&budget))
            .unwrap_err();
        assert_eq!(
            (error.kind, error.status, error.code.as_deref()),
            ("api", Some(422), Some("invalid"))
        );
    }

    #[test]
    fn needs_a_connection() {
        let error = Setup::new().bridge.call("GET", "/about", None).unwrap_err();
        assert_eq!(
            error,
            UiError {
                kind: "not_connected",
                message: "This app is not connected to a goldman server.".to_owned(),
                status: None,
                code: None,
            }
        );
    }

    #[test]
    fn follows_a_new_connection() {
        let setup = Setup::connected();
        setup.bridge.call("GET", "/about", None).unwrap();
        // A token that no longer works, then a connect that saves a good one.
        let token = setup.remote.api.token.clone();
        setup.fs.put(token_file(), "stale\n");
        setup.bridge.connect(URL, FINGERPRINT, &token).unwrap();
        setup.bridge.call("GET", "/about", None).unwrap();
        // The replaced token is sent once more, to be deleted.
        for s in setup.remote.sent() {
            let expected = if s.method == Method::Delete {
                "stale"
            } else {
                &token
            };
            assert_eq!(s.token, expected, "{}", s.path);
        }
    }
}

/// UI-B001.
mod the_allow_list {
    use super::*;

    #[test]
    fn matches_ids_and_ignores_the_query() {
        assert!(allowed(Method::Get, "/budgets/plan?date=2026-12-01"));
        assert!(allowed(Method::Get, "/period?kind=week&date=2026-12-01"));
        assert!(allowed(
            Method::Get,
            "/analytics?kind=quarter&date=2026-12-01"
        ));
        assert!(allowed(Method::Get, "/alerts"));
        assert!(allowed(Method::Put, "/transactions/abc123/category"));
        assert!(allowed(Method::Put, "/transactions/category"));
        assert!(allowed(Method::Post, "/transactions/category/undo"));
        assert!(!allowed(Method::Put, "/transactions/category/undo"));
        assert!(allowed(Method::Delete, "/transactions/abc123/link"));
        assert!(!allowed(Method::Get, "/transactions//linked"));
        assert!(!allowed(Method::Get, "/transactions/../linked"));
        assert!(!allowed(Method::Get, "/transactions/%2e%2e/linked"));
        assert!(!allowed(Method::Get, "/transactions/a/b/linked"));
        assert!(!allowed(Method::Post, "/budgets"));
        assert!(allowed(Method::Get, "/paydays"));
        assert!(allowed(Method::Put, "/paydays"));
        for read in [
            "/server",
            "/clients",
            "/logs?level=DEBUG",
            "/config",
            "/doctor",
        ] {
            assert!(allowed(Method::Get, read), "{read}");
        }
    }

    #[test]
    fn manages_categories_and_the_starting_set_but_ends_no_budget() {
        assert!(allowed(Method::Get, "/budgets/current"));
        assert!(allowed(Method::Post, "/categories"));
        for action in ["rename", "archive", "restore"] {
            assert!(allowed(Method::Post, &format!("/categories/{action}")));
        }
        assert!(allowed(Method::Post, "/transaction-categories"));
        for action in ["assign", "describe", "rename", "archive", "restore"] {
            let path = format!("/transaction-categories/{action}");
            assert!(allowed(Method::Post, &path));
        }
        assert!(allowed(Method::Post, "/categories/init"));
        assert!(!allowed(Method::Get, "/categories/init"));
        assert!(!allowed(Method::Post, "/budgets/end"));
    }

    #[test]
    fn can_recategorize_and_preview_it() {
        assert!(allowed(Method::Post, "/classify"));
        assert!(allowed(Method::Post, "/classify/preview"));
        assert!(allowed(Method::Get, "/classify/progress"));
        assert!(allowed(Method::Post, "/classify/selected"));
        assert!(allowed(Method::Post, "/classify/selected/preview"));
        assert!(!allowed(Method::Get, "/classify"));
    }

    #[test]
    fn manages_rules_but_does_not_seed_them() {
        assert!(allowed(Method::Get, "/rules?include_disabled=true"));
        assert!(allowed(Method::Post, "/rules"));
        assert!(allowed(Method::Put, "/rules/12"));
        assert!(allowed(Method::Delete, "/rules/12"));
        for action in ["enable", "disable", "apply"] {
            assert!(allowed(Method::Post, &format!("/rules/12/{action}")));
        }
        assert!(allowed(Method::Post, "/rules/preview"));
        assert!(allowed(Method::Post, "/rules/test"));
        assert!(!allowed(Method::Get, "/rules/test?text=Cafe"));
        assert!(!allowed(Method::Post, "/rules/init"));
        assert!(!allowed(Method::Post, "/rules/12"));
        assert!(!allowed(Method::Get, "/rules/12"));
    }

    /// UI-B002.
    #[test]
    fn lists_and_removes_banks_but_links_only_through_the_link_flow() {
        assert!(allowed(Method::Get, "/link/items"));
        assert!(allowed(Method::Get, "/link/status"));
        assert!(allowed(Method::Delete, "/link/items/item-1"));
        assert!(!allowed(Method::Post, "/link/token"));
        assert!(!allowed(Method::Post, "/link/duplicates"));
        assert!(!allowed(Method::Post, "/link/exchange"));
        assert!(!allowed(Method::Post, "/link/update-done"));
    }
}

mod settings {
    use super::*;

    #[test]
    fn the_theme_is_saved_in_client() {
        let setup = Setup::connected();
        setup.bridge.set_theme("day").unwrap();
        assert!(
            setup
                .fs
                .text(config_file())
                .unwrap()
                .starts_with("[client]\ntheme = \"day\"\nurl = ")
        );
        assert_eq!(setup.bridge.state().unwrap().theme, "day");
        assert_eq!(setup.bridge.set_theme("sepia").unwrap_err().kind, "invalid");
    }

    #[test]
    fn every_theme_word_is_saved_and_the_old_words_still_are() {
        let setup = Setup::connected();
        for (word, saved) in [
            ("system", "system"),
            ("day", "day"),
            ("dusk", "dusk"),
            ("night", "night"),
            ("auto", "auto"),
            ("light", "day"),
            ("dark", "night"),
        ] {
            setup.bridge.set_theme(word).unwrap();
            let text = setup.fs.text(config_file()).unwrap();
            assert!(
                text.contains(&format!("theme = \"{saved}\"")),
                "{word}: {text}"
            );
            assert_eq!(setup.bridge.state().unwrap().theme, saved);
        }
    }

    #[test]
    fn the_auto_hours_are_saved_and_handed_to_the_page() {
        let setup = Setup::connected();
        assert_eq!(setup.bridge.state().unwrap().auto_hours.dusk, "18:00");

        setup.bridge.set_theme("auto").unwrap();
        setup
            .bridge
            .set_auto_hours("06:30", "19:15", "22:45")
            .unwrap();

        let text = setup.fs.text(config_file()).unwrap();
        assert!(text.contains("theme = \"auto\""), "{text}");
        assert!(text.contains("auto_night_from = \"22:45\""), "{text}");
        let hours = setup.bridge.state().unwrap().auto_hours;
        assert_eq!(
            (hours.day.as_str(), hours.dusk.as_str()),
            ("06:30", "19:15")
        );
    }

    #[test]
    fn bad_auto_hours_are_refused_and_the_saved_ones_stay() {
        let setup = Setup::connected();
        setup
            .bridge
            .set_auto_hours("06:30", "19:15", "22:45")
            .unwrap();
        let before = setup.fs.text(config_file()).unwrap();

        for (day, dusk, night) in [
            ("7am", "18:00", "21:00"),
            ("25:00", "26:00", "27:00"),
            ("07:00", "07:00", "21:00"),
            ("08:00", "07:00", "21:00"),
        ] {
            let err = setup.bridge.set_auto_hours(day, dusk, night).unwrap_err();
            assert_eq!(err.kind, "invalid", "{day} {dusk} {night}");
        }

        assert_eq!(setup.fs.text(config_file()).unwrap(), before);
    }

    #[test]
    fn keybindings_start_at_the_defaults() {
        let bindings = Setup::new().bridge.keybindings().unwrap();
        assert!(bindings.commands.iter().all(|c| !c.customized));
        assert!(bindings.conflicts.is_empty() && bindings.warnings.is_empty());
    }

    #[test]
    fn a_new_binding_is_saved_and_reset_removes_it() {
        let setup = Setup::new();
        let bindings = setup
            .bridge
            .bind("app.quit", &["Ctrl+K".to_owned()])
            .unwrap();
        assert_eq!(bindings.conflicts.len(), 1);
        assert_eq!(
            setup.fs.text(keys_file()).unwrap().lines().last(),
            Some("\"app.quit\" = \"Ctrl+K\"")
        );
        let bindings = setup.bridge.reset_keys(Some("app.quit")).unwrap();
        assert!(bindings.conflicts.is_empty());
        assert!(!setup.fs.text(keys_file()).unwrap().contains("app.quit"));
    }

    /// UI-B004.
    #[test]
    fn a_bad_binding_is_refused_and_nothing_is_written() {
        let setup = Setup::new();
        let error = setup
            .bridge
            .bind("app.quit", &["Hyper+Q".to_owned()])
            .unwrap_err();
        assert_eq!(error.kind, "invalid");
        assert_eq!(setup.fs.text(keys_file()), None);
    }

    #[test]
    fn what_the_file_gets_wrong_is_reported() {
        let setup = Setup::new();
        setup.fs.put(keys_file(), "\"no.such\" = \"X\"\n");
        assert_eq!(
            setup.bridge.keybindings().unwrap().warnings,
            ["keybindings.toml: no command is called 'no.such'"]
        );
    }
}

/// UI-B008.
mod documents {
    use super::*;

    #[test]
    fn are_the_repositorys_license_and_changelog() {
        let built_in = documents();

        assert_eq!(built_in.license, include_str!("../../../../../LICENSE"));
        assert_eq!(
            built_in.changelog,
            include_str!("../../../../../CHANGELOG.md")
        );
    }
}
