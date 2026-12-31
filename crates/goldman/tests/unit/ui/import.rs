//! Importing Amazon orders through the bridge: reading the export, choosing from it, and
//! sending only the choice, over the real router and files in memory.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use goldman::client::{Remote, Request, Response, Transport};
use goldman::domain::orders::OrderKind::{self, Digital, Orders, Returns};
use goldman::mdns::Found;
use goldman::storage::{Database, Tx};
use goldman::system::Fs;
use goldman::ui::bridge::{Bridge, UiError};
use jiff::civil::date;
use serde_json::{Value, json};

use crate::fakes::MemFs;
use crate::fakes::amazon::{export_bytes, order, refund};
use crate::fakes::remote::{Answer, ScriptedRemote, ScriptedTransport};
use crate::support::{day, seed_account, txn};

use super::bridge::{Setup, bridge};

const ALL: [OrderKind; 3] = [Orders, Digital, Returns];

/// A $10.00 order shipped Nov 11, a $2.50 one shipped Nov 15, and a return on Nov 20.
fn zip() -> Vec<u8> {
    export_bytes(
        &[
            order(&[]),
            order(&[
                ("Order ID", "222-0000002-0000002"),
                ("Ship Date", "2026-11-15T09:00:00Z"),
                ("Total Amount", "2.50"),
            ]),
            order(&[("Order Status", "Cancelled")]),
        ],
        &[refund(&[])],
    )
}

fn names(setup: &Setup) -> Vec<String> {
    let (_, rows) = setup.remote.api.get("/transactions");
    let mut names: Vec<String> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["transaction"]["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

fn refused(result: Result<goldman::ui::bridge::Answer, UiError>) -> String {
    result.unwrap_err().message
}

/// A connected bridge whose server answers as scripted.
fn scripted() -> (ScriptedTransport, Bridge) {
    let setup = Setup::connected();
    let remote = ScriptedRemote::default();
    let transport = remote.0.clone();
    (transport, bridge(setup.fs.clone(), Arc::new(remote)))
}

const DRY_RUN: &str = r#"{"since": "2026-03-09"}"#;

/// A scripted server during whose next import, the one that writes, the user picks
/// another file.
#[derive(Clone, Default)]
struct Meanwhile {
    server: ScriptedTransport,
    /// Taken by that import, so that it happens once.
    bridge: Arc<Mutex<Option<Arc<Bridge>>>>,
}

impl Transport for Meanwhile {
    fn send(&self, request: Request) -> goldman::Result<Response> {
        let importing = request.path.ends_with("?all=true");
        let answer = self.server.send(request);
        if importing {
            let waiting = self.bridge.lock().unwrap().take();
            if let Some(bridge) = waiting {
                bridge.amazon_read("other.zip", zip()).unwrap();
            }
        }
        answer
    }
}

impl Remote for Meanwhile {
    fn transport(&self, _url: &str, _pin: &str) -> goldman::Result<Box<dyn Transport>> {
        Ok(Box::new(self.clone()))
    }

    fn probe(&self, url: &str) -> goldman::Result<String> {
        ScriptedRemote::default().probe(url)
    }

    fn browse(&self) -> goldman::Result<Vec<Found>> {
        Ok(Vec::new())
    }
}

mod reading {
    use super::*;

    #[test]
    fn answers_what_the_export_holds_and_imports_nothing() {
        let setup = Setup::connected();

        let read = setup.bridge.amazon_read("Your Orders.zip", zip()).unwrap();

        assert_eq!(
            read.data,
            json!({
                "name": "Your Orders.zip",
                "rows": [
                    {"kind": "orders", "date": "2026-11-11", "cents": 1000},
                    {"kind": "orders", "date": "2026-11-15", "cents": 250},
                    {"kind": "returns", "date": "2026-11-20", "cents": 1000},
                ],
                "skipped": 1,
                "since": null,
            })
        );
        assert!(names(&setup).is_empty());
    }

    #[test]
    fn the_start_date_is_the_oldest_transaction_from_anywhere_else() {
        let setup = Setup::connected();
        let mut tx = setup.remote.api.db.begin().unwrap();
        seed_account(&mut tx);
        tx.upsert_transaction(&txn("a", "1", day(2026, 3, 9)))
            .unwrap();
        tx.commit().unwrap();

        let read = setup.bridge.amazon_read("o.ZIP", zip()).unwrap();

        assert_eq!(read.data["since"], json!("2026-03-09"));
    }

    #[test]
    fn what_is_not_a_readable_amazon_zip_is_refused() {
        let setup = Setup::connected();

        let not_zip = refused(setup.bridge.amazon_read("orders.csv", zip()));
        let unreadable = refused(setup.bridge.amazon_read("o.zip", b"text".to_vec()));
        let other = refused(
            setup
                .bridge
                .amazon_read("o.zip", crate::fakes::amazon::zip_bytes(&[("a.txt", "")])),
        );

        assert_eq!(not_zip, "orders.csv is not a .zip file.");
        assert!(
            unreadable.starts_with("o.zip is not a readable zip file: "),
            "{unreadable}"
        );
        assert!(other.starts_with("The export has no "), "{other}");
        assert!(setup.remote.sent().is_empty());
    }

    #[test]
    fn a_server_that_refuses_an_import_of_nothing_needs_updating() {
        let (transport, bridge) = scripted();
        transport.answer(Answer::json(
            422,
            r#"{"error": {"code": "invalid", "message": "The upload is not a readable zip file"}}"#,
        ));

        let message = refused(bridge.amazon_read("o.zip", zip()));

        assert_eq!(
            message,
            "The server can't take Amazon orders from this app. Update goldman on the server."
        );
        assert_eq!(
            refused(bridge.amazon_import(&ALL, date(2026, 1, 1), date(2026, 12, 31))),
            "Choose the file again."
        );
    }
}

/// Files in memory, the next read of which is slow enough for the user to choose another.
struct SlowFs {
    files: Arc<MemFs>,
    /// Taken by that read, so that it happens once.
    bridge: Mutex<Option<Arc<Bridge>>>,
}

impl Fs for SlowFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let bytes = self.files.read(path);
        if path.ends_with("slow.zip") {
            let waiting = self.bridge.lock().unwrap().take();
            if let Some(bridge) = waiting {
                let chosen = export_bytes(&[order(&[])], &[]);
                bridge.amazon_read("chosen.zip", chosen).unwrap();
            }
        }
        bytes
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.files.read_to_string(path)
    }

    fn create_private_dir(&self, dir: &Path) -> io::Result<()> {
        self.files.create_private_dir(dir)
    }

    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.files.write_private(path, bytes)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.files.remove(path)
    }
}

