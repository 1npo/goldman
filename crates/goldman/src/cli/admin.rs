//! `doctor`, `db shell`, and `db backup --download`: the commands that look at both
//! sides of the connection, or at the database itself.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use super::Ctx;
use super::output::table;
use crate::client::Client;
use crate::config::{self, PlaidEnvironment};
use crate::doctor::{self, Check, Status};
use crate::error::{Error, Result};
use crate::storage::QueryRows;

#[derive(serde::Deserialize)]
pub(super) struct PathAnswer {
    pub(super) path: PathBuf,
}

// --- doctor ----------------------------------------------------------------------------------

#[derive(Deserialize)]
struct About {
    app_version: String,
    api_version: u32,
    device: String,
}

#[derive(Deserialize)]
struct DoctorAnswer {
    checks: Vec<Check>,
}

/// `doctor`: the server's checks, then this client's (connection, device token,
/// versions). One line each; exit status 1 if any failed.
pub(super) fn doctor(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let mut checks = Vec::new();
    match (&config.client.url, &config.client.fingerprint) {
        (Some(url), Some(_)) => {
            if ctx.token(&config)?.is_some() {
                checks = both_sides(&ctx.client(&config)?, url);
            } else {
                checks.push(Check::new(
                    "device token",
                    Status::Fail,
                    format!(
                        "none in {} (run goldman connect)",
                        config::client::token_path(&config).display()
                    ),
                ));
            }
        }
        _ => checks.push(Check::new(
            "connection",
            Status::Fail,
            "this machine is not connected to a goldman server (run goldman connect)",
        )),
    }
    let text = checks.iter().fold(String::new(), |mut out, c| {
        let _ = writeln!(out, "{c}");
        out
    });
    ctx.print(&text);
    ctx.failed |= !doctor::all_passed(&checks);
    Ok(())
}

/// The server's checks, then the client's.
fn both_sides(client: &Client, url: &str) -> Vec<Check> {
    let about: About = match client.get("/about") {
        Ok(about) => about,
        Err(Error::Api {
            status: 401,
            message,
            ..
        }) => {
            return vec![Check::new(
                "device token",
                Status::Fail,
                format!("{message} (run goldman connect again)"),
            )];
        }
        Err(e) => return vec![Check::new("connection", Status::Fail, e.to_string())],
    };
    let mut checks = match client.get::<DoctorAnswer>("/doctor") {
        Ok(answer) => answer.checks,
        Err(e) => vec![Check::new("server checks", Status::Fail, e.to_string())],
    };
    checks.push(Check::new(
        "connection",
        Status::Ok,
        format!(
            "{url} answers as goldman {} (api v{})",
            about.app_version, about.api_version
        ),
    ));
    checks.push(Check::new(
        "device token",
        Status::Ok,
        format!("accepted as '{}'", about.device),
    ));
    checks.push(match client.take_notice() {
        Some(notice) => Check::new(
            "versions",
            Status::Warn,
            notice.trim_start_matches("note: ").to_owned(),
        ),
        None => Check::new(
            "versions",
            Status::Ok,
            format!("both run goldman {}", env!("CARGO_PKG_VERSION")),
        ),
    });
    checks
}

// --- db shell --------------------------------------------------------------------------------

/// `db shell`: on the server machine (its database is here), the `sqlite3` shell, read
/// and write, after migrating the databases. From a client, a read-only SQL prompt
/// whose queries the server runs.
pub(super) fn db_shell(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let database = config.active_database();
    if ctx.system.host.is_file(&database) {
        let all: Vec<_> = [PlaidEnvironment::Production, PlaidEnvironment::Sandbox]
            .into_iter()
            .map(|e| config.database_for(e))
            .collect();
        let status = ctx.system.host.sqlite_shell(&database, &all)?;
        ctx.failed |= status != 0;
        return Ok(());
    }
    let url = config.client.url.clone().unwrap_or_default();
    ctx.with_client(&config, |ctx, client| prompt(ctx, client, &url))
}

const SHELL_HELP: &str = "\
.help            This list
.quit            Leave (also .exit, or end of input)
.schema [TABLE]  The CREATE statements, or one table's
.tables          The tables and views
";

/// Reads statements (each ending with `;`) and dot commands until `.quit` or the
/// end of input, and prints each answer as a table.
fn prompt(ctx: &mut Ctx<'_, '_>, client: &Client, url: &str) -> Result<()> {
    let interactive = ctx.console.interactive;
    if interactive {
        ctx.print(&format!(
            "Read-only SQL, run by the server at {url}. End each statement with ;\n\
             Type .help for commands.\n"
        ));
    }
    let mut statement = String::new();
    let mut had_error = false;
    loop {
        if interactive {
            ctx.print(if statement.is_empty() {
                "goldman> "
            } else {
                "    ...> "
            });
            let _ = ctx.console.stdout.flush();
        }
        let mut line = String::new();
        let read = ctx.console.stdin.read_line(&mut line).unwrap_or(0);
        if read == 0 {
            if !statement.trim().is_empty() {
                had_error |= !run_sql(ctx, client, &statement)?;
            }
            if interactive {
                ctx.print("\n");
            }
            break;
        }
        let trimmed = line.trim();
        if statement.is_empty() && trimmed.starts_with('.') {
            match dot_command(ctx, client, trimmed)? {
                Some(ok) => had_error |= !ok,
                None => break,
            }
            continue;
        }
        if statement.is_empty() && trimmed.is_empty() {
            continue;
        }
        statement.push_str(&line);
        if trimmed.ends_with(';') {
            had_error |= !run_sql(ctx, client, &statement)?;
            statement.clear();
        }
    }
    ctx.failed |= had_error && !interactive;
    Ok(())
}

