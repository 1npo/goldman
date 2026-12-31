//! Keybindings: how keys are written, the defaults, and `keybindings.toml`.

use goldman::ui::keys::{COMMANDS, Conflict, Keymap, parse_keys};

mod writing_keys {
    use super::*;

    #[test]
    fn modifiers_come_in_one_order_and_letters_in_capitals() {
        for (typed, written) in [
            ("ctrl+k", "Ctrl+K"),
            ("Shift+Ctrl+r", "Ctrl+Shift+R"),
            ("cmd+alt+x", "Alt+Meta+X"),
            ("Control+Option+Super+Shift+a", "Ctrl+Alt+Shift+Meta+A"),
            ("g b", "G B"),
            ("  g   b  ", "G B"),
        ] {
            assert_eq!(parse_keys(typed).as_deref(), Ok(written), "{typed}");
        }
    }

    #[test]
    fn named_keys_have_one_spelling() {
        for (typed, written) in [
            ("esc", "Escape"),
            ("Shift+up", "Shift+ArrowUp"),
            ("return", "Enter"),
            ("pgdn", "PageDown"),
            ("f5", "F5"),
            ("F12", "F12"),
            ("space", "Space"),
            ("del", "Delete"),
        ] {
            let got = parse_keys(&format!("Ctrl+{typed}"))
                .map(|k| k.trim_start_matches("Ctrl+").to_owned());
            assert_eq!(got.as_deref(), Ok(written), "{typed}");
        }
    }

    #[test]
    fn other_characters_carry_their_own_shift() {
        assert_eq!(parse_keys("?").as_deref(), Ok("?"));
        assert_eq!(parse_keys("Ctrl+,").as_deref(), Ok("Ctrl+,"));
        assert_eq!(parse_keys("Ctrl++").as_deref(), Ok("Ctrl++"));
        assert_eq!(parse_keys("+").as_deref(), Ok("+"));
        assert!(
            parse_keys("Shift+/")
                .unwrap_err()
                .contains("? rather than Shift+/")
        );
    }

    #[test]
    fn what_is_not_a_key_says_why() {
        for (typed, why) in [
            ("", "give one stroke"),
            ("a b c", "give one stroke"),
            ("Hyper+K", "unknown modifier 'Hyper'"),
            ("Ctrl+", "no key after the modifiers"),
            ("Ctrl+Control+K", "Ctrl given twice"),
            ("F13", "unknown key 'F13'"),
            ("Ctrl+Banana", "unknown key 'Banana'"),
        ] {
            let error = parse_keys(typed).unwrap_err();
            assert!(error.contains(why), "{typed}: {error}");
        }
    }

    #[test]
    fn escape_and_tab_cannot_start_a_binding() {
        for typed in ["Escape", "Tab", "Shift+Tab", "esc G"] {
            let error = parse_keys(typed).unwrap_err();
            assert!(error.contains("closing dialogs"), "{typed}: {error}");
        }
        assert_eq!(parse_keys("G Escape").as_deref(), Ok("G Escape"));
    }
}

mod the_defaults {
    use super::*;

    #[test]
    fn every_command_has_a_unique_id_and_valid_default_keys() {
        let mut ids: Vec<&str> = COMMANDS.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
        for command in COMMANDS {
            for keys in command.defaults {
                assert_eq!(parse_keys(keys).as_deref(), Ok(*keys), "{}", command.id);
            }
        }
    }

    #[test]
    fn nearly_every_command_has_keys() {
        let unbound: Vec<&str> = COMMANDS
            .iter()
            .filter(|c| c.defaults.is_empty())
            .map(|c| c.id)
            .collect();
        assert_eq!(unbound, ["classify.reclassify", "server.disconnect"]);
    }

    #[test]
    fn the_transactions_filter_and_columns_have_keys_of_their_own() {
        let map = Keymap::default();
        for (id, key) in [
            ("transactions.filter.open", "F"),
            ("transactions.filter.transaction-category", "T"),
            ("transactions.columns", "O"),
        ] {
            assert_eq!(map.keys(id), [key], "{id}");
        }
        let mut map = map;
        map.set("transactions.columns", &["f".to_owned()]).unwrap();
        assert_eq!(
            map.conflicts(),
            [Conflict {
                keys: "F".to_owned(),
                commands: ["transactions.filter.open", "transactions.columns"],
            }]
        );
    }

    #[test]
    fn changing_the_category_of_the_selected_rows_has_its_own_key_and_can_be_rebound() {
        let mut map = Keymap::default();
        assert_eq!(map.keys("transactions.bulk-category"), ["Shift+E"]);
        assert_eq!(map.keys("transactions.categorize"), ["E"]);
        assert_eq!(map.conflicts(), []);
        map.set("transactions.bulk-category", &["Ctrl+E".to_owned()])
            .unwrap();
        let (back, warnings) = Keymap::parse(&map.to_toml());
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(back.keys("transactions.bulk-category"), ["Ctrl+E"]);
    }

