//! The bridge: what the webview can ask of the Rust side, over the real router and
//! files in memory.

use std::path::PathBuf;
use std::sync::Arc;

use goldman::client::Method;
use goldman::config::Env;
use goldman::mdns::Found;
use goldman::ui::bridge::{Bridge, UiError, allowed};
use serde_json::json;

use crate::fakes::MemFs;
use crate::fakes::api::Api;
use crate::fakes::remote::{FINGERPRINT, RouterRemote, URL};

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
        let home = root().join("home");
        let mut env = Env::from_pairs([("TZ", "UTC")]);
        for name in ["HOME", "USERPROFILE"] {
            env.set(name, home.to_str().unwrap());
        }
        env.set("APPDATA", home.join("AppData").to_str().unwrap());
        let bridge = Bridge::new(
            Some(config_file()),
            env,
            "UTC".to_owned(),
            fs.clone(),
            remote.clone(),
        );
        Self { fs, remote, bridge }
    }

    fn connected() -> Self {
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
        assert_eq!(state.license, "MIT");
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
        assert_eq!(setup.bridge.state().unwrap().server, None);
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
        assert!(!about.device.is_empty());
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
        assert!(setup.remote.sent().iter().all(|s| s.token == token));
    }
}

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
