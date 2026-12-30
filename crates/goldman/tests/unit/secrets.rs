//! Secrets: resolution order (environment, then `[secrets]` pass entries), the
//! `Secret` wrapper, and log redaction.

use std::cell::RefCell;
use std::collections::BTreeMap;

use goldman::Error;
use goldman::config::Env;
use goldman::secrets::{PassStore, Secret, SecretName, Secrets, redact};

/// A pass store held in memory. Records every entry read.
#[derive(Default)]
struct FakePass {
    entries: BTreeMap<String, Result<String, String>>,
    reads: RefCell<Vec<String>>,
}

impl FakePass {
    fn with(entry: &str, value: &str) -> Self {
        let mut fake = Self::default();
        fake.entries.insert(entry.to_owned(), Ok(value.to_owned()));
        fake
    }

    fn locked(entry: &str) -> Self {
        let mut fake = Self::default();
        fake.entries
            .insert(entry.to_owned(), Err("gpg: decryption failed".to_owned()));
        fake
    }
}

impl PassStore for FakePass {
    fn read(&self, entry: &str) -> goldman::Result<Option<String>> {
        self.reads.borrow_mut().push(entry.to_owned());
        match self.entries.get(entry) {
            None => Ok(None),
            Some(Ok(value)) => Ok(Some(value.clone())),
            Some(Err(_)) => Err(Error::Secret(format!(
                "Cannot read the pass entry {entry}."
            ))),
        }
    }
}

fn entries(pairs: &[(SecretName, &str)]) -> BTreeMap<SecretName, String> {
    pairs.iter().map(|(n, e)| (*n, (*e).to_owned())).collect()
}

fn message(result: goldman::Result<Secret>) -> String {
    match result {
        Err(Error::Secret(m)) => m,
        Err(other) => panic!("expected a secret error, got {other:?}"),
        Ok(_) => panic!("expected an error"),
    }
}

#[test]
fn names_and_variables_match_the_python_build() {
    let pairs: Vec<_> = SecretName::ALL
        .iter()
        .map(|n| (n.as_str(), n.env_var()))
        .collect();

    assert_eq!(
        pairs,
        [
            ("plaid-client-id", "PLAID_CLIENT_ID"),
            ("plaid-secret", "PLAID_SECRET"),
            ("smtp-password", "SMTP_PASSWORD"),
            ("typesafe-api-key", "TYPESAFE_API_KEY"),
            ("gcp-home-key", "GCP_HOME_KEY"),
        ]
    );
    assert_eq!("smtp-password".parse(), Ok(SecretName::SmtpPassword));
    assert!("nope".parse::<SecretName>().is_err());
}

#[test]
fn the_environment_wins_and_is_trimmed() {
    let env = Env::from_pairs([("SMTP_PASSWORD", " smtp-env-value\n")]);
    let pass = FakePass::with("mail/smtp", "from-pass-value");
    let configured = entries(&[(SecretName::SmtpPassword, "mail/smtp")]);

    let secret = Secrets::new(&env, &configured, &pass)
        .resolve(SecretName::SmtpPassword)
        .unwrap();

    assert_eq!(secret.expose(), "smtp-env-value");
    assert!(
        pass.reads.borrow().is_empty(),
        "pass was read although the env var is set"
    );
}

#[test]
fn a_multiline_value_is_kept() {
    let key = "{\n  \"type\": \"service_account\"\n}";
    let env = Env::from_pairs([("GCP_HOME_KEY", key)]);

    let secret = Secrets::new(&env, &BTreeMap::new(), &FakePass::default())
        .resolve(SecretName::GcpHomeKey)
        .unwrap();

    assert_eq!(secret.expose(), key);
}

#[test]
fn a_pass_entry_is_used_when_the_variable_is_unset_or_blank() {
    for env in [Env::default(), Env::from_pairs([("PLAID_SECRET", "  ")])] {
        let pass = FakePass::with("plaid/secret", "pass-secret-value\n");
        let configured = entries(&[(SecretName::PlaidSecret, "plaid/secret")]);

        let secret = Secrets::new(&env, &configured, &pass)
            .resolve(SecretName::PlaidSecret)
            .unwrap();

        assert_eq!(secret.expose(), "pass-secret-value");
    }
}

