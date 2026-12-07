//! The token store: the document format, the lock, and the pass backend (against a
//! fake gpg, and against real gpg with a throwaway keyring when gpg is installed).

use std::path::PathBuf;
use std::sync::Mutex;

use goldman::config::{Env, PlaidEnvironment};
use goldman::secrets::Secret;
use goldman::services::gpg::{Gpg, GpgFailure};
use goldman::services::tokens::{
    ENTRY, PassBackend, TokenAccount, TokenBackend, TokenEntry, TokenStore,
};
use goldman::{Error, Result};
use jiff::Timestamp;
use serde_json::{Value, json};
use tempfile::TempDir;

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
    dir: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
        }
    }

    fn lock_path(&self) -> PathBuf {
        self.dir.path().join("run").join("token.lock")
    }

    fn store<'a>(&self, backend: &'a MemoryBackend) -> TokenStore<&'a MemoryBackend> {
        TokenStore::new(ENTRY, backend, self.lock_path())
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

    #[cfg(unix)]
    #[test]
    fn the_lock_file_and_its_directory_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let (fx, backend) = (Fixture::new(), MemoryBackend::default());

        fx.store(&backend).upsert(entry("item-1", 1)).unwrap();

        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let lock = fx.lock_path();
        assert_eq!(mode(&lock), 0o600);
        assert_eq!(mode(lock.parent().unwrap()), 0o700);
    }

    #[test]
    fn a_lock_file_that_cannot_be_opened_is_reported() {
        let fx = Fixture::new();
        let blocker = fx.dir.path().join("file");
        std::fs::write(&blocker, "").unwrap();
        let backend = MemoryBackend::default();
        let store = TokenStore::new(ENTRY, &backend, blocker.join("token.lock"));

        let message = token_error(store.upsert(entry("item-1", 1)));

        assert!(
            message.starts_with(&format!(
                "Cannot open the lock file {}",
                blocker.join("token.lock").display()
            )),
            "{message}"
        );
        assert!(!message.contains("os error"), "{message}");
    }

    #[test]
    fn concurrent_writers_never_lose_each_others_entries() {
        let fx = Fixture::new();
        let backend = MemoryBackend::default();
        let store = fx.store(&backend);

        std::thread::scope(|scope| {
            for n in 0..8 {
                let store = &store;
                scope.spawn(move || {
                    store.upsert(entry(&format!("item-{n}"), n)).unwrap();
                });
            }
        });

        assert_eq!(store.load().unwrap().len(), 8);
    }
}

/// Stands in for gpg: records each call; `--encrypt` writes `ciphertext:<input>` to
/// the `--output` path.
#[derive(Default)]
struct FakeGpg {
    stdout: String,
    failure: Option<GpgFailure>,
    calls: Mutex<Vec<(Vec<String>, Option<String>)>>,
}

impl FakeGpg {
    fn failing(failure: GpgFailure) -> Self {
        Self {
            failure: Some(failure),
            stdout: TOKEN.to_owned(),
            ..Self::default()
        }
    }

    fn calls(&self) -> Vec<(Vec<String>, Option<String>)> {
        self.calls.lock().unwrap().clone()
    }

    fn recipients(&self) -> Vec<String> {
        let (argv, _) = &self.calls()[0];
        argv.windows(2)
            .filter(|w| w[0] == "-r")
            .map(|w| w[1].clone())
            .collect()
    }
}

impl Gpg for &FakeGpg {
    fn run(&self, args: &[String], input: Option<&str>) -> Result<String, GpgFailure> {
        self.calls
            .lock()
            .unwrap()
            .push((args.to_vec(), input.map(str::to_owned)));
        if let Some(failure) = self.failure {
            return Err(failure);
        }
        if args.iter().any(|a| a == "--encrypt") {
            let at = args.iter().position(|a| a == "--output").unwrap();
            std::fs::write(&args[at + 1], format!("ciphertext:{}", input.unwrap())).unwrap();
        }
        Ok(self.stdout.clone())
    }
}

mod pass_backend {
    use super::*;

