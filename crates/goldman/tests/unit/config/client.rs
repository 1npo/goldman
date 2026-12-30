//! The client's half of the configuration: writing `[client]` into an existing file,
//! and showing it.

use std::io::ErrorKind;
use std::path::PathBuf;

use goldman::config::client::{
    Identity, identity_path, load_identity, remove_token, render, save_identity, saved, set_server,
    token_path,
};
use goldman::config::{Config, Env};

use crate::fakes::MemFs;

const URL: &str = "https://10.0.0.5:24443";
const PIN: &str = "ab12";

mod set_server {
    use super::*;

    #[test]
    fn an_empty_file_gets_a_client_table() {
        assert_eq!(
            set_server("", URL, PIN).unwrap(),
            "[client]\nurl = \"https://10.0.0.5:24443\"\nfingerprint = \"ab12\"\n"
        );
    }

    /// CONFIG-B004.
    #[test]
    fn a_file_without_one_keeps_everything_and_gains_it_at_the_end() {
        let text = "# my settings\ntimezone = \"UTC\"\n\n[email]\nhost = \"mail\" # bridge\n";

        assert_eq!(
            set_server(text, URL, PIN).unwrap(),
            "# my settings\ntimezone = \"UTC\"\n\n[email]\nhost = \"mail\" # bridge\n\n\
             [client]\nurl = \"https://10.0.0.5:24443\"\nfingerprint = \"ab12\"\n"
        );
    }

    /// CONFIG-B004.
    #[test]
    fn an_existing_table_has_its_keys_replaced_and_keeps_the_rest() {
        let text = "[client] # this machine\ntheme = \"dark\"\nurl = \"https://old:1\"\n\
                    fingerprint = \"00\"\n\n[server]\nport = 1\n";

        assert_eq!(
            set_server(text, URL, PIN).unwrap(),
            "[client] # this machine\nurl = \"https://10.0.0.5:24443\"\nfingerprint = \"ab12\"\n\
             theme = \"dark\"\n\n[server]\nport = 1\n"
        );
    }

    #[test]
    fn a_client_table_written_as_dotted_keys_is_left_for_the_user() {
        let err = set_server("client.url = \"https://old:1\"\n", URL, PIN).unwrap_err();

        assert_eq!(
            err.to_string(),
            "Cannot update [client] in the config file; set url and fingerprint there by hand"
        );
    }

    #[test]
    fn the_result_loads_back_with_the_new_server() {
        let text = set_server("[client]\ntheme = \"light\"\n", URL, PIN).unwrap();

        let table: toml::Table = text.parse().unwrap();
        assert_eq!(table["client"]["url"].as_str(), Some(URL));
        assert_eq!(table["client"]["fingerprint"].as_str(), Some(PIN));
        assert_eq!(table["client"]["theme"].as_str(), Some("light"));
    }
}

mod show {
    use super::*;
    use crate::fakes::MemFs;
    use std::path::Path;

    fn config(text: &str) -> Config {
        let fs = MemFs::new();
        let file = if cfg!(windows) {
            r"C:\cfg\config.toml"
        } else {
            "/cfg/config.toml"
        };
        fs.put(file, text);
        Config::load_with(
            Some(Path::new(file)),
            &Env::from_pairs([("HOME", "/h")]),
            "UTC",
            &fs,
        )
        .unwrap()
    }

    #[test]
    fn shows_the_server_the_theme_and_whether_a_token_is_held() {
        let config = config("[client]\nurl = \"https://h:1\"\nfingerprint = \"ab\"\n");
        let token = config.file.with_file_name("client-token");

        assert_eq!(
            render(&config, true),
            format!(
                "\n# Client: {}\n[client]\nurl = \"https://h:1\"\nfingerprint = \"ab\"\n\
                 theme = \"system\"\nauto_day_from = \"07:00\"\nauto_dusk_from = \"18:00\"\n\
                 auto_night_from = \"21:00\"\n# device token: *** ({})\n",
                config.file.display(),
                token.display()
            )
        );
    }

    #[test]
    fn unset_keys_and_a_missing_token_are_comments() {
        let config = config("[client]\ntheme = \"dark\"\n");

        let text = render(&config, false);

        assert!(text.contains("# url is unset\n# fingerprint is unset\ntheme = \"night\"\n"));
        assert!(text.contains("# device token: missing ("), "{text}");
    }
}

mod themes {
    use goldman::config::client::{set_auto_hours, set_theme};
    use goldman::config::{AutoHours, Theme};

    #[test]
    fn an_old_theme_word_is_rewritten_as_the_new_one_when_saved() {
        let text = "[client]\ntheme = \"dark\"\nurl = \"https://h:1\"\n";

        assert_eq!(
            set_theme(text, Theme::Night).unwrap(),
            "[client]\ntheme = \"night\"\nurl = \"https://h:1\"\n"
        );
    }

    /// CONFIG-B004.
    #[test]
    fn saving_the_hours_leaves_the_theme_the_comments_and_other_keys_alone() {
        let text = "# mine\n[client] # here\ntheme = \"auto\"\nurl = \"https://h:1\"\n\n\
                    [server]\nport = 1\n";
        let hours = AutoHours::parse("06:30", "19:15", "22:45").unwrap();

        let saved = set_auto_hours(text, hours).unwrap();

        assert_eq!(
            saved,
            "# mine\n[client] # here\nauto_day_from = \"06:30\"\nauto_dusk_from = \"19:15\"\n\
             auto_night_from = \"22:45\"\ntheme = \"auto\"\nurl = \"https://h:1\"\n\n\
             [server]\nport = 1\n"
        );
    }

