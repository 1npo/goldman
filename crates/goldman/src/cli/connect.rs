//! `goldman connect [URL]`: find the server, have the user confirm its certificate's
//! fingerprint, check a device token against it, and save both.

use super::Ctx;
use crate::client::Client;
use crate::config;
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
        Some(url) => normalize(url)?,
        None => choose(ctx)?,
    };
    let fingerprint = ctx.system.remote.probe(&url)?;
    ctx.print(&format!(
        "The server at {url} presents a certificate with this SHA-256 fingerprint:\n  \
         {fingerprint}\n\
         Check that it matches the fingerprint goldman server printed when it started.\n"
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
    save(ctx, &config, &url, &fingerprint, &token)?;
    ctx.print(&format!(
        "Connected to {url} as '{}' (server goldman {}, API v{}).\n",
        about.device, about.app_version, about.api_version
    ));
    if let Some(notice) = client.take_notice() {
        let _ = writeln!(ctx.console.stderr, "{notice}");
    }
    Ok(())
}

/// Writes `[client]` into the config file and the token into `client-token`.
fn save(
    ctx: &Ctx<'_, '_>,
    config: &config::Config,
    url: &str,
    fingerprint: &str,
    token: &str,
) -> Result<()> {
    let fs = ctx.system.fs;
    let failed = |path: &std::path::Path, e: &std::io::Error| {
        Error::Config(format!("Cannot write {}: {e}", path.display()))
    };
    let text = match fs.read_to_string(&config.file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(Error::Config(format!(
                "Cannot read config file {}: {e}",
                config.file.display()
            )));
        }
    };
    let updated = config::client::set_server(&text, url, fingerprint)?;
    if let Some(dir) = config.file.parent() {
        fs.create_private_dir(dir).map_err(|e| failed(dir, &e))?;
    }
    let token_path = config::client::token_path(config);
    fs.write_private(&token_path, format!("{token}\n").as_bytes())
        .map_err(|e| failed(&token_path, &e))?;
    fs.write_private(&config.file, updated.as_bytes())
        .map_err(|e| failed(&config.file, &e))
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

/// `https://host:port` from what the user typed: the scheme and the port are
/// optional, a trailing `/` is dropped.
fn normalize(input: &str) -> Result<String> {
    let input = input.trim().trim_end_matches('/');
    let with_scheme = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let mut url = reqwest::Url::parse(&with_scheme)
        .ok()
        .filter(|u| u.scheme() == "https" && u.host_str().is_some() && u.path() == "/")
        .ok_or_else(|| {
            Error::Client(format!(
                "Not a server URL: {input} (expected https://HOST:PORT)"
            ))
        })?;
    // `Url` hides an explicit :443, the scheme's default; only add the default
    // goldman port when none was typed.
    if url.port().is_none() && !with_scheme.ends_with(":443") {
        let _ = url.set_port(Some(DEFAULT_PORT));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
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
