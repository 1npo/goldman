//! The token store's document format and locking, over an in-memory backend, lock table, and
//! filesystem. The pass backend and real gpg are tested in `tests/integration/tokens.rs`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use goldman::config::PlaidEnvironment;
use goldman::secrets::Secret;
use goldman::services::tokens::{
    ENTRY, Resume, TokenAccount, TokenBackend, TokenEntry, TokenStore,
};
use goldman::system::Locks;
use goldman::{Error, Result};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::fakes::{MemFs, MemLocks};

const TOKEN: &str = "access-sandbox-00000000-test";

fn fake_token(n: u32) -> Secret {
    Secret::new(TOKEN.replace("00000000", &format!("{n:08}")))
}

fn linked() -> Timestamp {
    "2026-11-22T15:04:05Z".parse().unwrap()
}

fn checking() -> TokenAccount {
    TokenAccount {
        account_id: "acc-1".to_owned(),
        name: Some("Plaid Checking".to_owned()),
        mask: Some("0000".to_owned()),
        kind: Some("depository".to_owned()),
        subtype: Some("checking".to_owned()),
        official_name: None,
    }
}

fn entry(item_id: &str, n: u32) -> TokenEntry {
    TokenEntry {
        institution_id: Some("ins_109508".to_owned()),
        institution_name: Some("First Platypus Bank".to_owned()),
        accounts: vec![checking()],
        linked_at: Some(linked()),
        updated_at: Some(linked()),
        ..TokenEntry::new(item_id, fake_token(n), PlaidEnvironment::Sandbox)
    }
}

fn token_error(result: Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::TokenStore(message)) => message,
        other => panic!("expected a token store error, got {other:?}"),
    }
}

/// Keeps the document in memory, as plain text.
#[derive(Default)]
struct MemoryBackend {
    text: Mutex<Option<String>>,
    writes: Mutex<usize>,
    fail_reads: bool,
    fail_writes: bool,
}

impl MemoryBackend {
    fn holding(text: &str) -> Self {
        Self {
            text: Mutex::new(Some(text.to_owned())),
            ..Self::default()
        }
    }
}

impl TokenBackend for &MemoryBackend {
    fn describe(&self, entry: &str) -> String {
        format!("fake entry {entry}")
    }

    fn read(&self, _entry: &str) -> Result<Option<String>> {
        if self.fail_reads {
            return Err(Error::TokenStore("cannot read".to_owned()));
        }
        Ok(self.text.lock().unwrap().clone())
    }

    fn write(&self, _entry: &str, text: &str) -> Result<()> {
        if self.fail_writes {
            return Err(Error::TokenStore("cannot write".to_owned()));
        }
        *self.writes.lock().unwrap() += 1;
        *self.text.lock().unwrap() = Some(text.to_owned());
        Ok(())
    }
}

struct Fixture {
    fs: Arc<MemFs>,
    locks: Arc<MemLocks>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            fs: Arc::new(MemFs::new()),
            locks: Arc::new(MemLocks::new()),
        }
    }

    fn lock_path() -> PathBuf {
        PathBuf::from("/run/goldman/token.lock")
    }

    fn store<'a>(&self, backend: &'a MemoryBackend) -> TokenStore<&'a MemoryBackend> {
        TokenStore::with_system(
            ENTRY,
            backend,
            Self::lock_path(),
            self.fs.clone(),
            self.locks.clone(),
        )
    }
}

fn written(backend: &MemoryBackend) -> Value {
    serde_json::from_str(backend.text.lock().unwrap().as_deref().unwrap()).unwrap()
}

mod reading {
    use super::*;

