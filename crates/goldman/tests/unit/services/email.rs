//! The email notifier over a fake SMTP client and an in-memory filesystem: the message and
//! envelope it builds, the settings it passes on, the CA file it reads, and how it words
//! failures. The conversation with a real server is tested in `tests/integration/email.rs`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use goldman::config::EmailConfig;
use goldman::domain::alerts::{Alert, ThresholdAlert};
use goldman::domain::notify::{Notification, Notifier};
use goldman::domain::{Budget, Category, ItemStatus, Money, Period, PeriodKind, SentLogKey};
use goldman::secrets::Secret;
use goldman::services::email::{SmtpNotifier, item_status_key, render_alert, render_item_status};
use goldman::system::SmtpTls;
use jiff::civil::Weekday;

use crate::fakes::MemFs;
use crate::fakes::smtp::MemoryMail;
use crate::support::*;

const PASSWORD: &str = "hunter2-secret";
const CA_FILE: &str = "/etc/bridge.pem";

fn config() -> EmailConfig {
    EmailConfig {
        host: Some("mail.test".to_owned()),
        port: 1025,
        starttls: false,
        ca_file: None,
        username: Some("me@proton.me".to_owned()),
        from: Some("goldman@proton.me".to_owned()),
        to: vec!["me@proton.me".to_owned(), "you@proton.me".to_owned()],
    }
}

fn notifier(config: &EmailConfig, fs: &Arc<MemFs>, mail: &Arc<MemoryMail>) -> SmtpNotifier {
    SmtpNotifier::with_system(
        config,
        Secret::new(PASSWORD.to_owned()),
        fs.clone(),
        mail.clone(),
    )
    .unwrap()
}

fn rig(config: &EmailConfig) -> (SmtpNotifier, Arc<MemFs>, Arc<MemoryMail>) {
    let (fs, mail) = (Arc::new(MemFs::new()), Arc::new(MemoryMail::new()));
    (notifier(config, &fs, &mail), fs, mail)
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

mod sending {
    use super::*;

    #[test]
    fn the_email_goes_from_the_sender_to_every_recipient_in_both_parts() {
        let (notifier, _, mail) = rig(&config());

        notifier.send(&hello()).unwrap();

        let sent = mail.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].from.as_deref(), Some("goldman@proton.me"));
        assert_eq!(sent[0].to, ["me@proton.me", "you@proton.me"]);
        for expected in [
            "From: goldman@proton.me",
            "To: me@proton.me, you@proton.me",
            "Subject: Hello",
            "multipart/alternative",
            "text/plain",
            "plain body",
            "text/html",
            "<p>html body</p>",
        ] {
            assert!(
                sent[0].message.contains(expected),
                "no {expected:?} in {}",
                sent[0].message
            );
        }
    }

    #[test]
    fn the_server_and_the_login_come_from_the_settings() {
        let (notifier, _, mail) = rig(&config());

        notifier.send(&hello()).unwrap();

        let settings = &mail.sent()[0].settings;
        assert_eq!(settings.host, "mail.test");
        assert_eq!(settings.port, 1025);
        assert_eq!(settings.username, "me@proton.me");
        assert_eq!(settings.password, PASSWORD);
        assert_eq!(settings.timeout, Duration::from_secs(30));
        assert_eq!(settings.tls, SmtpTls::None);
    }

    #[test]
    fn starttls_names_the_one_certificate_to_trust() {
        let mut config = config();
        config.starttls = true;
        config.ca_file = Some(PathBuf::from(CA_FILE));
        let (notifier, fs, mail) = rig(&config);
        fs.put(CA_FILE, "-----BEGIN CERTIFICATE-----\nbridge\n");

        notifier.send(&hello()).unwrap();

        assert_eq!(
            mail.sent()[0].settings.tls,
            SmtpTls::Required {
                ca_pem: Some("-----BEGIN CERTIFICATE-----\nbridge\n".to_owned())
            }
        );
    }

    #[test]
    fn starttls_without_a_ca_file_trusts_the_system_store() {
        let mut config = config();
        config.starttls = true;
        let (notifier, _, mail) = rig(&config);

        notifier.send(&hello()).unwrap();

        assert_eq!(
            mail.sent()[0].settings.tls,
            SmtpTls::Required { ca_pem: None }
        );
    }

    #[test]
    fn a_ca_file_is_not_read_when_starttls_is_off() {
        let mut config = config();
        config.ca_file = Some(PathBuf::from(CA_FILE));
        let (notifier, _, mail) = rig(&config);

        notifier.send(&hello()).unwrap();

        assert_eq!(mail.sent()[0].settings.tls, SmtpTls::None);
    }

    #[test]
    fn a_missing_ca_file_is_an_error_that_names_it_and_nothing_is_sent() {
        let mut config = config();
        config.starttls = true;
        config.ca_file = Some(PathBuf::from("/no/such/bridge.pem"));
        let (notifier, _, mail) = rig(&config);

        let error = notifier.send(&hello()).unwrap_err().to_string();

        assert!(error.contains("/no/such/bridge.pem"), "{error}");
        assert!(
            error.starts_with("Could not send email via mail.test: "),
            "{error}"
        );
        assert!(mail.sent().is_empty());
    }

    #[test]
    fn a_recipient_that_is_not_an_address_is_an_error_without_connecting() {
        let mut config = config();
        config.to = vec!["not an address".to_owned()];
        let (notifier, _, mail) = rig(&config);

        let error = notifier.send(&hello()).unwrap_err().to_string();

        assert!(error.contains("is not an email address"), "{error}");
        assert!(mail.sent().is_empty());
    }

    #[test]
    fn a_server_error_names_the_server_and_never_the_password() {
        let (notifier, _, mail) = rig(&config());
        mail.fail_with(&format!("535 authentication failed for {PASSWORD}"));

        let error = notifier.send(&hello()).unwrap_err().to_string();

        assert!(
            error.starts_with("Could not send email via mail.test: "),
            "{error}"
        );
        assert!(error.contains("535 authentication failed"), "{error}");
        assert!(!error.contains(PASSWORD), "{error}");
    }
}

mod check {
    use super::*;

    #[test]
    fn it_logs_in_without_sending() {
        let (notifier, _, mail) = rig(&config());

        notifier.check().unwrap();

        assert_eq!(mail.checked().len(), 1);
        assert_eq!(mail.checked()[0].username, "me@proton.me");
        assert!(mail.sent().is_empty());
    }

    #[test]
    fn a_server_that_does_not_answer_is_an_error() {
        let (notifier, _, mail) = rig(&config());
        mail.answers(false);

        let error = notifier.check().unwrap_err().to_string();

        assert_eq!(
            error,
            "Could not reach mail.test: the server did not answer"
        );
    }

    #[test]
    fn a_failure_names_the_server_and_never_the_password() {
        let (notifier, _, mail) = rig(&config());
        mail.fail_with(&format!("bad login {PASSWORD}"));

        let error = notifier.check().unwrap_err().to_string();

        assert!(
            error.starts_with("Could not reach mail.test: bad login"),
            "{error}"
        );
        assert!(!error.contains(PASSWORD), "{error}");
    }
}

mod configuration {
    use super::*;

    #[test]
    fn unfinished_email_settings_say_what_to_set() {
        let mut config = config();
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