/// Runs a dot command: `Some(succeeded)`, or `None` to leave.
fn dot_command(ctx: &mut Ctx<'_, '_>, client: &Client, line: &str) -> Result<Option<bool>> {
    let mut words = line.split_whitespace();
    let command = words.next().unwrap_or_default();
    let argument = words.next();
    let sql = match command {
        ".quit" | ".exit" => return Ok(None),
        ".help" => {
            ctx.print(SHELL_HELP);
            return Ok(Some(true));
        }
        ".tables" => "SELECT name FROM sqlite_schema WHERE type IN ('table', 'view') \
                      AND name NOT LIKE 'sqlite_%' ORDER BY name"
            .to_owned(),
        ".schema" => {
            let only = argument.map_or_else(String::new, |table| {
                format!(" AND tbl_name = '{}'", table.replace('\'', "''"))
            });
            format!(
                "SELECT sql || ';' AS sql FROM sqlite_schema WHERE sql IS NOT NULL{only} \
                 ORDER BY tbl_name, type DESC, name"
            )
        }
        other => {
            let _ = writeln!(
                ctx.console.stderr,
                "Error: unknown command {other}; .help lists them"
            );
            return Ok(Some(false));
        }
    };
    let rows = match query(client, &sql)? {
        Ok(rows) => rows,
        Err(message) => {
            let _ = writeln!(ctx.console.stderr, "Error: {message}");
            return Ok(Some(false));
        }
    };
    let text = rows.rows.iter().fold(String::new(), |mut out, row| {
        let _ = writeln!(out, "{}", cell(row.first().unwrap_or(&Value::Null)));
        out
    });
    ctx.print(&text);
    Ok(Some(true))
}

/// The server's answer to `sql`, or the server's words for what is wrong with it.
fn query(client: &Client, sql: &str) -> Result<std::result::Result<QueryRows, String>> {
    match client.post::<QueryRows>("/db/query", &json!({"sql": sql})) {
        Ok(rows) => Ok(Ok(rows)),
        Err(Error::Api {
            status: 422,
            message,
            ..
        }) => Ok(Err(message)),
        Err(e) => Err(e),
    }
}

/// Runs one statement and prints its rows; false when the server refused it.
fn run_sql(ctx: &mut Ctx<'_, '_>, client: &Client, sql: &str) -> Result<bool> {
    let rows = match query(client, sql.trim())? {
        Ok(rows) => rows,
        Err(message) => {
            let _ = writeln!(ctx.console.stderr, "Error: {message}");
            return Ok(false);
        }
    };
    if !rows.rows.is_empty() {
        let headers: Vec<&str> = rows.columns.iter().map(String::as_str).collect();
        let cells: Vec<Vec<String>> = rows
            .rows
            .iter()
            .map(|row| row.iter().map(cell).collect())
            .collect();
        ctx.print(&table(&headers, &cells, &[]));
    }
    if rows.truncated {
        let _ = writeln!(
            ctx.console.stderr,
            "(only the first {} rows are shown)",
            rows.rows.len()
        );
    }
    Ok(true)
}

/// A value as the table shows it: NULL as nothing, text as itself.
fn cell(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

// --- db backup --download --------------------------------------------------------------------

/// Copies the server's database to `to` on this machine. Refuses to replace a file.
pub(super) fn check_download_target(ctx: &Ctx<'_, '_>, to: &Path) -> Result<()> {
    if ctx.system.host.is_file(to) {
        return Err(Error::Invalid(format!(
            "{} already exists; choose another file",
            to.display()
        )));
    }
    Ok(())
}

/// Downloads a copy of the server's active database to `to` (readable by the owner
/// only) and says so.
pub(super) fn download(ctx: &mut Ctx<'_, '_>, client: &Client, to: &Path) -> Result<()> {
    let source: PathAnswer = client.get("/db/path")?;
    let bytes = client.download("/db/download")?;
    ctx.system
        .fs
        .write_private(to, &bytes)
        .map_err(|e| Error::Client(format!("Cannot write {}: {e}", to.display())))?;
    ctx.print(&format!(
        "Downloaded a copy of {} to {}\n",
        source.path.display(),
        to.display()
    ));
    Ok(())
}
