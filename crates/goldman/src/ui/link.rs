//! Plaid Link in the app: one session at a time, from the link token to the saved
//! Item, run here so the Link window's page does no more than drive Plaid's script.
//!
//! The Link window loads Plaid's `link-initialize.js` from Plaid's CDN, which Plaid
//! requires, so that window holds code goldman doesn't ship. It may call only the
//! commands of this flow (`capabilities/link.json`), and each acts on the session the
//! main window opened: the Item being fixed, or the duplicates the server found. It
//! cannot read data, name another Item, or remove one.
//!
//! A session goes:
//! 1. [`LinkFlow::open`] (main window): a link token for a new Item, or for fixing one.
//! 2. [`LinkFlow::start`] (Link window): the token, to open Plaid Link with.
//! 3. [`LinkFlow::succeeded`]: a fixed Item is refreshed (update mode keeps its access
//!    token: the public token is never exchanged); a new one is exchanged and saved,
//!    unless it may duplicate an Item, when the user is [asked](Step::Ask) first.
//! 4. [`LinkFlow::choose`]: replace the duplicate, fix it instead (Link
//!    [again](Step::Reopen), in update mode), or cancel.
//! 5. [`Step::Done`], [`LinkFlow::exited`] or [`LinkFlow::cancel`] end the session.

use std::sync::Mutex;

use serde::Serialize;
use serde_json::{Value, json};

use super::bridge::{Bridge, UiError, UiResult};
use crate::client::Client;
use crate::server::services::{LinkResult, LinkedView};

/// The Link session, if one is open.
#[derive(Default)]
pub struct LinkFlow {
    session: Mutex<Option<Session>>,
}

struct Session {
    token: String,
    /// The Item being fixed (update mode); none links a new one.
    fixing: Option<String>,
    /// A new link waiting for the user's word on the Items it may duplicate.
    pending: Option<Pending>,
}

struct Pending {
    public_token: String,
    metadata: Value,
    duplicates: Vec<LinkedView>,
}

/// What the Link window opens Plaid Link with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Start {
    pub token: String,
    /// The Item being fixed, if this is update mode.
    pub fixing: Option<String>,
}

/// What the Link window does next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    /// The new link may hold the same accounts as `item_id`: ask whether to replace
    /// it, fix it instead, or cancel ([`LinkFlow::choose`]).
    Ask {
        item_id: String,
        institution_name: Option<String>,
    },
    /// Open Plaid Link again with this token (fixing the duplicate).
    Reopen { token: String },
    /// The session is over.
    Done(Finished),
}

/// How a session ended, for the main window to say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finished {
    /// `success`, `info` (nothing changed), or `error`, as the app's toasts.
    pub kind: &'static str,
    pub message: String,
    /// Things that went wrong after the link was saved.
    pub warnings: Vec<String>,
}

impl Finished {
    fn success(message: String, warnings: Vec<String>) -> Self {
        Self {
            kind: "success",
            message,
            warnings,
        }
    }

    /// Nothing was linked or changed.
    #[must_use]
    pub fn nothing_done() -> Self {
        Self {
            kind: "info",
            message: "Nothing was linked or changed.".to_owned(),
            warnings: Vec::new(),
        }
    }
}

#[derive(serde::Deserialize)]
struct Token {
    link_token: String,
}

#[derive(serde::Deserialize)]
struct Duplicates {
    duplicates: Vec<LinkedView>,
}

#[derive(serde::Deserialize)]
struct UpdateDone {
    warnings: Vec<String>,
}

fn no_session() -> UiError {
    UiError::new("invalid", "Link is not open.")
}

fn token(client: &Client, item_id: Option<&str>) -> UiResult<String> {
    let answer: Token = client.post("/link/token", &json!({ "item_id": item_id }))?;
    Ok(answer.link_token)
}

