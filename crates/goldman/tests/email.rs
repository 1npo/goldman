//! The notifications' keys, and sending them through a stand-in SMTP server.

#[path = "support/fake_smtp.rs"]
mod fake_smtp;
mod support;

use std::path::PathBuf;

use fake_smtp::FakeSmtp;
use goldman::config::EmailConfig;
use goldman::domain::alerts::{Alert, ThresholdAlert};
use goldman::domain::notify::{Notification, Notifier};
use goldman::domain::{Budget, Category, ItemStatus, Money, Period, PeriodKind, SentLogKey};
use goldman::secrets::Secret;
use goldman::services::email::{SmtpNotifier, item_status_key, render_alert, render_item_status};
use jiff::civil::Weekday;
use support::*;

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

#[test]
fn a_missing_ca_file_is_an_error_that_names_it() {
    let server = FakeSmtp::start();
    let mut config = config(server.port);
    config.starttls = true;
    config.ca_file = Some(PathBuf::from("/no/such/bridge.pem"));

    let error = notifier(&config).send(&hello()).unwrap_err().to_string();

    assert!(error.contains("bridge.pem"), "{error}");
}

#[test]
fn unfinished_email_settings_say_what_to_set() {
    let mut config = config(25);
    config.host = None;
    config.to = Vec::new();

    let error = SmtpNotifier::new(&config, Secret::new("pw".to_owned()))
        .err()
        .unwrap();

    assert_eq!(
        error.to_string(),
        "Email is not configured: set host, to under [email] in config.toml"
    );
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

// --- Keys ------------------------------------------------------------------------------

#[test]
fn an_alert_notification_carries_the_alerts_keys() {
    let alert = Alert::Threshold(ThresholdAlert {
        category: Category {
            id: 3,
            ..Category::new("groceries")
        },
        budget: Budget {
            id: 1,
            category_id: 3,
            period_kind: PeriodKind::Month,
            cap: Some(Money::usd(60000)),
            effective_from: day(2026, 1, 1),
            thresholds: None,
        },
        period: Period::containing(PeriodKind::Month, day(2026, 11, 20), Weekday::Monday),
        spent: Money::usd(49200),
        crossed: vec![0.5, 0.8],
        transaction: None,
    });

    let notification = render_alert(&alert);

    assert_eq!(notification.key, alert.key());
    assert_eq!(notification.covers, alert.covers());
    assert_eq!(notification.subject, "groceries at 82% of $600 (2026-11)");
    assert!(!notification.text.contains("Latest charge"));
}

#[test]
fn an_item_status_email_is_keyed_by_item_status_and_day() {
    let on = day(2026, 11, 22);

    let notification =
        render_item_status("Chase", "item-1", ItemStatus::PendingDisconnect, None, on).unwrap();

    assert_eq!(
        notification.key,
        SentLogKey {
            period_start: Some(on),
            subject_id: Some("item-1:pending_disconnect".to_owned()),
            ..SentLogKey::new("item_status")
        }
    );
    assert_eq!(
        notification.key,
        item_status_key("item-1", ItemStatus::PendingDisconnect, on)
    );
}

#[test]
fn a_healthy_item_has_no_email() {
    let none = render_item_status("Chase", "item-1", ItemStatus::Ok, None, day(2026, 11, 22));

    assert!(none.is_none());
}
