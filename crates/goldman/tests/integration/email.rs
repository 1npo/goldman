//! Sending through a stand-in SMTP server on a loopback socket: the login, the commands,
//! and STARTTLS with a certificate named by `ca_file`. What the notifier builds and how
//! it words errors is tested in `tests/unit/services/email.rs` with a fake client.

use goldman::config::EmailConfig;
use goldman::domain::SentLogKey;
use goldman::domain::notify::{Notification, Notifier};
use goldman::secrets::Secret;
use goldman::services::email::SmtpNotifier;

use crate::harness::fake_smtp::FakeSmtp;

fn config(port: u16) -> EmailConfig {
    EmailConfig {
        host: Some("127.0.0.1".to_owned()),
        port,
        starttls: false,
        ca_file: None,
        username: Some("me@proton.me".to_owned()),
        from: Some("goldman@proton.me".to_owned()),
        to: vec!["me@proton.me".to_owned(), "you@proton.me".to_owned()],
    }
}

fn notifier(config: &EmailConfig) -> SmtpNotifier {
    SmtpNotifier::new(config, Secret::new("hunter2-secret".to_owned())).unwrap()
}

fn hello() -> Notification {
    Notification {
        subject: "Hello".to_owned(),
        text: "plain body\n".to_owned(),
        html: "<p>html body</p>\n".to_owned(),
        key: SentLogKey::new("test"),
        covers: Vec::new(),
    }
}

#[test]
fn logs_in_and_sends_both_parts_to_every_recipient() {
    let server = FakeSmtp::start();

    notifier(&config(server.port)).send(&hello()).unwrap();

    let lines = server.lines();
    for expected in [
        // "\0me@proton.me\0hunter2-secret"
        "AUTH PLAIN AG1lQHByb3Rvbi5tZQBodW50ZXIyLXNlY3JldA==",
        "MAIL FROM:<goldman@proton.me>",
        "RCPT TO:<me@proton.me>",
        "RCPT TO:<you@proton.me>",
        "From: goldman@proton.me",
        "To: me@proton.me, you@proton.me",
        "Subject: Hello",
        "plain body",
        "<p>html body</p>",
    ] {
        assert!(
            lines.iter().any(|l| l.starts_with(expected)),
            "no {expected:?} in {lines:#?}"
        );
    }
    let all = lines.join("\n");
    assert!(all.contains("multipart/alternative"), "{all}");
    assert!(all.contains("text/plain"), "{all}");
    assert!(all.contains("text/html"), "{all}");
}

#[test]
fn check_logs_in_without_sending() {
    let server = FakeSmtp::start();

    notifier(&config(server.port)).check().unwrap();

    let commands = server.commands();
    assert!(commands.contains(&"AUTH".to_owned()), "{commands:?}");
    assert!(!commands.contains(&"MAIL".to_owned()), "{commands:?}");
}

#[test]
fn a_refused_login_names_the_server_and_never_the_password() {
    let server = FakeSmtp::refusing_login();
    let notifier = notifier(&config(server.port));

    let sending = notifier.send(&hello()).unwrap_err().to_string();
    let checking = notifier.check().unwrap_err().to_string();

    assert!(
        sending.starts_with("Could not send email via 127.0.0.1: "),
        "{sending}"
    );
    assert!(
        checking.starts_with("Could not reach 127.0.0.1: "),
        "{checking}"
    );
    assert!(!format!("{sending}{checking}").contains("hunter2-secret"));
}

#[test]
fn no_server_is_an_error() {
    // Nothing listens on port 1.
    let error = notifier(&config(1)).send(&hello()).unwrap_err();

    assert!(error.to_string().contains("127.0.0.1"), "{error}");
}

/// `SChannel`'s server side can't load the generated key, so these run on Unix only.
#[cfg(unix)]
mod starttls {
    use std::path::Path;

    use native_tls::{Identity, TlsAcceptor};
    use rcgen::{
        BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair,
        KeyUsagePurpose,
    };

    use super::*;

    /// A certificate like Proton Bridge's (self-signed, marked as a CA, used as the
    /// server's own) and its key, as PEM.
    fn bridge_certificate() -> (String, String) {
        let mut params = CertificateParams::new(vec!["127.0.0.1".to_owned()]).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyCertSign,
        ];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let key = KeyPair::generate().unwrap();
        let certificate = params.self_signed(&key).unwrap();
        (certificate.pem(), key.serialize_pem())
    }

    fn server(certificate: &str, key: &str) -> FakeSmtp {
        let identity = Identity::from_pkcs8(certificate.as_bytes(), key.as_bytes()).unwrap();
        let acceptor = TlsAcceptor::new(identity).unwrap();
        FakeSmtp::with_starttls(Box::new(move |stream| {
            let secured = acceptor.accept(stream).ok()?;
            Some(Box::new(secured))
        }))
    }

    fn trusting(port: u16, dir: &Path, certificate: Option<&str>) -> EmailConfig {
        let mut config = config(port);
        config.starttls = true;
        config.ca_file = certificate.map(|pem| {
            let path = dir.join("bridge.pem");
            std::fs::write(&path, pem).unwrap();
            path
        });
        config
    }

    #[test]
    fn trusts_the_certificate_named_by_ca_file() {
        let dir = tempfile::tempdir().unwrap();
        let (certificate, key) = bridge_certificate();
        let server = server(&certificate, &key);

        let config = trusting(server.port, dir.path(), Some(&certificate));
        notifier(&config).send(&hello()).unwrap();

        let commands = server.commands();
        let position = |c: &str| commands.iter().position(|x| x == c).unwrap();
        assert!(position("STARTTLS") < position("AUTH"), "{commands:?}");
        assert!(commands.contains(&"DATA".to_owned()), "{commands:?}");
    }

    #[test]
    fn refuses_a_certificate_it_was_not_told_to_trust_before_logging_in() {
        let dir = tempfile::tempdir().unwrap();
        let (certificate, key) = bridge_certificate();
        let (other, _) = bridge_certificate();
        for trusted in [None, Some(other.as_str())] {
            let server = server(&certificate, &key);

            let config = trusting(server.port, dir.path(), trusted);
            notifier(&config).send(&hello()).unwrap_err();

            assert!(!server.commands().contains(&"AUTH".to_owned()));
        }
    }
}