    #[test]
    fn importing_amazon_orders_has_a_key_that_can_be_rebound() {
        let mut map = Keymap::default();
        assert_eq!(map.keys("transactions.import"), ["I"]);

        map.set("transactions.import", &["Ctrl+I".to_owned()])
            .unwrap();

        assert_eq!(map.keys("transactions.import"), ["Ctrl+I"]);
        assert!(map.conflicts().is_empty());
    }

    #[test]
    fn the_next_and_previous_page_have_keys_that_can_be_rebound() {
        let mut map = Keymap::default();
        assert_eq!(map.keys("view.next"), ["Ctrl+PageDown"]);
        assert_eq!(map.keys("view.previous"), ["Ctrl+PageUp"]);
        assert_eq!(map.conflicts(), []);
        map.set("view.next", &["Ctrl+Alt+ArrowRight".to_owned()])
            .unwrap();
        let (back, warnings) = Keymap::parse(&map.to_toml());
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(back.keys("view.next"), ["Ctrl+Alt+ArrowRight"]);
        assert_eq!(back.keys("view.previous"), ["Ctrl+PageUp"]);
    }

    #[test]
    fn the_categories_view_and_the_balances_chart_have_keys() {
        let mut map = Keymap::default();
        for (id, keys) in [
            ("view.categories", &["G Y"][..]),
            ("categories.add", &["A"]),
            ("categories.rename", &["R"]),
            ("categories.describe", &["D"]),
            ("categories.assign", &["M"]),
            ("categories.archive", &["Delete"]),
            ("categories.show-archived", &["V"]),
            ("categories.show-transactions", &["T"]),
            ("balances.range", &["R"]),
            ("balances.zoom-in", &["+", "="]),
            ("balances.zoom-out", &["-"]),
            ("balances.zoom-reset", &["0"]),
        ] {
            assert_eq!(map.keys(id), keys, "{id}");
        }
        map.set("balances.zoom-reset", &["r".to_owned()]).unwrap();
        map.set("categories.rename", &["m".to_owned()]).unwrap();
        assert_eq!(
            map.conflicts(),
            [
                Conflict {
                    keys: "M".to_owned(),
                    commands: ["categories.rename", "categories.assign"],
                },
                Conflict {
                    keys: "R".to_owned(),
                    commands: ["balances.range", "balances.zoom-reset"],
                },
            ]
        );
    }

    #[test]
    fn the_rules_view_and_making_a_rule_have_keys_that_can_be_rebound() {
        let mut map = Keymap::default();
        for (id, keys) in [
            ("view.rules", &["G R"][..]),
            ("rules.search", &["/"]),
            ("rules.add", &["A"]),
            ("rules.edit", &["E"]),
            ("rules.toggle", &["D"]),
            ("rules.apply", &["R"]),
            ("rules.delete", &["Delete"]),
            ("rules.show-disabled", &["V"]),
            ("rules.show-seeds", &["P"]),
            ("transactions.make-rule", &["M"]),
        ] {
            assert_eq!(map.keys(id), keys, "{id}");
        }
        map.set("rules.apply", &["Shift+R".to_owned()]).unwrap();
        let (back, warnings) = Keymap::parse(&map.to_toml());
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(back.keys("rules.apply"), ["Shift+R"]);
        assert_eq!(back.conflicts(), []);
    }

    #[test]
    fn collide_nowhere() {
        assert_eq!(Keymap::default().conflicts(), Vec::new());
    }
}

mod the_file {
    use super::*;

    #[test]
    fn overrides_a_command_by_its_dotted_name_or_as_a_table() {
        let quoted = Keymap::parse("\"palette.open\" = \"ctrl+p\"\n");
        let dotted = Keymap::parse("palette.open = \"Ctrl+P\"\n");
        let table = Keymap::parse("[palette]\nopen = [\"Ctrl+P\"]\n");
        assert_eq!(quoted.0.keys("palette.open"), ["Ctrl+P"]);
        assert_eq!(quoted, dotted);
        assert_eq!(quoted, table);
        assert_eq!(quoted.1, Vec::<String>::new());
    }

    #[test]
    fn an_empty_list_unbinds_and_others_keep_their_defaults() {
        let (map, _) = Keymap::parse("\"app.quit\" = []\n");
        assert_eq!(map.keys("app.quit"), Vec::<String>::new());
        assert_eq!(map.keys("palette.open"), ["Ctrl+K"]);
    }

    #[test]
    fn what_cannot_be_used_is_reported_and_the_rest_is_kept() {
        let (map, warnings) = Keymap::parse(
            "\"palette.open\" = \"Ctrl+P\"\n\
             \"no.such\" = \"X\"\n\
             \"app.quit\" = \"Hyper+Q\"\n\
             \"app.refresh\" = 5\n",
        );
        assert_eq!(map.keys("palette.open"), ["Ctrl+P"]);
        assert_eq!(map.keys("app.quit"), ["Ctrl+Q"]);
        assert_eq!(
            warnings,
            [
                "keybindings.toml: no command is called 'no.such'",
                "keybindings.toml: 'app.quit': 'Hyper+Q' is not a key: unknown modifier 'Hyper'",
                "keybindings.toml: 'app.refresh' must be a key or a list of keys",
            ]
        );
    }

