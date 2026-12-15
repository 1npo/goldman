//! `goldman db path`: the server's database, not one on this machine.

use super::Machine;

#[test]
fn path_prints_the_servers_database() {
    let run = Machine::connected().run(&["db", "path"]);

    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(run.stdout, "/data/goldman.db\n");
}
