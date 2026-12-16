//! An SMTP client that keeps what it was handed instead of talking to a server. The
//! loopback server in `tests/harness/fake_smtp.rs` is for the integration tests, which
//! check the conversation itself.

use std::sync::Mutex;

use goldman::system::{SmtpClient, SmtpSettings};

/// One email as the client received it.
#[derive(Clone, Debug)]
pub struct Sent {
    pub settings: SmtpSettings,
    pub from: Option<String>,
    pub to: Vec<String>,
    /// The formatted email: headers, then the parts.
    pub message: String,
}

pub struct MemoryMail {
    state: Mutex<State>,
}

struct State {
    sent: Vec<Sent>,
    checked: Vec<SmtpSettings>,
    failure: Option<String>,
    answers: bool,
}

impl MemoryMail {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                sent: Vec::new(),
                checked: Vec::new(),
                failure: None,
                answers: true,
            }),
        }
    }

    /// Every later call fails with `message`.
    pub fn fail_with(&self, message: &str) {
        self.state.lock().unwrap().failure = Some(message.to_owned());
    }

    /// Whether the server answers a check (`true` unless told otherwise).
    pub fn answers(&self, answers: bool) {
        self.state.lock().unwrap().answers = answers;
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.state.lock().unwrap().sent.clone()
    }

    pub fn checked(&self) -> Vec<SmtpSettings> {
        self.state.lock().unwrap().checked.clone()
    }
}

impl SmtpClient for MemoryMail {
    fn check(&self, settings: &SmtpSettings) -> Result<bool, String> {
        let mut state = self.state.lock().unwrap();
        state.checked.push(settings.clone());
        match &state.failure {
            Some(message) => Err(message.clone()),
            None => Ok(state.answers),
        }
    }

    fn send(
        &self,
        settings: &SmtpSettings,
        from: Option<&str>,
        to: &[String],
        message: &[u8],
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if let Some(message) = &state.failure {
            return Err(message.clone());
        }
        state.sent.push(Sent {
            settings: settings.clone(),
            from: from.map(str::to_owned),
            to: to.to_vec(),
            message: String::from_utf8_lossy(message).into_owned(),
        });
        Ok(())
    }
}
