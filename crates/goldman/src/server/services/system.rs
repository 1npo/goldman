//! The real [`Backend`] and Pub/Sub source, which resolve secrets as they are used.

use std::sync::Arc;
use std::time::Duration;

use super::Backend;
use crate::config::{Config, Env, Paths};
use crate::domain::classify::Classifier;
use crate::domain::notify::Notifier;
use crate::error::{Error, Result};
use crate::secrets::{GpgPass, SecretName, Secrets};
use crate::services::email::SmtpNotifier;
use crate::services::jev::JevClient;
use crate::services::plaid::{PlaidClient, PlaidSettings};
use crate::services::pubsub::{InboundMessage, MessageSource, PubSubClient, SourceError};
use crate::services::tokens::{TokenEntry, TokenStore};

/// Resolves secrets from the environment and the password store each time it is asked.
pub struct SystemBackend {
    config: Config,
    env: Env,
    paths: Paths,
}

impl SystemBackend {
    #[must_use]
    pub fn new(config: Config, env: Env) -> Self {
        let paths = Paths::from_env(&env);
        Self { config, env, paths }
    }

    fn secret(&self, name: SecretName) -> Result<crate::secrets::Secret> {
        let store = GpgPass::new(self.paths.password_store.clone(), &self.env);
        Secrets::new(&self.env, &self.config.secrets, &store).resolve(name)
    }
}

impl Backend for SystemBackend {
    type Plaid = PlaidClient;

    fn plaid(&self) -> Result<PlaidClient> {
        Ok(PlaidClient::new(
            PlaidSettings::from(&self.config.plaid),
            self.secret(SecretName::PlaidClientId)?,
            self.secret(SecretName::PlaidSecret)?,
        ))
    }

    fn entries(&self) -> Result<Vec<TokenEntry>> {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env)
            .items(self.config.plaid.environment)
    }

    fn all_entries(&self) -> Result<Vec<TokenEntry>> {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env).load()
    }

    fn save_entry(&self, entry: TokenEntry) -> Result<()> {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env).upsert(entry)
    }

    fn remove_entry(&self, item_id: &str) -> Result<()> {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env)
            .remove(item_id)
            .map(|_| ())
    }

    fn secret_set(&self, name: SecretName) -> bool {
        self.secret(name).is_ok()
    }

    fn token_location(&self) -> String {
        TokenStore::open(&self.config.token_entry, &self.paths, &self.env).location()
    }

    fn check_smtp(&self) -> Option<std::result::Result<String, String>> {
        let host = self.config.email.host.clone()?;
        let tried = self
            .secret(SecretName::SmtpPassword)
            .map_err(|e| e.to_string())
            .and_then(|password| {
                SmtpNotifier::new(&self.config.email, password).map_err(|e| e.to_string())
            })
            .and_then(|n| n.check().map_err(|e| e.to_string()))
            .map(|()| format!("logged in to {host}:{}", self.config.email.port));
        Some(tried)
    }

    fn check_pubsub(&self) -> Option<std::result::Result<String, String>> {
        self.secret(SecretName::GcpHomeKey).ok()?;
        let source = LazyPubSub::new(self.config.clone(), self.env.clone());
        Some(
            source
                .check()
                .map(|()| format!("{} exists and can be pulled", source.describe()))
                .map_err(|e| e.to_string()),
        )
    }

    fn classifier(&self) -> Option<Box<dyn Classifier>> {
        match self.secret(SecretName::TypesafeApiKey) {
            Ok(key) => Some(Box::new(JevClient::new(key))),
            Err(e) => {
                tracing::warn!("Classifying by rules only: {e}");
                None
            }
        }
    }

    fn notifier(&self) -> std::result::Result<Box<dyn Notifier>, String> {
        let password = self
            .secret(SecretName::SmtpPassword)
            .map_err(|e| e.to_string())?;
        SmtpNotifier::new(&self.config.email, password)
            .map(|n| Box::new(n) as Box<dyn Notifier>)
            .map_err(|e| e.to_string())
    }

    fn backup_database(&self, stamp: &str, keep: usize) -> Result<String> {
        let database = self.config.active_database();
        let folder = database
            .parent()
            .map_or_else(|| "backups".into(), |p| p.join("backups"));
        let (copy, deleted) = crate::storage::backup_into(&database, &folder, stamp, keep)?;
        Ok(format!(
            "Backed up to {}; deleted {} old cop{}",
            copy.display(),
            deleted.len(),
            if deleted.len() == 1 { "y" } else { "ies" }
        ))
    }

    fn pause(&self, how_long: Duration) {
        std::thread::sleep(how_long);
    }
}

/// Pub/Sub, connected on first use: the credentials may sit in a locked password store
/// when the server starts, and a failure to connect is one the loop retries.
pub struct LazyPubSub {
    config: Config,
    env: Env,
    paths: Paths,
    client: std::sync::Mutex<Option<Arc<PubSubClient>>>,
}

impl LazyPubSub {
    #[must_use]
    pub fn new(config: Config, env: Env) -> Self {
        let paths = Paths::from_env(&env);
        Self {
            config,
            env,
            paths,
            client: std::sync::Mutex::new(None),
        }
    }

    fn client(&self) -> std::result::Result<Arc<PubSubClient>, SourceError> {
        let mut slot = self
            .client
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(client) = &*slot {
            return Ok(Arc::clone(client));
        }
        let transient = |e: Error| SourceError {
            message: e.to_string(),
            transient: true,
        };
        let store = GpgPass::new(self.paths.password_store.clone(), &self.env);
        let secrets = Secrets::new(&self.env, &self.config.secrets, &store);
        // Without GCP_HOME_KEY the client uses Application Default Credentials.
        let key = match secrets.resolve(SecretName::GcpHomeKey) {
            Ok(key) => Some(key),
            Err(Error::Secret(m)) if m.contains("is not set") => None,
            Err(e) => return Err(transient(e)),
        };
        let client = Arc::new(
            PubSubClient::new(&self.config.pubsub.subscription, key.as_ref(), &self.env)
                .map_err(transient)?,
        );
        *slot = Some(Arc::clone(&client));
        Ok(client)
    }
}

impl MessageSource for LazyPubSub {
    fn describe(&self) -> &str {
        &self.config.pubsub.subscription
    }

    fn check(&self) -> std::result::Result<(), SourceError> {
        self.client()?.check()
    }

    fn pull(
        &self,
        max: u32,
        timeout: Duration,
    ) -> std::result::Result<Vec<InboundMessage>, SourceError> {
        self.client()?.pull(max, timeout)
    }

    fn ack(&self, ack_ids: &[&str]) -> std::result::Result<(), SourceError> {
        self.client()?.ack(ack_ids)
    }

    fn extend(&self, ack_ids: &[&str], seconds: u32) -> std::result::Result<(), SourceError> {
        self.client()?.extend(ack_ids, seconds)
    }
}
