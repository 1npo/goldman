//! `goldman db path`, `db shell`, and `db backup --download`: the server's database,
//! not one on this machine, unless this machine is the server.

use std::path::PathBuf;

use super::Machine;
use crate::fakes::api::SNAPSHOT;

#[test]
fn path_prints_the_servers_database() {
    let run = Machine::connected().run(&["db", "path"]);

    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(run.stdout, "/data/goldman.db\n");
}

mod shell {
    use super::*;

    /// A server machine: connected to itself, with its database (production, at
    /// `<root>/srv/goldman.db`) here.
    fn server_machine() -> (Machine, PathBuf) {
        let machine = Machine::connected();
        let database = Machine::root().join("srv").join("goldman.db");
        let config = machine.fs.text(Machine::config_file()).unwrap();
        machine.fs.put(
            Machine::config_file(),
            &format!(
                "database = '{}'\n[plaid]\nenvironment = 'production'\n{config}",
                database.display()
            ),
        );
        machine.host.add_file(&database);
        (machine, database)
    }

    #[test]
    fn on_the_server_machine_opens_sqlite3_after_migrating_both_databases() {
        let (machine, database) = server_machine();

        let run = machine.run(&["db", "shell"]);

        assert_eq!((run.code, run.stderr.as_str()), (0, ""), "{run:?}");
        assert_eq!(
            *machine.host.shells.lock().unwrap(),
            [(
                database.clone(),
                vec![
                    database.clone(),
                    database.with_file_name("goldman-sandbox.db")
                ]
            )]
        );
        assert!(machine.api().maintenance.queries.lock().unwrap().is_empty());
    }

    #[test]
    fn sqlite3s_failure_is_the_commands() {
        let (machine, _) = server_machine();
        *machine.host.shell_status.lock().unwrap() = 2;

        assert_eq!(machine.run(&["db", "shell"]).code, 1);
    }

    #[test]
    fn from_a_client_runs_each_statement_on_the_server_and_prints_a_table() {
        let machine = Machine::connected();

        let run = machine.run_with_input(&["db", "shell"], "select *\n  from category;\n");

        assert_eq!((run.code, run.stderr.as_str()), (0, ""), "{run:?}");
        assert_eq!(run.stdout, "id  name\n1   groceries\n22\n");
        assert_eq!(
            *machine.api().maintenance.queries.lock().unwrap(),
            ["select *\n  from category;"]
        );
        assert!(machine.host.shells.lock().unwrap().is_empty());
    }

    #[test]
    fn a_statement_left_open_at_the_end_still_runs() {
        let machine = Machine::connected();

        machine.run_with_input(&["db", "shell"], "\nselect 1");

        assert_eq!(
            *machine.api().maintenance.queries.lock().unwrap(),
            ["select 1"]
        );
    }

    #[test]
    fn a_refused_statement_is_reported_and_the_rest_still_run() {
        let machine = Machine::connected();

        let run = machine.run_with_input(&["db", "shell"], "select nonsense;\nselect 1;\n");

        assert_eq!(run.code, 1, "{run:?}");
        assert_eq!(run.stderr, "Error: near \"nonsense\": syntax error\n");
        assert_eq!(run.stdout, "id  name\n1   groceries\n22\n");
    }

    #[test]
    fn dot_commands_list_tables_and_schema_and_quit_stops() {
        let machine = Machine::connected();

        let run = machine.run_with_input(
            &["db", "shell"],
            ".tables\n.schema it's\n.quit\nselect 1;\n",
        );

        assert_eq!((run.code, run.stderr.as_str()), (0, ""), "{run:?}");
        assert_eq!(run.stdout, "1\n22\n1\n22\n");
        let queries = machine.api().maintenance.queries.lock().unwrap().clone();
        assert_eq!(queries.len(), 2);
        assert!(queries[0].contains("FROM sqlite_schema"));
        assert!(queries[1].contains("tbl_name = 'it''s'"), "{queries:?}");
    }

    #[test]
    fn an_unknown_dot_command_is_reported() {
        let run = Machine::connected().run_with_input(&["db", "shell"], ".dump\n");

        assert_eq!(run.code, 1);
        assert_eq!(
            run.stderr,
            "Error: unknown command .dump; .help lists them\n"
        );
    }

    #[test]
    fn on_a_terminal_it_explains_itself_and_prompts() {
        let mut machine = Machine::connected();
        machine.interactive = true;

        let run = machine.run_with_input(&["db", "shell"], "select\n1;\n");

        assert_eq!(
            run.stdout,
            "Read-only SQL, run by the server at https://server.test:24443. End each \
             statement with ;\nType .help for commands.\n\
             goldman>     ...> id  name\n1   groceries\n22\ngoldman> \n"
        );
    }

    #[test]
    fn without_a_connection_it_says_to_connect() {
        let run = Machine::new().run(&["db", "shell"]);

        assert_eq!(run.code, 1);
        assert!(run.stderr.contains("Run goldman connect."));
    }
}

mod download {
    use super::*;

    #[test]
    fn backup_download_copies_the_servers_database_here_privately() {
        let machine = Machine::connected();

        let run = machine.run(&["db", "backup", "--download", "/m/copy.db"]);

        assert_eq!((run.code, run.stderr.as_str()), (0, ""), "{run:?}");
        assert!(run.stdout.starts_with("Backed up /data/goldman.db to "));
        assert!(
            run.stdout
                .ends_with("Downloaded a copy of /data/goldman.db to /m/copy.db\n")
        );
        assert_eq!(machine.fs.bytes("/m/copy.db").unwrap(), SNAPSHOT);
        assert_eq!(machine.fs.mode("/m/copy.db"), Some(0o600));
    }

    #[test]
    fn an_existing_file_is_refused_before_backing_up() {
        let machine = Machine::connected();
        machine.host.add_file("/m/copy.db");

        let run = machine.run(&["db", "backup", "--download", "/m/copy.db"]);

        assert_eq!(
            (run.code, run.stderr.as_str()),
            (1, "error: /m/copy.db already exists; choose another file\n")
        );
        assert!(machine.api().maintenance.backups.lock().unwrap().is_empty());
    }
}