    #[test]
    fn a_missing_document_is_empty() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());

        assert!(fx.store(&backend).load().unwrap().is_empty());
    }

    #[test]
    fn the_quickstart_shape_is_read() {
        let fx = Fixture::new();
        let backend = MemoryBackend::holding(
            &json!({"items": {"item-q": {
                "access_token": TOKEN, "institution_id": "ins_3",
                "institution_name": "Chase", "environment": "production",
                "linked_at": "2026-10-01T12:00:00+00:00",
            }}})
            .to_string(),
        );

        let entries = fx.store(&backend).load().unwrap();

        let loaded = &entries[0];
        assert_eq!(loaded.item_id, "item-q");
        assert_eq!(loaded.access_token, Secret::new(TOKEN.to_owned()));
        assert_eq!(loaded.environment, PlaidEnvironment::Production);
        assert_eq!(loaded.institution_name.as_deref(), Some("Chase"));
        assert!(loaded.accounts.is_empty());
        assert_eq!(
            loaded.linked_at,
            Some("2026-10-01T12:00:00Z".parse().unwrap())
        );
        assert_eq!(loaded.updated_at, None);
    }

    #[test]
    fn a_null_institution_is_read() {
        let fx = Fixture::new();
        let backend = MemoryBackend::holding(
            &json!({"items": {"item-q": {
                "access_token": TOKEN, "institution_id": null, "institution_name": null,
                "environment": "sandbox",
            }}})
            .to_string(),
        );

        assert_eq!(fx.store(&backend).load().unwrap()[0].institution_id, None);
    }

    #[test]
    fn python_timestamps_with_microseconds_and_offsets_are_read() {
        let fx = Fixture::new();
        let backend = MemoryBackend::holding(
            &json!({"version": 1, "items": {"i": {
                "access_token": TOKEN, "environment": "sandbox",
                "linked_at": "2026-10-01T12:00:00.123456+00:00",
                "updated_at": "2026-10-01T08:00:00-04:00",
            }}})
            .to_string(),
        );

        let loaded = &fx.store(&backend).load().unwrap()[0];

        assert_eq!(
            loaded.linked_at,
            Some("2026-10-01T12:00:00.123456Z".parse().unwrap())
        );
        assert_eq!(
            loaded.updated_at,
            Some("2026-10-01T12:00:00Z".parse().unwrap())
        );
    }

    #[test]
    fn invalid_json_is_refused_without_echoing_it() {
        let fx = Fixture::new();
        let backend =
            MemoryBackend::holding(&format!(r#"{{"items": {{"x": {{"access_token": "{TOKEN}"#));

        let message = token_error(fx.store(&backend).load());

        assert_eq!(message, "fake entry goldman/token.json is not valid JSON");
    }

    #[test]
    fn malformed_documents_are_refused_with_the_reason() {
        let cases = [
            (
                json!([]),
                "fake entry goldman/token.json must hold a JSON object",
            ),
            (
                json!({"items": []}),
                "fake entry goldman/token.json: items must be an object keyed by item_id",
            ),
            (
                json!({"items": {"x": {"environment": "sandbox"}}}),
                "fake entry goldman/token.json: item x has no access_token",
            ),
            (
                json!({"items": {"x": {"access_token": 7, "environment": "sandbox"}}}),
                "fake entry goldman/token.json: item x has no access_token",
            ),
            (
                json!({"items": {"x": {"access_token": "a", "environment": "mars"}}}),
                "fake entry goldman/token.json: item x environment must be one of sandbox, \
                 production",
            ),
            (
                json!({"items": {"x": {"access_token": "a", "environment": "sandbox",
                                       "linked_at": "yesterday"}}}),
                "fake entry goldman/token.json: item x linked_at is not an ISO timestamp",
            ),
            (
                json!({"items": {"x": {"access_token": "a", "environment": "sandbox",
                                       "linked_at": "2026-10-01T12:00:00"}}}),
                "fake entry goldman/token.json: item x linked_at has no time zone",
            ),
            (
                json!({"items": {"x": {"access_token": "a", "environment": "sandbox",
                                       "accounts": [{"name": "no id"}]}}}),
                "fake entry goldman/token.json: item x every account needs an account_id",
            ),
            (
                json!({"items": {"x": {"access_token": "a", "environment": "sandbox",
                                       "accounts": {}}}}),
                "fake entry goldman/token.json: item x accounts must be a list",
            ),
            (
                json!({"items": {"x": {"access_token": "a", "environment": "sandbox",
                                       "replaces": [1]}}}),
                "fake entry goldman/token.json: item x replaces must be a list of item ids",
            ),
            (
                json!({"items": {"x": {"access_token": "a", "environment": "sandbox",
                                       "resumes": [{"account_id": "a-1"}]}}}),
                "fake entry goldman/token.json: item x resumes must be a list of account_id and \
                 takes_over",
            ),
            (
                json!({"items": {"x": {"access_token": "a", "environment": "sandbox",
                                       "institution_name": 5}}}),
                "fake entry goldman/token.json: item x institution_name must be a string",
            ),
            (
                json!({"items": {"x": 3}}),
                "fake entry goldman/token.json: item x must be an object",
            ),
        ];
        for (data, expected) in cases {
            let fx = Fixture::new();
            let backend = MemoryBackend::holding(&data.to_string());

            assert_eq!(token_error(fx.store(&backend).load()), expected, "{data}");
        }
    }

    #[test]
    fn a_newer_version_is_refused() {
        let fx = Fixture::new();
        let backend = MemoryBackend::holding(r#"{"version": 2, "items": {}}"#);

        assert_eq!(
            token_error(fx.store(&backend).load()),
            "fake entry goldman/token.json has version 2; this goldman reads version 1"
        );
    }

    #[test]
    fn items_are_filtered_by_environment_in_document_order() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let store = fx.store(&backend);
        store.upsert(entry("item-z", 1)).unwrap();
        store
            .upsert(TokenEntry {
                environment: PlaidEnvironment::Production,
                ..entry("item-p", 2)
            })
            .unwrap();
        store.upsert(entry("item-a", 3)).unwrap();

        let sandbox: Vec<_> = store
            .items(PlaidEnvironment::Sandbox)
            .unwrap()
            .into_iter()
            .map(|e| e.item_id)
            .collect();

        assert_eq!(sandbox, ["item-z", "item-a"]);
    }

    #[test]
    fn get_finds_an_entry_or_none() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let store = fx.store(&backend);
        store.upsert(entry("item-1", 0)).unwrap();

        assert_eq!(store.get("item-1").unwrap(), Some(entry("item-1", 0)));
        assert_eq!(store.get("item-9").unwrap(), None);
    }

    #[test]
    fn the_location_names_the_backends_entry() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());

        assert_eq!(
            fx.store(&backend).location(),
            "fake entry goldman/token.json"
        );
    }

    #[test]
    fn debug_output_hides_the_access_token() {
        let shown = format!("{:?}", entry("item-1", 0));

        assert!(!shown.contains("access-sandbox"), "{shown}");
        assert!(shown.contains("Secret(***)"), "{shown}");
    }
}

