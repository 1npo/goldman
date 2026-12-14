//! Pub/Sub, where the relay queues Plaid's webhooks: the [`MessageSource`] trait and
//! [`PubSubClient`], its implementation over the REST API.
//!
//! Only unary calls (pull, acknowledge, modify the ack deadline), never a streaming
//! lease, so the caller alone decides when a message is acknowledged.
//!
//! Credentials come from `GCP_HOME_KEY` (the `goldman-home` service-account key),
//! else Application Default Credentials. The project is the key's, or ADC's;
//! `config.toml` holds no project id.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use google_cloud_auth::credentials::{self, AccessTokenCredentials, service_account};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::Env;
use crate::error::{Error, Result};
use crate::secrets::{Secret, redact};
use crate::system::{HttpRequest, HttpTransport, NetworkError, ReqwestTransport, reason};

const BASE_URL: &str = "https://pubsub.googleapis.com";
const SCOPE: &str = "https://www.googleapis.com/auth/pubsub";
const CONSUME: &str = "pubsub.subscriptions.consume";
/// For every call but pull, whose caller says how long to wait.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// One message from the queue. `ack_id` acknowledges it; `data` is the webhook's JSON
/// body as the relay received it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InboundMessage {
    pub ack_id: String,
    pub data: Vec<u8>,
    pub attributes: BTreeMap<String, String>,
    pub message_id: Option<String>,
    /// How many times it has been delivered, when the subscription counts that.
    pub delivery_attempt: Option<u32>,
}

/// The queue could not be reached or refused a call. `transient` is true when the
/// same call may succeed later.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{message}")]
pub struct SourceError {
    pub message: String,
    pub transient: bool,
}

/// A queue of webhook messages with explicit acknowledgement.
pub trait MessageSource {
    /// What it reads from, for messages and logs.
    fn describe(&self) -> &str;

    /// Fails unless the queue exists and may be read. Takes no message.
    fn check(&self) -> Result<(), SourceError>;

    /// Up to `max` messages, waiting at most about `timeout` for the first. Empty
    /// means nothing arrived.
    fn pull(&self, max: u32, timeout: Duration) -> Result<Vec<InboundMessage>, SourceError>;

    fn ack(&self, ack_ids: &[&str]) -> Result<(), SourceError>;

    /// Gives each message `seconds` more before it is redelivered; 0 hands it back
    /// at once.
    fn extend(&self, ack_ids: &[&str], seconds: u32) -> Result<(), SourceError>;
}

/// [`MessageSource`] over Pub/Sub. Blocking: async callers run it on a blocking
/// thread.
pub struct PubSubClient {
    http: Arc<dyn HttpTransport>,
    base_url: String,
    path: String,
    credentials: AccessTokenCredentials,
    /// Drives the credential library, which is async and refreshes in the background.
    runtime: tokio::runtime::Runtime,
}

/// What a call failed with, before it is worded.
struct Failure {
    status: String,
    detail: String,
    code: Option<u16>,
    transient: bool,
    timed_out: bool,
}

impl PubSubClient {
    /// A client for `subscription` in the project of the credentials: `key` (the
    /// value of `GCP_HOME_KEY`) when given, else Application Default Credentials.
    pub fn new(subscription: &str, key: Option<&Secret>, env: &Env) -> Result<Self> {
        Self::with_transport(
            subscription,
            key,
            env,
            Arc::new(ReqwestTransport::new(None)),
        )
    }