mod dropping {
    use super::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from("/drop").join(name)
    }

    #[test]
    fn reads_the_file_dropped_on_the_window_once() {
        let setup = Setup::connected();
        setup.fs.put_bytes(path("Your Orders.zip"), &zip());

        let told = setup.bridge.amazon_dropped(&[path("Your Orders.zip")]);
        let read = setup.bridge.amazon_read_dropped().unwrap();

        assert_eq!(told, ["Your Orders.zip"]);
        assert_eq!(read.data["name"], "Your Orders.zip");
        assert_eq!(read.data["skipped"], 1);
        assert_eq!(
            refused(setup.bridge.amazon_read_dropped()),
            "Drop one file."
        );
    }

    #[test]
    fn a_slow_read_leaves_a_file_chosen_since_in_place() {
        let setup = Setup::connected();
        setup.fs.put_bytes(path("slow.zip"), &zip());
        let fs = Arc::new(SlowFs {
            files: setup.fs.clone(),
            bridge: Mutex::default(),
        });
        let bridge = Arc::new(bridge(fs.clone(), setup.remote.clone()));
        *fs.bridge.lock().unwrap() = Some(bridge.clone());

        bridge.amazon_dropped(&[path("slow.zip")]);
        bridge.amazon_read_dropped().unwrap();
        let done = bridge
            .amazon_import(&ALL, date(2026, 1, 1), date(2026, 12, 31))
            .unwrap();

        // The chosen file's one order, not the dropped one's two and a return.
        assert_eq!(done.data["applied"]["lines"]["added"], 1);
        assert_eq!(done.data["applied"]["refunds"]["added"], 0);
    }

    #[test]
    fn takes_one_zip_and_reads_nothing_else() {
        let setup = Setup::connected();
        let drop = |paths: &[PathBuf]| {
            setup.bridge.amazon_dropped(paths);
            refused(setup.bridge.amazon_read_dropped())
        };

        // Neither exists: a file that is refused by its name is never opened.
        assert_eq!(drop(&[path("a.zip"), path("b.zip")]), "Drop one file.");
        assert_eq!(drop(&[path("notes.txt")]), "notes.txt is not a .zip file.");
        assert!(drop(&[path("gone.zip")]).starts_with("Cannot read "));
        assert!(setup.remote.sent().is_empty());
    }
}