#[test]
fn only_the_first_line_of_a_pass_entry_counts_unless_it_spans_lines() {
    // `pass` convention: the password is the first line; later lines are notes.
    let pass = FakePass::with("plaid/id", "client-id-value\nuser: me\n");
    let configured = entries(&[(SecretName::PlaidClientId, "plaid/id")]);

    let secret = Secrets::new(&Env::default(), &configured, &pass)
        .resolve(SecretName::PlaidClientId)
        .unwrap();

    assert_eq!(secret.expose(), "client-id-value");
}

#[test]
fn the_gcp_key_keeps_the_whole_entry() {
    let key = "{\n  \"type\": \"service_account\"\n}\n";
    let pass = FakePass::with("gcp/key", key);
    let configured = entries(&[(SecretName::GcpHomeKey, "gcp/key")]);

    let secret = Secrets::new(&Env::default(), &configured, &pass)
        .resolve(SecretName::GcpHomeKey)
        .unwrap();

    assert_eq!(secret.expose(), key.trim());
}

#[test]
fn unset_secrets_say_how_to_set_them() {
    let pass = FakePass::default();

    let m = message(
        Secrets::new(&Env::default(), &BTreeMap::new(), &pass).resolve(SecretName::PlaidSecret),
    );

    assert_eq!(
        m,
        "plaid-secret is not set. Set the environment variable PLAID_SECRET, \
         or name a pass entry for it in [secrets]."
    );
}

#[test]
fn a_missing_pass_entry_is_named() {
    let configured = entries(&[(SecretName::PlaidSecret, "plaid/secret")]);

    let m = message(
        Secrets::new(&Env::default(), &configured, &FakePass::default())
            .resolve(SecretName::PlaidSecret),
    );

    assert_eq!(
        m,
        "plaid-secret: the pass entry plaid/secret does not exist."
    );
}

#[test]
fn an_empty_pass_entry_counts_as_unset() {
    let configured = entries(&[(SecretName::PlaidSecret, "plaid/secret")]);
    let pass = FakePass::with("plaid/secret", "\n");

    let m =
        message(Secrets::new(&Env::default(), &configured, &pass).resolve(SecretName::PlaidSecret));

    assert_eq!(m, "plaid-secret: the pass entry plaid/secret is empty.");
}

#[test]
fn a_locked_store_passes_the_error_through() {
    let configured = entries(&[(SecretName::PlaidSecret, "plaid/secret")]);

    let m = message(
        Secrets::new(
            &Env::default(),
            &configured,
            &FakePass::locked("plaid/secret"),
        )
        .resolve(SecretName::PlaidSecret),
    );

    assert_eq!(m, "Cannot read the pass entry plaid/secret.");
}

#[test]
fn a_secret_never_shows_its_value() {
    let secret = Secret::new("hunter2-shown".to_owned());

    assert_eq!(format!("{secret:?}"), "Secret(***)");
    assert_eq!(format!("{:?}", vec![&secret]), "[Secret(***)]");
    assert_eq!(secret.expose(), "hunter2-shown");
}

#[test]
fn secrets_compare_by_value() {
    assert_eq!(
        Secret::new("same-value-1".into()),
        Secret::new("same-value-1".into())
    );
    assert_ne!(
        Secret::new("same-value-1".into()),
        Secret::new("other-value-2".into())
    );
}

/// CONFIG-B005 and SYSTEM-B003.
#[test]
fn redact_replaces_every_secret_that_was_created() {
    let _a = Secret::new("redact-me-abc".to_owned());
    let _b = Secret::new("redact-me-abcdef".to_owned());

    assert_eq!(redact("x redact-me-abc y redact-me-abc"), "x *** y ***");
    // The longer secret wins over its prefix.
    assert_eq!(redact("redact-me-abcdef"), "***");
    assert_eq!(redact("nothing to hide"), "nothing to hide");
}

/// CONFIG-B005.
#[test]
fn short_values_are_not_redacted() {
    let _short = Secret::new("abc".to_owned());

    assert_eq!(redact("abc abc"), "abc abc");
}

/// CONFIG-B005.
#[test]
fn six_characters_is_the_shortest_value_redacted() {
    let _five = Secret::new("zq5zq".to_owned());
    let _six = Secret::new("zq6zq6".to_owned());

    assert_eq!(redact("zq5zq zq6zq6"), "zq5zq ***");
}