    /// Like [`PubSubClient::new`], but sends its requests through `http` (a fake, in
    /// unit tests). The credentials are still the real ones; signing a token from a
    /// key needs no network.
    pub fn with_transport(
        subscription: &str,
        key: Option<&Secret>,
        env: &Env,
        http: Arc<dyn HttpTransport>,
    ) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| Error::Config(format!("Cannot start the Google Cloud client: {e}")))?;
        let guard = runtime.enter();
        let (credentials, project) = match key {
            Some(key) => from_key(key)?,
            None => default_credentials(env)?,
        };
        drop(guard);
        Ok(Self {
            http,
            base_url: BASE_URL.to_owned(),
            path: format!("projects/{project}/subscriptions/{subscription}"),
            credentials,
            runtime,
        })
    }

    /// Sends requests to `url` instead of Google's host (for tests).
    #[must_use]
    pub fn with_base_url(mut self, url: &str) -> Self {
        url.trim_end_matches('/').clone_into(&mut self.base_url);
        self
    }

    fn call(&self, method: &str, body: &Value, timeout: Duration) -> Result<Value, Failure> {
        let token = self
            .runtime
            .block_on(self.credentials.access_token())
            .map_err(|e| Failure {
                status: "credentials".to_owned(),
                detail: e.to_string(),
                code: None,
                transient: e.is_transient(),
                timed_out: false,
            })?;
        let network = |e: NetworkError| {
            let kind = if e.connect {
                "could not connect"
            } else if e.timed_out {
                "timed out"
            } else {
                "the connection failed"
            };
            Failure {
                status: "network error".to_owned(),
                detail: kind.to_owned(),
                code: None,
                transient: true,
                timed_out: e.timed_out && !e.connect,
            }
        };
        let request =
            HttpRequest::post_json(format!("{}/v1/{}:{method}", self.base_url, self.path), body)
                .bearer(&token.token)
                .timeout(timeout);
        let response = self.http.post(&request).map_err(network)?;
        let code = response.status;
        let parsed: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
        if !response.is_success() {
            let field = |name: &str| parsed["error"][name].as_str().map(str::to_owned);
            return Err(Failure {
                status: field("status").unwrap_or_else(|| format!("HTTP {code}")),
                detail: field("message")
                    .or_else(|| reason(code).map(str::to_owned))
                    .unwrap_or_default(),
                code: Some(code),
                transient: matches!(code, 409 | 429 | 499 | 500..),
                timed_out: code == 504,
            });
        }
        Ok(parsed)
    }

    fn error(&self, verb: &str, failure: &Failure) -> SourceError {
        let mut message = format!(
            "Pub/Sub {verb} on {} failed: {}: {}",
            self.path, failure.status, failure.detail
        );
        if failure.code == Some(403) {
            message.push_str(
                ". Check that the credentials are goldman-home and that it has \
                 roles/pubsub.subscriber on the subscription",
            );
        }
        SourceError {
            message: redact(&message),
            transient: failure.transient,
        }
    }

    fn unexpected(&self, verb: &str) -> SourceError {
        SourceError {
            message: format!(
                "Pub/Sub {verb} on {} failed: the response was not what goldman expects",
                self.path
            ),
            transient: true,
        }
    }
}

impl MessageSource for PubSubClient {
    fn describe(&self) -> &str {
        &self.path
    }

    /// Uses `testIamPermissions` alone: it needs no permission of its own and fails
    /// for a missing subscription. Reading the subscription would need a permission
    /// that `goldman-home` (subscriber only) lacks.
    fn check(&self) -> Result<(), SourceError> {
        let body = json!({"permissions": [CONSUME]});
        let granted = self
            .call("testIamPermissions", &body, CALL_TIMEOUT)
            .map_err(|f| self.error("check", &f))?;
        let may_consume = granted["permissions"]
            .as_array()
            .is_some_and(|p| p.iter().any(|v| v == CONSUME));
        if may_consume {
            return Ok(());
        }
        Err(SourceError {
            message: format!(
                "The credentials may not pull {} (missing {CONSUME}). Grant \
                 roles/pubsub.subscriber on the subscription to goldman-home",
                self.path
            ),
            transient: false,
        })
    }

