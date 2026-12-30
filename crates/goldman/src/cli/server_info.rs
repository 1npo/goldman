//! What the server says about itself: `goldman jobs`, `goldman logs`, and
//! `goldman schedule`.

use std::fmt::Write as _;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::json;

use super::args::ScheduleCommand;
use super::read::query;
use super::{Ctx, output};
use crate::error::Result;
use crate::logging::LogEntry;
use crate::server::runtime::ScheduleEntry;
use crate::server::schedule::JobRun;

#[derive(Deserialize)]
struct Runs {
    runs: Vec<JobRun>,
}

#[derive(Deserialize)]
struct Entries<T> {
    entries: Vec<T>,
}

fn when(zone: &TimeZone, at: Timestamp) -> String {
    zone.to_datetime(at).strftime("%Y-%m-%d %H:%M").to_string()
}

/// `goldman jobs`: the newest runs of the server's scheduled jobs, newest first.
pub(super) fn jobs(ctx: &mut Ctx<'_, '_>, limit: usize) -> Result<()> {
    let config = ctx.config()?;
    let zone = config.zone()?;
    let answer: Runs = ctx.with_client(&config, |_, c| {
        c.get(&query("/jobs", &[("limit", Some(limit.to_string()))]))
    })?;
    if answer.runs.is_empty() {
        ctx.print("No scheduled job has run yet\n");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = answer
        .runs
        .iter()
        .map(|r| {
            let took = r.finished_at.duration_since(r.started_at).as_secs();
            vec![
                when(&zone, r.started_at),
                r.job.clone(),
                serde_json::to_value(&r.status)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                format!("{took} s"),
                r.message.clone(),
            ]
        })
        .collect();
    ctx.print(&output::table(
        &["STARTED", "JOB", "STATUS", "TOOK", "MESSAGE"],
        &rows,
        &[3],
    ));
    Ok(())
}

/// `goldman logs`: the server's log, oldest first.
pub(super) fn logs(
    ctx: &mut Ctx<'_, '_>,
    limit: usize,
    level: &str,
    since: Option<Timestamp>,
) -> Result<()> {
    let config = ctx.config()?;
    let zone = config.zone()?;
    let answer: Entries<LogEntry> = ctx.with_client(&config, |_, c| {
        c.get(&query(
            "/logs",
            &[
                ("limit", Some(limit.to_string())),
                ("level", Some(level.to_owned())),
                ("since", since.map(|s| s.to_string())),
            ],
        ))
    })?;
    if answer.entries.is_empty() {
        ctx.print("No log entries\n");
        return Ok(());
    }
    let mut out = String::new();
    for e in &answer.entries {
        let time = zone.to_datetime(e.time).strftime("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(out, "{time}  {:<7}  {}", e.level, e.message);
    }
    ctx.print(&out);
    Ok(())
}

/// `goldman schedule [set KEY VALUE | reset KEY]`.
pub(super) fn schedule(ctx: &mut Ctx<'_, '_>, command: Option<&ScheduleCommand>) -> Result<()> {
    match command {
        None => show(ctx),
        Some(ScheduleCommand::Set { key, value }) => set(ctx, key, Some(value)),
        Some(ScheduleCommand::Reset { key }) => set(ctx, key, None),
    }
}

/// `goldman schedule`: each `[schedule]` key, its value, and when its job runs next.
fn show(ctx: &mut Ctx<'_, '_>) -> Result<()> {
    let config = ctx.config()?;
    let zone = config.zone()?;
    let answer: Entries<ScheduleEntry> = ctx.with_client(&config, |_, c| c.get("/schedule"))?;
    print_schedule(ctx, &zone, &answer.entries);
    Ok(())
}

/// `goldman schedule set KEY VALUE`, or `reset KEY` with `value` `None`.
fn set(ctx: &mut Ctx<'_, '_>, key: &str, value: Option<&str>) -> Result<()> {
    let config = ctx.config()?;
    let zone = config.zone()?;
    let answer: Entries<ScheduleEntry> = ctx.with_client(&config, |_, c| {
        c.put("/schedule", &json!({"key": key, "value": value}))
    })?;
    if let Some(entry) = answer.entries.iter().find(|e| e.key == key) {
        let next = entry.next.map_or_else(
            || "off".to_owned(),
            |at| format!("next {}", when(&zone, at)),
        );
        ctx.print(&format!("schedule.{key} = {} ({next})\n", entry.value));
    }
    Ok(())
}

fn print_schedule(ctx: &mut Ctx<'_, '_>, zone: &TimeZone, entries: &[ScheduleEntry]) {
    let rows: Vec<Vec<String>> = entries
        .iter()
        .map(|e| {
            vec![
                e.key.clone(),
                if e.default {
                    format!("{} (default)", e.value)
                } else {
                    e.value.clone()
                },
                e.next.map_or_else(|| "off".to_owned(), |at| when(zone, at)),
            ]
        })
        .collect();
    ctx.print(&output::table(&["KEY", "VALUE", "NEXT RUN"], &rows, &[]));
}
