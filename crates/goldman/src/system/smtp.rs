//! SMTP as an injected dependency. The notifier builds the message and the settings;
//! an [`SmtpClient`] holds the conversation with the server. Unit tests read what was
//! handed over; the real client ([`LettreSmtp`]) is tested against a stand-in server.

use std::fmt;
use std::time::Duration;

use lettre::SmtpTransport;
use lettre::Transport as _;
use lettre::address::{Address, Envelope};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Certificate, CertificateStore, Tls, TlsParameters};

/// How to reach the server and log in.
#[derive(Clone, PartialEq, Eq)]
pub struct SmtpSettings {
    pub host: String,
    pub port: u16,
    pub tls: SmtpTls,
    pub username: String,
    pub password: String,
    pub timeout: Duration,
}

impl fmt::Debug for SmtpSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpSettings")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmtpTls {
    /// Plain text; for a server on the same machine.
    None,
    /// STARTTLS is required. With `ca_pem`, only that certificate is trusted (and not
    /// the system's), because Proton Bridge serves a certificate of its own.
    Required { ca_pem: Option<String> },
}

/// Talks to an SMTP server. Errors are the words to show, with their causes.
pub trait SmtpClient: Send + Sync {
    /// Connects, starts TLS, and logs in without sending anything. `Ok(false)` is a
    /// server that did not answer.
    fn check(&self, settings: &SmtpSettings) -> Result<bool, String>;

    /// Sends `message` (the formatted email) from `from` to every address in `to`.
    fn send(
        &self,
        settings: &SmtpSettings,
        from: Option<&str>,
        to: &[String],
        message: &[u8],
    ) -> Result<(), String>;
}

/// The real client, over `lettre`.
#[derive(Clone, Copy, Debug, Default)]
pub struct LettreSmtp;

impl LettreSmtp {
    fn transport(settings: &SmtpSettings) -> Result<SmtpTransport, String> {
        let tls = match &settings.tls {
            SmtpTls::None => Tls::None,
            SmtpTls::Required { ca_pem } => {
                let mut parameters = TlsParameters::builder(settings.host.clone());
                if let Some(pem) = ca_pem {
                    let certificate =
                        Certificate::from_pem(pem.as_bytes()).map_err(|e| describe(&e))?;
                    parameters = parameters
                        .certificate_store(CertificateStore::None)
                        .add_root_certificate(certificate);
                }
                Tls::Required(parameters.build().map_err(|e| describe(&e))?)
            }
        };
        Ok(SmtpTransport::builder_dangerous(settings.host.as_str())
            .port(settings.port)
            .tls(tls)
            .credentials(Credentials::new(
                settings.username.clone(),
                settings.password.clone(),
            ))
            .timeout(Some(settings.timeout))
            .build())
    }
}

impl SmtpClient for LettreSmtp {
    fn check(&self, settings: &SmtpSettings) -> Result<bool, String> {
        Self::transport(settings)?
            .test_connection()
            .map_err(|e| describe(&e))
    }

    fn send(
        &self,
        settings: &SmtpSettings,
        from: Option<&str>,
        to: &[String],
        message: &[u8],
    ) -> Result<(), String> {
        let address = |text: &str| {
            text.parse::<Address>()
                .map_err(|e| format!("{text:?} is not an email address: {e}"))
        };
        let envelope = Envelope::new(
            from.map(address).transpose()?,
            to.iter()
                .map(|text| address(text))
                .collect::<Result<Vec<_>, _>>()?,
        )
        .map_err(|e| describe(&e))?;
        Self::transport(settings)?
            .send_raw(&envelope, message)
            .map(drop)
            .map_err(|e| describe(&e))
    }
}

/// An error with its causes: lettre's own message often names only the stage.
fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text = format!("{text}: {cause_text}");
        }
        source = cause.source();
    }
    text
}