impl LinkFlow {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn session(&self) -> std::sync::MutexGuard<'_, Option<Session>> {
        self.session.lock().expect("link session lock")
    }

    /// Whether a session is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.session().is_some()
    }

    /// Opens a session: a link token for a new Item, or for fixing `item_id`.
    pub fn open(&self, bridge: &Bridge, item_id: Option<&str>) -> UiResult<Start> {
        if self.is_open() {
            return Err(UiError::new("invalid", "Link is already open."));
        }
        let client = bridge.client()?;
        let token = token(&client, item_id)?;
        let mut session = self.session();
        if session.is_some() {
            return Err(UiError::new("invalid", "Link is already open."));
        }
        *session = Some(Session {
            token: token.clone(),
            fixing: item_id.map(str::to_owned),
            pending: None,
        });
        Ok(Start {
            token,
            fixing: item_id.map(str::to_owned),
        })
    }

    /// The open session's token, for the Link window.
    pub fn start(&self) -> UiResult<Start> {
        let session = self.session();
        let session = session.as_ref().ok_or_else(no_session)?;
        Ok(Start {
            token: session.token.clone(),
            fixing: session.fixing.clone(),
        })
    }

    /// Plaid Link finished: saves what it linked or fixed, or asks about a duplicate.
    pub fn succeeded(
        &self,
        bridge: &Bridge,
        public_token: &str,
        metadata: Value,
    ) -> UiResult<Step> {
        let fixing = {
            let session = self.session();
            let session = session.as_ref().ok_or_else(no_session)?;
            if session.pending.is_some() {
                return Err(UiError::new(
                    "invalid",
                    "Choose what to do with the duplicate first.",
                ));
            }
            session.fixing.clone()
        };
        let client = bridge.client()?;
        if let Some(item_id) = fixing {
            let done: UpdateDone =
                client.post("/link/update-done", &json!({ "item_id": item_id }))?;
            return Ok(self.done(Finished::success(
                "The login is fixed.".to_owned(),
                done.warnings,
            )));
        }
        let found: Duplicates =
            client.post("/link/duplicates", &json!({ "metadata": metadata }))?;
        let Some(first) = found.duplicates.first() else {
            return self.exchange(&client, public_token, &metadata, &[]);
        };
        let ask = Step::Ask {
            item_id: first.item_id.clone(),
            institution_name: first.institution_name.clone(),
        };
        let mut session = self.session();
        let session = session.as_mut().ok_or_else(no_session)?;
        session.pending = Some(Pending {
            public_token: public_token.to_owned(),
            metadata,
            duplicates: found.duplicates,
        });
        Ok(ask)
    }

    /// The user's answer to [`Step::Ask`]: `replace`, `fix`, or `cancel`.
    pub fn choose(&self, bridge: &Bridge, choice: &str) -> UiResult<Step> {
        if !matches!(choice, "replace" | "fix" | "cancel") {
            return Err(UiError::new("invalid", format!("No such choice: {choice}")));
        }
        let pending = {
            let mut session = self.session();
            let session = session.as_mut().ok_or_else(no_session)?;
            session
                .pending
                .take()
                .ok_or_else(|| UiError::new("invalid", "There is no duplicate to decide on."))?
        };
        match choice {
            "replace" => {
                let replaces: Vec<String> = pending
                    .duplicates
                    .iter()
                    .map(|d| d.item_id.clone())
                    .collect();
                let client = bridge.client()?;
                self.exchange(&client, &pending.public_token, &pending.metadata, &replaces)
            }
            "fix" => {
                let item_id = pending.duplicates[0].item_id.clone();
                let client = bridge.client()?;
                let token = token(&client, Some(&item_id))?;
                let mut session = self.session();
                let session = session.as_mut().ok_or_else(no_session)?;
                session.token.clone_from(&token);
                session.fixing = Some(item_id);
                Ok(Step::Reopen { token })
            }
            _ => Ok(self.done(Finished::nothing_done())),
        }
    }

    /// Plaid Link closed without finishing, with Link's error if it stopped on one.
    pub fn exited(&self, error: Option<&Value>) -> Finished {
        let text = |key: &str| {
            error
                .and_then(|e| e.get(key))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        };
        let why = text("display_message")
            .or_else(|| text("error_message"))
            .or_else(|| text("error_code"));
        self.cancel();
        match why {
            Some(why) => Finished {
                kind: "error",
                message: format!("Link stopped: {why}"),
                warnings: Vec::new(),
            },
            None => Finished::nothing_done(),
        }
    }

    /// Ends the session (the Link window closed); true if one was open.
    pub fn cancel(&self) -> bool {
        self.session().take().is_some()
    }

    fn exchange(
        &self,
        client: &Client,
        public_token: &str,
        metadata: &Value,
        replaces: &[String],
    ) -> UiResult<Step> {
        let result: LinkResult = client.post(
            "/link/exchange",
            &json!({
                "public_token": public_token,
                "metadata": metadata,
                "replaces": replaces,
            }),
        )?;
        let name = result
            .institution_name
            .unwrap_or_else(|| "the account".to_owned());
        Ok(self.done(Finished::success(
            format!("Linked {name}."),
            result.warnings,
        )))
    }

    fn done(&self, finished: Finished) -> Step {
        self.cancel();
        Step::Done(finished)
    }
}
