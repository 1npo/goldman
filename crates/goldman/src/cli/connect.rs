//! `goldman connect [URL]`: find the server, have the user confirm its certificate's
//! fingerprint, check a device token against it, and save both. A token this machine had
//! before is then deleted on its server.

use super::{Ctx, Remote};
use crate::client::{Client, Leftover, TokenCommands, reason, server_url};
use crate::config;
use crate::config::client::{Identity, Saved};
use crate::error::{Error, Result};
use crate::server::DEFAULT_PORT;

#[derive(serde::Deserialize)]
struct About {
    app_version: String,
    api_version: u32,
    device: String,
}

pub(super) fn run(ctx: &mut Ctx<'_, '_>, url: Option<&str>) -> Result<()> {
    let config = ctx.config()?;
    let url = match url {
        Some(url) => server_url(url)?,
        None => choose(ctx)?,
    };
    let fingerprint = ctx.system.remote.probe(&url)?;
    ctx.print(&format!(
        "The server at {url} presents a certificate with this SHA-256 fingerprint:\n  \
         {fingerprint}\n\
         Check that it matches the one `goldman server fingerprint` prints on the server.\n"
    ));
    if !confirm(ctx, "Trust this server? [y/N]: ")? {
        return Err(Error::Client("Not connected.".to_owned()));
    }
    let token = if ctx.console.interactive {
        ctx.system
            .host
            .read_secret("Device token (from goldman server token add DEVICE on the server):")?
    } else {
        ask(
            ctx,
            "Device token (from goldman server token add DEVICE on the server): ",
        )?
    }
    .unwrap_or_default();
    if token.is_empty() {
        return Err(Error::Client("Not connected: no token given.".to_owned()));
    }
    let client = Client::new(
        ctx.system.remote.transport(&url, &fingerprint)?,
        token.clone(),
    );
    let about: About = client.get("/about").map_err(|e| match e {
        Error::Api { status: 401, .. } => Error::Client(
            "The server refused the token. Make one with goldman server token add DEVICE \
             on the server."
                .to_owned(),
        ),
        other => other,
    })?;
    let previous = config::client::saved(ctx.system.fs, &config);
    config::client::save_connection(ctx.system.fs, &config, &url, &fingerprint, &token)?;
    let identity = Identity {
        device: about.device.clone(),
        version: about.app_version.clone(),
    };
    if let Err(e) = config::client::save_identity(ctx.system.fs, &config, &token, &identity) {
        tracing::warn!("{e}");
    }
    ctx.print(&format!(
        "Connected to {url} as '{}' (server goldman {}, API v{}).\n",
        about.device, about.app_version, about.api_version
    ));
    if let Some(notice) = client.take_notice() {
        let _ = writeln!(ctx.console.stderr, "{notice}");
    }
    if let Some(left) = retire(ctx.system.remote, previous, &url, &fingerprint, &token) {
        let _ = write!(ctx.console.stderr, "{}", warning(&left));
    }
    Ok(())
}

/// Deletes the token `previous` holds, once `token` has replaced it, on the server that
/// issued it. That is at `url`, the new address, when its certificate (`fingerprint`) is
/// the same: the server moved. Answers what to tell the user when that failed. The same
/// token entered again is kept.
pub(crate) fn retire(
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

/// The app's "Change servers" warning, as text. The words are the same.
fn warning(left: &Leftover) -> String {
    let Leftover {
        url,
        version,
        reason,
        commands,
    } = left;
    let server = version
        .as_ref()
        .map_or_else(|| "goldman".to_owned(), |v| format!("goldman v{v}"));
    let list = commands
        .list
        .as_ref()
        .map_or_else(String::new, |list| format!("  {list}\n"));
    format!(
        "Error: Unable to delete the token on the {server} server at {url}.\n\
         Reason: {reason}\n\
         Warning: This device will remain paired on {url} until you revoke its token.\n\
         To revoke the old token\n\
         {list}  {}\n",
        commands.revoke
    )
}

/// The servers found on the LAN, or the one the user picks among several.
fn choose(ctx: &mut Ctx<'_, '_>) -> Result<String> {
    ctx.print("Looking for goldman servers on the LAN...\n");
    let found = ctx.system.remote.browse()?;
    match found.as_slice() {
        [] => Err(Error::Client(format!(
            "No goldman server answered on the LAN. Give its URL: \
             goldman connect https://HOST:{DEFAULT_PORT}"
        ))),
        [only] => {
            ctx.print(&format!("Found {} at {}\n", only.name, only.url));
            Ok(only.url.clone())
        }
        several => {
            for (i, server) in several.iter().enumerate() {
                ctx.print(&format!("{}. {} at {}\n", i + 1, server.name, server.url));
            }
            let answer = ask(ctx, &format!("Server [1-{}]: ", several.len()))?;
            answer
                .and_then(|a| a.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| several.get(i))
                .map(|s| s.url.clone())
                .ok_or_else(|| Error::Client("Not connected: no server chosen.".to_owned()))
        }
    }
}

/// Asks a yes/no question; anything but `y` or `yes` is no.
fn confirm(ctx: &mut Ctx<'_, '_>, prompt: &str) -> Result<bool> {
    let answer = ask(ctx, prompt)?.unwrap_or_default();
    Ok(matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes"))
}

/// Prints `prompt` and reads one line; `None` at the end of input.
fn ask(ctx: &mut Ctx<'_, '_>, prompt: &str) -> Result<Option<String>> {
    ctx.print(prompt);
    let _ = ctx.console.stdout.flush();
    let mut line = String::new();
    let read = ctx
        .console
        .stdin
        .read_line(&mut line)
        .map_err(|e| Error::Client(format!("Cannot read the answer: {e}")))?;
    Ok((read > 0).then(|| line.trim().to_owned()))
}