    fn pass_dir() -> TempDir {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(".gpg-id"), "KEY1\n").unwrap();
        dir
    }

    fn backend<'a>(
        dir: &TempDir,
        gpg: &'a FakeGpg,
        vars: &[(&str, &str)],
    ) -> PassBackend<&'a FakeGpg> {
        let env = Env::from_pairs(vars.iter().copied());
        PassBackend::new(dir.path().to_path_buf(), &env, gpg)
    }

    fn target(dir: &TempDir) -> PathBuf {
        dir.path().join("goldman").join("token.json.gpg")
    }

    fn seed_entry(dir: &TempDir, content: &str) {
        std::fs::create_dir_all(dir.path().join("goldman")).unwrap();
        std::fs::write(target(dir), content).unwrap();
    }

    #[test]
    fn a_missing_entry_reads_none_without_running_gpg() {
        let (dir, gpg) = (pass_dir(), FakeGpg::default());

        assert_eq!(backend(&dir, &gpg, &[]).read(ENTRY).unwrap(), None);
        assert!(gpg.calls().is_empty());
    }

    #[test]
    fn read_decrypts_the_entry_file() {
        let dir = pass_dir();
        seed_entry(&dir, "x");
        let gpg = FakeGpg {
            stdout: r#"{"version": 1}"#.to_owned(),
            ..FakeGpg::default()
        };

        let text = backend(&dir, &gpg, &[]).read(ENTRY).unwrap();

        assert_eq!(text.as_deref(), Some(r#"{"version": 1}"#));
        let (argv, input) = &gpg.calls()[0];
        assert_eq!(argv[argv.len() - 2], "--decrypt");
        // As paths: on Windows the separators in the two strings differ.
        assert_eq!(PathBuf::from(&argv[argv.len() - 1]), target(&dir));
        assert_eq!(
            argv[..4],
            [
                "--quiet",
                "--yes",
                "--compress-algo=none",
                "--no-encrypt-to"
            ]
        );
        assert_eq!(input, &None);
    }

    #[test]
    fn write_encrypts_to_the_gpg_id_and_renames_into_place() {
        let (dir, gpg) = (pass_dir(), FakeGpg::default());

        backend(&dir, &gpg, &[]).write(ENTRY, TOKEN).unwrap();

        assert_eq!(
            std::fs::read_to_string(target(&dir)).unwrap(),
            format!("ciphertext:{TOKEN}")
        );
        let (argv, input) = &gpg.calls()[0];
        assert_eq!(input.as_deref(), Some(TOKEN));
        assert!(!argv.join(" ").contains(TOKEN));
        assert_eq!(gpg.recipients(), ["KEY1"]);
        assert!(
            !dir.path()
                .join("goldman")
                .join("token.json.gpg.tmp")
                .exists()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_written_entry_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, gpg) = (pass_dir(), FakeGpg::default());

        backend(&dir, &gpg, &[]).write(ENTRY, "{}").unwrap();

        let mode = std::fs::metadata(target(&dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn the_nearest_gpg_id_wins_and_comments_are_skipped() {
        let (dir, gpg) = (pass_dir(), FakeGpg::default());
        std::fs::create_dir_all(dir.path().join("goldman")).unwrap();
        std::fs::write(
            dir.path().join("goldman/.gpg-id"),
            "# comment\nKEY2\nKEY3 # mine\n",
        )
        .unwrap();

        backend(&dir, &gpg, &[]).write(ENTRY, "{}").unwrap();

        assert_eq!(gpg.recipients(), ["KEY2", "KEY3"]);
    }

    #[test]
    fn password_store_key_overrides_the_gpg_id() {
        let (dir, gpg) = (pass_dir(), FakeGpg::default());

        backend(&dir, &gpg, &[("PASSWORD_STORE_KEY", "KEYX KEYY")])
            .write(ENTRY, "{}")
            .unwrap();

        assert_eq!(gpg.recipients(), ["KEYX", "KEYY"]);
    }

    #[test]
    fn gpg_opts_come_first() {
        let (dir, gpg) = (pass_dir(), FakeGpg::default());

        backend(
            &dir,
            &gpg,
            &[("PASSWORD_STORE_GPG_OPTS", "--pinentry-mode=error --batch")],
        )
        .write(ENTRY, "{}")
        .unwrap();

        assert_eq!(gpg.calls()[0].0[..2], ["--pinentry-mode=error", "--batch"]);
    }

    #[test]
    fn no_gpg_id_is_refused() {
        let dir = TempDir::new().unwrap();
        let gpg = FakeGpg::default();

        let message = token_error(backend(&dir, &gpg, &[]).write(ENTRY, "{}"));

        assert!(message.starts_with("No .gpg-id found for the pass entry goldman/token.json in "));
        assert!(
            message.ends_with("Run `pass init <gpg-id>` first."),
            "{message}"
        );
        assert!(gpg.calls().is_empty());
    }

    #[test]
    fn a_failed_encrypt_leaves_the_old_entry_and_no_tmp_file() {
        let dir = pass_dir();
        seed_entry(&dir, "old");
        let gpg = FakeGpg::failing(GpgFailure::Failed);

        let message = token_error(backend(&dir, &gpg, &[]).write(ENTRY, "{}"));

        assert_eq!(
            message,
            "Cannot write the pass entry goldman/token.json. If the password store is \
             locked, run `encamp secrets unlock` and try again."
        );
        assert_eq!(std::fs::read_to_string(target(&dir)).unwrap(), "old");
        assert!(
            !dir.path()
                .join("goldman")
                .join("token.json.gpg.tmp")
                .exists()
        );
    }

    #[test]
    fn read_failures_say_why_without_gpgs_output() {
        let cases = [
            (
                GpgFailure::Failed,
                "Cannot read the pass entry goldman/token.json. If the password store is locked, run `encamp secrets unlock` and try again.",
            ),
            (
                GpgFailure::NotInstalled,
                "Cannot read the pass entry goldman/token.json: gpg is not installed",
            ),
            (
                GpgFailure::TimedOut,
                "Timed out trying to read the pass entry goldman/token.json. If the password store is locked, run `encamp secrets unlock` and try again.",
            ),
        ];
        for (failure, expected) in cases {
            let dir = pass_dir();
            seed_entry(&dir, "x");
            let gpg = FakeGpg::failing(failure);

            assert_eq!(token_error(backend(&dir, &gpg, &[]).read(ENTRY)), expected);
        }
    }

    #[test]
    fn describe_names_the_entry() {
        let (dir, gpg) = (pass_dir(), FakeGpg::default());

        assert_eq!(
            backend(&dir, &gpg, &[]).describe(ENTRY),
            "pass entry goldman/token.json"
        );
    }

    #[test]
    fn the_real_store_lives_in_the_password_store_and_locks_in_the_lock_dir() {
        let env = Env::from_pairs([("HOME", "/h"), ("XDG_RUNTIME_DIR", "/run/user/1000")]);
        let paths = goldman::config::Paths::from_env(&env);

        let store = TokenStore::open(&paths, &env);

        assert_eq!(store.location(), "pass entry goldman/token.json");
    }
}

/// Against real gpg, with a throwaway keyring and password store. Skipped where gpg
/// isn't installed (as the Python suite does).
#[cfg(unix)]
mod real_gpg {
    use std::process::Command;

    use goldman::services::gpg::SystemGpg;

    use super::*;

    fn gpg_installed() -> bool {
        Command::new("gpg").arg("--version").output().is_ok()
    }

    struct Keyring {
        dir: TempDir,
    }

    impl Keyring {
        fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let gnupg = dir.path().join("gnupg");
            std::fs::create_dir(&gnupg).unwrap();
            std::fs::set_permissions(&gnupg, std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .unwrap();
            let store = dir.path().join("password-store");
            std::fs::create_dir(&store).unwrap();
            std::fs::write(store.join(".gpg-id"), "test@example.invalid\n").unwrap();
            let status = Command::new("gpg")
                .args(["--batch", "--passphrase", "", "--quick-generate-key"])
                .args([
                    "goldman-test <test@example.invalid>",
                    "default",
                    "default",
                    "never",
                ])
                .env("GNUPGHOME", &gnupg)
                .output()
                .unwrap()
                .status;
            assert!(status.success());
            Self { dir }
        }
    }

    impl Drop for Keyring {
        fn drop(&mut self) {
            let _ = Command::new("gpgconf")
                .args(["--kill", "gpg-agent"])
                .env("GNUPGHOME", self.dir.path().join("gnupg"))
                .output();
        }
    }

    #[test]
    fn an_entry_round_trips_through_a_real_store() {
        if !gpg_installed() {
            eprintln!("skipped: gpg is not installed");
            return;
        }
        // gpg inherits the process environment, so point it at the keyring with
        // --homedir rather than GNUPGHOME.
        let keyring = Keyring::new();
        let homedir = keyring.dir.path().join("gnupg");
        let opts = format!("--homedir {} --batch", homedir.display());
        let env = Env::from_pairs([("PASSWORD_STORE_GPG_OPTS", opts)]);
        let store = TokenStore::new(
            ENTRY,
            PassBackend::new(keyring.dir.path().join("password-store"), &env, SystemGpg),
            keyring.dir.path().join("token.lock"),
        );
        let saved = TokenEntry::new(
            "item-1",
            Secret::new(TOKEN.to_owned()),
            PlaidEnvironment::Sandbox,
        );

        store.upsert(saved.clone()).unwrap();

        assert_eq!(store.load().unwrap(), [saved]);
        let ciphertext = std::fs::read(
            keyring
                .dir
                .path()
                .join("password-store/goldman/token.json.gpg"),
        )
        .unwrap();
        assert!(!String::from_utf8_lossy(&ciphertext).contains(TOKEN));
    }
}
