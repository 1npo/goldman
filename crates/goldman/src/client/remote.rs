//! Reaching a server one isn't yet paired with, and ending the pairing left behind when
//! another takes over. `goldman connect` and the app's Connect page both go through here.

use std::time::Duration;

use super::{Client, Leftover, PinnedTransport, TokenCommands, Transport, reason};
use crate::config::client::Saved;
use crate::error::Result;
use crate::mdns::Found;

/// How the command line and the app reach a server: in production over TLS and
/// multicast DNS; in unit tests, the router in-process.
pub trait Remote {
    /// A transport to the server at `url` that trusts only the certificate with the
    /// SHA-256 fingerprint `pin`.
    fn transport(&self, url: &str, pin: &str) -> Result<Box<dyn Transport>>;
    /// The SHA-256 fingerprint of the certificate the server at `url` presents.
    fn probe(&self, url: &str) -> Result<String>;
    /// The servers that answer on the LAN.
    fn browse(&self) -> Result<Vec<Found>>;
}

/// The real network, for the program named (`cli` or `app`).
pub struct NetworkRemote(pub &'static str);

/// How long `connect` listens for servers on the LAN.
const BROWSE_WAIT: Duration = Duration::from_secs(3);

impl Remote for NetworkRemote {
    fn transport(&self, url: &str, pin: &str) -> Result<Box<dyn Transport>> {
        Ok(Box::new(PinnedTransport::for_program(url, pin, self.0)?))
    }

    fn probe(&self, url: &str) -> Result<String> {
        crate::client::probe(url)
    }

    fn browse(&self) -> Result<Vec<Found>> {
        crate::mdns::browse(BROWSE_WAIT)
    }
}

/// Deletes the token `previous` holds, once `token` has replaced it, on the server that
/// issued it. That is at `url`, the new address, when its certificate (`fingerprint`) is
/// the same: the server moved. Answers what to tell the user when that failed. The same
/// token entered again is kept.
pub fn retire(
    remote: &dyn Remote,
    previous: Option<Saved>,
    url: &str,
    fingerprint: &str,
    token: &str,
) -> Option<Leftover> {
    let previous = previous?;
    let at = if previous.fingerprint.eq_ignore_ascii_case(fingerprint) {
        url.to_owned()
    } else {
        previous.url
    };
    let deleted = previous.token.and_then(|old| {
        if old == token {
            return Ok(());
        }
        let transport = remote.transport(&at, &previous.fingerprint)?;
        Client::new(transport, old).delete_own_token()
    });
    let why = deleted.err()?.to_string();
    let identity = previous.identity.as_ref();
    Some(Leftover {
        reason: reason(&why, &at),
        version: identity.map(|i| i.version.clone()),
        commands: TokenCommands::for_device(identity.map(|i| i.device.as_str())),
        url: at,
    })
}