mod importing {
    use super::*;

    #[test]
    fn sends_only_what_was_chosen_and_then_lets_the_export_go() {
        let setup = Setup::connected();
        setup.bridge.amazon_read("o.zip", zip()).unwrap();

        // The second order only, and the return, whose order is left out.
        let done = setup
            .bridge
            .amazon_import(&[Orders, Returns], date(2026, 11, 12), date(2026, 11, 20))
            .unwrap();

        assert_eq!(done.data["applied"]["lines"]["added"], 1);
        assert_eq!(done.data["applied"]["refunds"]["added"], 1);
        assert_eq!(names(&setup), ["Refund: Test Widget", "Test Widget"]);
        let sent: Value =
            serde_json::from_slice(&setup.remote.sent().last().unwrap().body.as_ref().unwrap().1)
                .unwrap();
        assert_eq!(sent["lines"].as_array().unwrap().len(), 1);
        assert_eq!(sent["lines"][0]["order_id"], "222-0000002-0000002");
        assert_eq!(
            refused(
                setup
                    .bridge
                    .amazon_import(&ALL, date(2026, 1, 1), date(2026, 12, 31))
            ),
            "Choose the file again."
        );
    }

    #[test]
    fn keeps_the_export_for_another_try_when_no_answer_comes() {
        let (transport, bridge) = scripted();
        transport
            .answer(Answer::json(200, DRY_RUN))
            .fail("Cannot reach the server")
            .answer(Answer::json(200, "{}"));
        bridge.amazon_read("o.zip", zip()).unwrap();
        let import = || bridge.amazon_import(&ALL, date(2026, 1, 1), date(2026, 12, 31));

        let lost = import().unwrap_err();
        let again = import();

        assert_eq!(lost.kind, "unreachable");
        assert!(again.is_ok());
        let sent = transport.sent();
        assert_eq!(sent[1].body, sent[2].body);
        assert_eq!(sent[2].path, "/import/amazon?all=true");
    }

    #[test]
    fn nothing_selected_sends_nothing() {
        let (transport, bridge) = scripted();
        transport.answer(Answer::json(200, DRY_RUN));
        bridge.amazon_read("o.zip", zip()).unwrap();

        let none = refused(bridge.amazon_import(&[], date(2026, 1, 1), date(2026, 12, 31)));
        let empty = refused(bridge.amazon_import(&ALL, date(2027, 1, 1), date(2027, 1, 2)));

        assert_eq!(
            (none.as_str(), empty.as_str()),
            ("Nothing is selected.", "Nothing is selected.")
        );
        assert_eq!(transport.sent().len(), 1);
    }

    #[test]
    fn a_late_answer_leaves_a_file_read_since_in_place() {
        let remote = Meanwhile::default();
        remote
            .server
            .answer(Answer::json(200, DRY_RUN))
            .answer(Answer::json(200, "{}"))
            .answer(Answer::json(200, DRY_RUN))
            .answer(Answer::json(200, "{}"));
        let bridge = Arc::new(bridge(Setup::connected().fs, Arc::new(remote.clone())));
        *remote.bridge.lock().unwrap() = Some(bridge.clone());
        bridge.amazon_read("o.zip", zip()).unwrap();
        let import = || bridge.amazon_import(&ALL, date(2026, 1, 1), date(2026, 12, 31));

        import().unwrap();
        let next = import();

        assert!(next.is_ok(), "{next:?}");
    }

    #[test]
    fn a_discarded_or_disconnected_export_is_gone() {
        let setup = Setup::connected();
        let import = || {
            refused(
                setup
                    .bridge
                    .amazon_import(&ALL, date(2026, 1, 1), date(2026, 12, 31)),
            )
        };

        setup.bridge.amazon_read("o.zip", zip()).unwrap();
        setup.bridge.amazon_discard();
        assert_eq!(import(), "Choose the file again.");

        setup.bridge.amazon_read("o.zip", zip()).unwrap();
        setup.bridge.disconnect(false).unwrap();
        assert_eq!(import(), "Choose the file again.");
    }
}