    #[test]
    fn that_is_not_toml_leaves_the_defaults() {
        let (map, warnings) = Keymap::parse("this is = not = toml");
        assert_eq!(map, Keymap::default());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("keybindings.toml is not valid TOML"));
    }

    #[test]
    fn is_written_back_with_only_the_overrides() {
        let mut map = Keymap::default();
        map.set("app.quit", &[]).unwrap();
        map.set("palette.open", &["ctrl+p".to_owned(), "F1".to_owned()])
            .unwrap();
        let text = map.to_toml();
        assert!(text.starts_with("# goldman's keybindings"));
        assert!(text.ends_with("\"palette.open\" = [\"Ctrl+P\", \"F1\"]\n\"app.quit\" = []\n"));
        assert_eq!(Keymap::parse(&text), (map, Vec::new()));
    }
}

mod changing_keys {
    use super::*;

    #[test]
    fn keys_equal_to_the_defaults_are_no_override() {
        let mut map = Keymap::default();
        map.set("palette.open", &["ctrl+k".to_owned()]).unwrap();
        assert_eq!(map, Keymap::default());
        assert!(!map.bindings(Vec::new()).commands[0].customized);
    }

    #[test]
    fn repeats_are_dropped_and_bad_keys_refused() {
        let mut map = Keymap::default();
        map.set("app.quit", &["Ctrl+W".to_owned(), "ctrl+w".to_owned()])
            .unwrap();
        assert_eq!(map.keys("app.quit"), ["Ctrl+W"]);
        assert!(map.set("app.quit", &["Hyper+W".to_owned()]).is_err());
        assert_eq!(
            map.set("no.such", &[]),
            Err("No command is called 'no.such'".to_owned())
        );
    }

    #[test]
    fn reset_restores_one_command_or_all() {
        let mut map = Keymap::default();
        map.set("app.quit", &[]).unwrap();
        map.set("app.refresh", &[]).unwrap();
        map.reset(Some("app.quit"));
        assert_eq!(map.keys("app.quit"), ["Ctrl+Q"]);
        assert_eq!(map.keys("app.refresh"), Vec::<String>::new());
        map.reset(None);
        assert_eq!(map, Keymap::default());
    }

    #[test]
    fn shared_keys_and_chord_prefixes_are_conflicts() {
        let mut map = Keymap::default();
        map.set("app.quit", &["Ctrl+K".to_owned()]).unwrap();
        map.set("app.refresh", &["G".to_owned()]).unwrap();
        assert_eq!(
            map.conflicts(),
            [
                Conflict {
                    keys: "Ctrl+K".to_owned(),
                    commands: ["palette.open", "app.quit"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.budgets", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.categories", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.rules", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.transactions", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.balances", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.analytics", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.alerts", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.institutions", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.system", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.connect", "app.refresh"],
                },
                Conflict {
                    keys: "G".to_owned(),
                    commands: ["view.about", "app.refresh"],
                },
            ]
        );
    }

    #[test]
    fn views_may_share_keys_but_a_global_command_may_not_take_one() {
        let mut map = Keymap::default();
        assert_eq!(
            map.keys("budgets.sort.reverse"),
            map.keys("transactions.sort.reverse")
        );
        assert_eq!(map.conflicts(), Vec::new());

        map.set("app.refresh", &["Shift+S".to_owned()]).unwrap();

        assert_eq!(
            map.conflicts(),
            [
                Conflict {
                    keys: "Shift+S".to_owned(),
                    commands: ["app.refresh", "budgets.sort.reverse"],
                },
                Conflict {
                    keys: "Shift+S".to_owned(),
                    commands: ["app.refresh", "transactions.sort.reverse"],
                },
                Conflict {
                    keys: "Shift+S".to_owned(),
                    commands: ["app.refresh", "analytics.sort.reverse"],
                },
                Conflict {
                    keys: "Shift+S".to_owned(),
                    commands: ["app.refresh", "balances.sort.reverse"],
                },
                Conflict {
                    keys: "Shift+S".to_owned(),
                    commands: ["app.refresh", "alerts.sort.reverse"],
                },
                Conflict {
                    keys: "Shift+S".to_owned(),
                    commands: ["app.refresh", "institutions.sort.reverse"],
                },
            ]
        );
    }

    #[test]
    fn the_ui_sees_every_command_with_its_keys_and_defaults() {
        let mut map = Keymap::default();
        map.set("app.quit", &["Ctrl+W".to_owned()]).unwrap();
        let bindings = map.bindings(vec!["a warning".to_owned()]);
        assert_eq!(bindings.commands.len(), COMMANDS.len());
        let quit = bindings
            .commands
            .iter()
            .find(|c| c.id == "app.quit")
            .unwrap();
        assert_eq!(
            (
                quit.keys.clone(),
                quit.defaults.clone(),
                quit.customized,
                quit.scope
            ),
            (
                vec!["Ctrl+W".to_owned()],
                vec!["Ctrl+Q".to_owned()],
                true,
                "global"
            )
        );
        assert_eq!(bindings.warnings, ["a warning"]);
    }
}
