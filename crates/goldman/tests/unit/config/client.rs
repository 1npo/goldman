//! The client's half of the configuration: writing `[client]` into an existing file,
//! and showing it.

use goldman::config::client::{render, set_server};
use goldman::config::{Config, Env};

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

    #[test]
    fn a_file_without_one_keeps_everything_and_gains_it_at_the_end() {
        let text = "# my settings\ntimezone = \"UTC\"\n\n[email]\nhost = \"mail\" # bridge\n";

        assert_eq!(
            set_server(text, URL, PIN).unwrap(),
            "# my settings\ntimezone = \"UTC\"\n\n[email]\nhost = \"mail\" # bridge\n\n\
             [client]\nurl = \"https://10.0.0.5:24443\"\nfingerprint = \"ab12\"\n"
        );
    }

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
                 theme = \"system\"\n# device token: *** ({})\n",
                config.file.display(),
                token.display()
            )
        );
    }

    #[test]
    fn unset_keys_and_a_missing_token_are_comments() {
        let config = config("[client]\ntheme = \"dark\"\n");

        let text = render(&config, false);

        assert!(text.contains("# url is unset\n# fingerprint is unset\ntheme = \"dark\"\n"));
        assert!(text.contains("# device token: missing ("), "{text}");
    }
}