    fn pull(&self, max: u32, timeout: Duration) -> Result<Vec<InboundMessage>, SourceError> {
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct Response {
            received_messages: Vec<Received>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Received {
            ack_id: String,
            message: Message,
            #[serde(default)]
            delivery_attempt: u32,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        // The API's own field names.
        #[allow(clippy::struct_field_names)]
        struct Message {
            #[serde(default)]
            data: String,
            #[serde(default)]
            attributes: BTreeMap<String, String>,
            message_id: Option<String>,
        }

        let response = match self.call("pull", &json!({"maxMessages": max}), timeout) {
            Ok(response) => response,
            // The server holds the request while the queue is empty.
            Err(failure) if failure.timed_out => return Ok(Vec::new()),
            Err(failure) => return Err(self.error("pull", &failure)),
        };
        let response = Response::deserialize(response).map_err(|_| self.unexpected("pull"))?;
        response
            .received_messages
            .into_iter()
            .map(|r| {
                Ok(InboundMessage {
                    ack_id: r.ack_id,
                    data: STANDARD
                        .decode(r.message.data)
                        .map_err(|_| self.unexpected("pull"))?,
                    attributes: r.message.attributes,
                    message_id: r.message.message_id.filter(|id| !id.is_empty()),
                    delivery_attempt: (r.delivery_attempt > 0).then_some(r.delivery_attempt),
                })
            })
            .collect()
    }

    fn ack(&self, ack_ids: &[&str]) -> Result<(), SourceError> {
        if ack_ids.is_empty() {
            return Ok(());
        }
        self.call("acknowledge", &json!({"ackIds": ack_ids}), CALL_TIMEOUT)
            .map(drop)
            .map_err(|f| self.error("acknowledge", &f))
    }

    fn extend(&self, ack_ids: &[&str], seconds: u32) -> Result<(), SourceError> {
        if ack_ids.is_empty() {
            return Ok(());
        }
        let body = json!({"ackIds": ack_ids, "ackDeadlineSeconds": seconds});
        self.call("modifyAckDeadline", &body, CALL_TIMEOUT)
            .map(drop)
            .map_err(|f| self.error("modifyAckDeadline", &f))
    }
}

// --- Credentials -------------------------------------------------------------------

/// Credentials and project from a service-account key. No message holds the key.
fn from_key(key: &Secret) -> Result<(AccessTokenCredentials, String)> {
    let refuse = |message: &str| Error::Secret(message.to_owned());
    let info: Value = serde_json::from_str(key.expose())
        .map_err(|_| refuse("GCP_HOME_KEY is not JSON; it must hold a service-account key file"))?;
    if !info.is_object() {
        return Err(refuse(
            "GCP_HOME_KEY must hold a service-account key object",
        ));
    }
    let project = info["project_id"]
        .as_str()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| refuse("The key in GCP_HOME_KEY has no project_id"))?
        .to_owned();
    if let Some(private_key) = info["private_key"].as_str() {
        // Registers it for redaction.
        drop(Secret::new(private_key.to_owned()));
    }
    let credentials = service_account::Builder::new(info)
        .with_access_specifier(service_account::AccessSpecifier::from_scopes([SCOPE]))
        .build_access_token_credentials()
        .map_err(|_| refuse("GCP_HOME_KEY is not a usable service-account key"))?;
    Ok((credentials, project))
}

/// Where gcloud keeps its files.
fn gcloud_dir(env: &Env) -> Option<PathBuf> {
    if let Some(dir) = env.get("CLOUDSDK_CONFIG") {
        return Some(dir.into());
    }
    if cfg!(windows) {
        env.get("APPDATA").map(|d| PathBuf::from(d).join("gcloud"))
    } else {
        env.get("HOME")
            .map(|d| PathBuf::from(d).join(".config/gcloud"))
    }
}

/// The project Application Default Credentials go with: `GOOGLE_CLOUD_PROJECT`, the
/// credential file's, or gcloud's configured one.
fn default_project(env: &Env) -> Option<String> {
    if let Some(project) = env
        .get("GOOGLE_CLOUD_PROJECT")
        .or_else(|| env.get("GCLOUD_PROJECT"))
    {
        return Some(project.to_owned());
    }
    let dir = gcloud_dir(env);
    let file = env
        .get("GOOGLE_APPLICATION_CREDENTIALS")
        .map(PathBuf::from)
        .or_else(|| {
            dir.as_ref()
                .map(|d| d.join("application_default_credentials.json"))
        });
    let from_file = file
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|info| {
            info["project_id"]
                .as_str()
                .or_else(|| info["quota_project_id"].as_str())
                .map(str::to_owned)
        });
    from_file.or_else(|| {
        let dir = dir?;
        let active = std::fs::read_to_string(dir.join("active_config"))
            .map_or_else(|_| "default".to_owned(), |name| name.trim().to_owned());
        let config =
            std::fs::read_to_string(dir.join(format!("configurations/config_{active}"))).ok()?;
        config.lines().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name.trim() == "project").then(|| value.trim().to_owned())
        })
    })
}

fn default_credentials(env: &Env) -> Result<(AccessTokenCredentials, String)> {
    let credentials = credentials::Builder::default()
        .with_scopes([SCOPE])
        .build_access_token_credentials()
        .map_err(|_| {
            Error::Config(
                "No Google Cloud credentials. Set GCP_HOME_KEY to the goldman-home \
                 service-account key, or set up Application Default Credentials."
                    .to_owned(),
            )
        })?;
    let project = default_project(env).ok_or_else(|| {
        Error::Config(
            "Application Default Credentials name no project. Set GCP_HOME_KEY to the \
             goldman-home key (it names its project), or set GOOGLE_CLOUD_PROJECT."
                .to_owned(),
        )
    })?;
    Ok((credentials, project))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_project_comes_from_the_environment_the_file_or_gcloud() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = Env::default();
        env.set("CLOUDSDK_CONFIG", dir.path().to_str().unwrap());
        assert_eq!(default_project(&env), None);

        let configurations = dir.path().join("configurations");
        std::fs::create_dir(&configurations).unwrap();
        std::fs::write(
            configurations.join("config_default"),
            "[core]\nproject = from-gcloud\n",
        )
        .unwrap();
        assert_eq!(default_project(&env).as_deref(), Some("from-gcloud"));

        std::fs::write(
            dir.path().join("application_default_credentials.json"),
            r#"{"type": "authorized_user", "quota_project_id": "from-file"}"#,
        )
        .unwrap();
        assert_eq!(default_project(&env).as_deref(), Some("from-file"));

        env.set("GOOGLE_CLOUD_PROJECT", "from-env");
        assert_eq!(default_project(&env).as_deref(), Some("from-env"));
    }
}