    #[test]
    fn saving_the_hours_twice_replaces_them() {
        let first = AutoHours::parse("06:30", "19:15", "22:45").unwrap();
        let second = AutoHours::default();

        let text = set_auto_hours(&set_auto_hours("", first).unwrap(), second).unwrap();

        assert_eq!(
            text,
            "[client]\nauto_day_from = \"07:00\"\nauto_dusk_from = \"18:00\"\n\
             auto_night_from = \"21:00\"\n"
        );
    }

    #[test]
    fn hours_that_are_malformed_or_out_of_order_are_refused() {
        for (day, dusk, night) in [
            ("7am", "18:00", "21:00"),
            ("07:00", "18:00", "25:00"),
            ("07:00", "18:60", "21:00"),
            ("7:00", "18:00", "21:00"),
            ("18:00", "18:00", "21:00"),
            ("07:00", "21:00", "18:00"),
            ("01:00", "00:30", "21:00"),
        ] {
            assert!(
                AutoHours::parse(day, dusk, night).is_err(),
                "{day} {dusk} {night}"
            );
        }
    }
}

/// The settings of a `config.toml` holding `text`, read from `fs`.
fn loaded(fs: &MemFs, text: &str) -> Config {
    let path = PathBuf::from(if cfg!(windows) {
        r"C:\m\config.toml"
    } else {
        "/m/config.toml"
    });
    fs.put(&path, text);
    let env = Env::from_pairs([("TZ", "UTC")]);
    Config::load_with(Some(&path), &env, "UTC", fs).unwrap()
}

fn connected(fs: &MemFs) -> Config {
    let config = loaded(
        fs,
        &format!("[client]\nurl = \"{URL}\"\nfingerprint = \"{PIN}\"\n"),
    );
    fs.put(token_path(&config), "token-one\n");
    config
}

fn identity() -> Identity {
    Identity {
        device: "portal".to_owned(),
        version: "0.39.0".to_owned(),
    }
}

mod save_identity {
    use super::*;

    #[test]
    fn what_was_said_about_a_token_is_read_back_for_it_only() {
        let fs = MemFs::new();
        let config = connected(&fs);

        save_identity(&fs, &config, "token-one", &identity()).unwrap();

        assert_eq!(load_identity(&fs, &config, "token-one"), Some(identity()));
        assert_eq!(load_identity(&fs, &config, "token-two"), None);
        let text = fs.text(identity_path(&config)).unwrap();
        assert!(!text.contains("token-one"), "{text}");
        assert_eq!(fs.mode(identity_path(&config)), Some(0o600));
    }

    #[test]
    fn the_same_again_writes_nothing() {
        let fs = MemFs::new();
        let config = connected(&fs);
        save_identity(&fs, &config, "token-one", &identity()).unwrap();
        fs.fail_writes_with(ErrorKind::PermissionDenied);

        save_identity(&fs, &config, "token-one", &identity()).unwrap();
    }

    #[test]
    fn a_damaged_file_says_nothing() {
        let fs = MemFs::new();
        let config = connected(&fs);
        fs.put(identity_path(&config), "not json");

        assert_eq!(load_identity(&fs, &config, "token-one"), None);
    }
}

mod remove_token {
    use super::*;

    #[test]
    fn deletes_the_token_and_what_was_said_about_it_and_keeps_the_server() {
        let fs = MemFs::new();
        let config = connected(&fs);
        save_identity(&fs, &config, "token-one", &identity()).unwrap();
        let settings = fs.text(&config.file);

        remove_token(&fs, &config).unwrap();

        assert_eq!(fs.text(token_path(&config)), None);
        assert_eq!(fs.text(identity_path(&config)), None);
        assert_eq!(fs.text(&config.file), settings);
    }

    #[test]
    fn no_token_to_delete_is_fine() {
        let fs = MemFs::new();
        let config = loaded(&fs, "");

        remove_token(&fs, &config).unwrap();
    }

    #[test]
    fn a_token_that_cannot_be_deleted_is_an_error() {
        let fs = MemFs::new();
        let config = connected(&fs);
        fs.fail_removes_with(ErrorKind::PermissionDenied);

        let error = remove_token(&fs, &config).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!(
                "Cannot delete {}: remove failed",
                token_path(&config).display()
            )
        );
        assert!(fs.text(token_path(&config)).is_some());
    }
}

mod saved {
    use super::*;

    #[test]
    fn a_connection_is_the_server_and_the_token_with_what_was_said_about_it() {
        let fs = MemFs::new();
        let config = connected(&fs);
        save_identity(&fs, &config, "token-one", &identity()).unwrap();

        let connection = saved(&fs, &config).unwrap();

        assert_eq!(
            (connection.url.as_str(), connection.fingerprint.as_str()),
            (URL, PIN)
        );
        assert_eq!(connection.token.unwrap(), "token-one");
        assert_eq!(connection.identity, Some(identity()));
    }

    #[test]
    fn without_a_server_or_a_token_there_is_none() {
        let fs = MemFs::new();
        let no_server = loaded(&fs, "");
        fs.put(token_path(&no_server), "token-one\n");
        assert!(saved(&fs, &no_server).is_none());

        let config = connected(&fs);
        fs.delete(token_path(&config));
        assert!(saved(&fs, &config).is_none());
    }

    #[test]
    fn a_token_that_cannot_be_read_is_part_of_it() {
        let fs = MemFs::new();
        let config = connected(&fs);
        fs.fail_reads_with(ErrorKind::PermissionDenied);

        let connection = saved(&fs, &config).unwrap();

        assert!(connection.token.is_err());
    }
}