mod writing {
    use super::*;

    #[test]
    fn an_entry_round_trips() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let store = fx.store(&backend);
        let saved = TokenEntry {
            replaces: vec!["item-old".to_owned()],
            linked_at: Some("2026-11-22T15:04:05.250Z".parse().unwrap()),
            ..entry("item-1", 0)
        };

        store.upsert(saved.clone()).unwrap();

        assert_eq!(store.load().unwrap(), [saved]);
    }

    #[test]
    fn the_accounts_an_entry_takes_over_round_trip_even_when_there_are_none() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let store = fx.store(&backend);
        let taking = TokenEntry {
            resumes: Some(vec![Resume {
                account_id: "acc-1".to_owned(),
                takes_over: "acc-old".to_owned(),
            }]),
            ..entry("item-1", 0)
        };
        let none = TokenEntry {
            resumes: Some(Vec::new()),
            ..entry("item-2", 1)
        };

        store.upsert(taking.clone()).unwrap();
        store.upsert(none.clone()).unwrap();

        assert_eq!(store.load().unwrap(), [taking, none]);
        assert_eq!(
            written(&backend)["items"]["item-1"]["resumes"],
            json!([{"account_id": "acc-1", "takes_over": "acc-old"}])
        );
    }

    #[test]
    fn an_entry_linked_before_takeovers_were_recorded_stays_without_them() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let store = fx.store(&backend);
        store.upsert(entry("item-1", 0)).unwrap();

        store.upsert(entry("item-2", 1)).unwrap();

        assert_eq!(store.load().unwrap()[0].resumes, None);
    }

    #[test]
    fn the_document_is_version_1_in_the_python_shape() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());

        fx.store(&backend).upsert(entry("item-1", 0)).unwrap();

        let text = backend.text.lock().unwrap().clone().unwrap();
        assert_eq!(
            text,
            format!(
                r#"{{
  "version": 1,
  "items": {{
    "item-1": {{
      "access_token": "{}",
      "environment": "sandbox",
      "institution_id": "ins_109508",
      "institution_name": "First Platypus Bank",
      "accounts": [
        {{
          "account_id": "acc-1",
          "name": "Plaid Checking",
          "official_name": null,
          "mask": "0000",
          "type": "depository",
          "subtype": "checking"
        }}
      ],
      "linked_at": "2026-11-22T15:04:05+00:00",
      "updated_at": "2026-11-22T15:04:05+00:00",
      "replaces": []
    }}
  }}
}}
"#,
                fake_token(0).expose()
            )
        );
    }

    #[test]
    fn microseconds_are_written_as_python_wrote_them() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());

        fx.store(&backend)
            .upsert(TokenEntry {
                linked_at: Some("2026-11-22T15:04:05.25Z".parse().unwrap()),
                ..entry("item-1", 0)
            })
            .unwrap();

        assert_eq!(
            written(&backend)["items"]["item-1"]["linked_at"],
            "2026-11-22T15:04:05.250000+00:00"
        );
    }

    #[test]
    fn upsert_replaces_an_entry_in_its_place_and_keeps_the_others() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let store = fx.store(&backend);
        store.upsert(entry("item-1", 1)).unwrap();
        store.upsert(entry("item-2", 2)).unwrap();

        let renamed = TokenEntry {
            institution_name: Some("Renamed".to_owned()),
            ..entry("item-1", 1)
        };
        store.upsert(renamed.clone()).unwrap();

        assert_eq!(store.load().unwrap(), [renamed, entry("item-2", 2)]);
    }

    #[test]
    fn a_quickstart_document_is_upgraded_on_the_next_write() {
        let fx = Fixture::new();
        let backend = MemoryBackend::holding(
            &json!({"items": {"item-q": {"access_token": TOKEN, "environment": "production"}}})
                .to_string(),
        );

        fx.store(&backend).upsert(entry("item-1", 1)).unwrap();

        let document = written(&backend);
        assert_eq!(document["version"], 1);
        assert_eq!(document["items"]["item-q"]["accounts"], json!([]));
        assert_eq!(document["items"]["item-q"]["replaces"], json!([]));
        assert_eq!(document["items"]["item-q"]["linked_at"], Value::Null);
        let order: Vec<_> = document["items"].as_object().unwrap().keys().collect();
        assert_eq!(order, ["item-q", "item-1"]);
    }

    #[test]
    fn remove_deletes_the_entry_and_returns_it() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let store = fx.store(&backend);
        store.upsert(entry("item-1", 1)).unwrap();
        store.upsert(entry("item-2", 2)).unwrap();

        let removed = store.remove("item-1").unwrap();

        assert_eq!(removed, Some(entry("item-1", 1)));
        assert_eq!(store.load().unwrap(), [entry("item-2", 2)]);
    }

    #[test]
    fn removing_a_missing_item_returns_none() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let store = fx.store(&backend);
        store.upsert(entry("item-1", 1)).unwrap();

        assert_eq!(store.remove("item-9").unwrap(), None);
        assert_eq!(store.load().unwrap(), [entry("item-1", 1)]);
    }

    /// SERVICES-B002.
    #[test]
    fn a_failed_read_stops_the_write() {
        let fx = Fixture::new();
        let backend = MemoryBackend {
            fail_reads: true,
            ..MemoryBackend::default()
        };

        token_error(fx.store(&backend).upsert(entry("item-1", 1)));

        assert_eq!(*backend.writes.lock().unwrap(), 0);
    }

    #[test]
    fn a_failed_write_is_reported() {
        let fx = Fixture::new();
        let backend = MemoryBackend {
            fail_writes: true,
            ..MemoryBackend::default()
        };

        assert_eq!(
            token_error(fx.store(&backend).upsert(entry("item-1", 1))),
            "cannot write"
        );
    }

    /// Reports what the lock was while the backend wrote.
    struct Probe {
        locks: Arc<MemLocks>,
        held_at_write: Mutex<Option<usize>>,
    }

    impl TokenBackend for &Probe {
        fn describe(&self, entry: &str) -> String {
            format!("probe {entry}")
        }

        fn read(&self, _entry: &str) -> Result<Option<String>> {
            Ok(None)
        }

        fn write(&self, _entry: &str, _text: &str) -> Result<()> {
            *self.held_at_write.lock().unwrap() = Some(self.locks.held());
            Ok(())
        }
    }

    #[test]
    fn the_lock_is_held_while_the_document_is_written_and_released_after() {
        let fx = Fixture::new();
        let probe = Probe {
            locks: fx.locks.clone(),
            held_at_write: Mutex::new(None),
        };
        let store = TokenStore::with_system(
            ENTRY,
            &probe,
            Fixture::lock_path(),
            fx.fs.clone(),
            fx.locks.clone(),
        );

        store.upsert(entry("item-1", 1)).unwrap();

        assert_eq!(*probe.held_at_write.lock().unwrap(), Some(1));
        assert_eq!(fx.locks.held(), 0);
    }

    #[test]
    fn the_lock_is_released_when_the_write_fails() {
        let fx = Fixture::new();
        let backend = MemoryBackend {
            fail_writes: true,
            ..MemoryBackend::default()
        };

        token_error(fx.store(&backend).upsert(entry("item-1", 1)));

        assert_eq!(fx.locks.held(), 0);
    }

    #[test]
    fn the_lock_folder_is_made_private() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());

        fx.store(&backend).upsert(entry("item-1", 1)).unwrap();

        assert!(fx.fs.has_dir("/run/goldman"));
    }

    #[test]
    fn a_lock_that_cannot_be_taken_is_reported_without_the_os_detail_and_nothing_is_written() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        fx.locks.refuse_with(std::io::ErrorKind::PermissionDenied);

        let message = token_error(fx.store(&backend).upsert(entry("item-1", 1)));

        assert!(
            message.starts_with("Cannot open the lock file /run/goldman/token.lock"),
            "{message}"
        );
        assert!(!message.contains("os error"), "{message}");
        assert_eq!(*backend.writes.lock().unwrap(), 0);
    }

    #[test]
    fn a_lock_held_elsewhere_stops_the_write() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        let _elsewhere = fx.locks.lock(&Fixture::lock_path()).unwrap();

        token_error(fx.store(&backend).upsert(entry("item-1", 1)));

        assert_eq!(*backend.writes.lock().unwrap(), 0);
    }

    #[test]
    fn a_lock_folder_that_cannot_be_made_is_reported() {
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());
        fx.fs.fail_dirs_with(std::io::ErrorKind::PermissionDenied);

        let message = token_error(fx.store(&backend).upsert(entry("item-1", 1)));

        assert!(
            message.starts_with("Cannot open the lock file"),
            "{message}"
        );
        assert_eq!(fx.locks.held(), 0);
    }
}
