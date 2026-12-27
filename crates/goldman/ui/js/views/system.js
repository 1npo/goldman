// System: the app and the server in detail. The versions, this client and its files, the
// server and its files, who is connected to it, the institutions, the schedule, the job
// history (each run opens on its institutions and its part of the log), both logs, the
// server's health checks, and its configuration.
//
// Every card has the same header and is made of rows with a hairline between them, whether
// the rows are facts (`.about-facts`: a fixed label column) or a table (`.about-table`). No
// table sits inside another: a sync job's institutions are rows of the jobs table, under the
// job, in the same columns. The cards are drawn one by one, so that an update from the server
// leaves the log where it was scrolled to.

import { api, invoke } from "../tauri.js";
import { $, $$, html, raw, render, messageOf, toast } from "../dom.js";
import { icon } from "../icons.js";
import { duration, size, whenExact, whenShort } from "../format.js";
import { parseSyncSummary } from "../results.js";

const WEBHOOKS = {
  off: ["neutral", "Off"],
  starting: ["neutral", "Starting"],
  running: ["ok", "Running"],
  retrying: ["warn", "Retrying"],
  stopped: ["bad", "Stopped"],
};

const INSTITUTION = {
  ok: ["ok", "Connected"],
  login_required: ["bad", "Needs login"],
  pending_disconnect: ["warn", "Log in soon"],
};

const RUN = {
  ok: ["ok", "OK"],
  failed: ["bad", "Failed"],
  retrying: ["warn", "Retrying"],
};

const OUTCOME = {
  ok: ["ok", "Synced"],
  needs_login: ["bad", "Needs login"],
  failed: ["bad", "Failed"],
};

const ENVIRONMENT = { sandbox: "Sandbox", production: "Production" };

/** A coloured dot and a word: `tone` is ok, warn, bad, or neutral. */
function chip([tone, label], title = "") {
  return html`<span class="status" data-tone="${tone}" title="${title}">${label}</span>`;
}

/** A job's name as a person reads it: "report-daily" is "Daily report". */
function jobName(job) {
  const report = /^report-(.+)$/.exec(job);
  if (report) return `${report[1][0].toUpperCase()}${report[1].slice(1)} report`;
  return job ? `${job[0].toUpperCase()}${job.slice(1)}` : job;
}

/** What one institution's sync changed, in words. */
function changes(r) {
  const parts = [];
  if (r.added) parts.push(`${r.added} added`);
  if (r.modified) parts.push(`${r.modified} changed`);
  if (r.removed) parts.push(`${r.removed} removed`);
  return parts.join(", ");
}

/** One line for a sync: the institutions that changed or failed, then how many didn't change. */
function syncSummary(detail) {
  const changed = detail.filter((r) => r.outcome === "ok" && changes(r));
  const quiet = detail.filter((r) => r.outcome === "ok" && !changes(r)).length;
  const problems = detail.filter((r) => r.outcome !== "ok");
  const parts = [
    ...problems.map((r) => html`<span class="part negative">${r.institution} ${r.outcome === "needs_login" ? "needs a new login" : "failed"}</span>`),
    ...changed.map((r) => html`<span class="part">${r.institution}: ${changes(r)}</span>`),
  ];
  if (quiet) {
    const unchanged = quiet === 1 ? "1 institution" : `${quiet} institutions`;
    parts.push(html`<span class="part muted">${parts.length ? `${quiet} unchanged` : `No changes at ${unchanged}`}</span>`);
  }
  return parts.map((p, i) => html`${i ? html`<span class="sep" aria-hidden="true"> · </span>` : ""}${p}`);
}

/** Each `[schedule]` key: what it does, and how its value reads. */
const SCHEDULE = {
  "sync-every-hours": ["Sync", (v) => (v === "off" ? "Off" : `Every ${v} hours`)],
  refresh: ["Refresh at the banks, then sync", (v) => v],
  "report-daily": ["Daily report", (v) => v],
  "report-weekly": ["Weekly report", (v) => v],
  "report-monthly": ["Monthly report", (v) => v],
  "report-quarterly": ["Quarterly report", (v) => v],
  "report-annual": ["Annual report", (v) => v],
  backup: ["Backup", (v) => v],
};

const CHECK = { ok: ["ok", "OK"], warn: ["warn", "Warning"], fail: ["bad", "Failed"], skip: ["neutral", "Skipped"] };

const PROGRAM = { app: "App", cli: "Command line" };

const LEVELS = [["DEBUG", "Everything"], ["INFO", "Info and worse"], ["WARNING", "Warnings and errors"], ["ERROR", "Errors only"]];

/** How many runs show before "Show all", and how many log lines load at first and at most. */
const RUNS = 5;
const LINES = 500;
const MOST_LINES = 5000;

const NONE = html`<span class="muted">—</span>`;

const mono = (text) => (text ? html`<span class="mono">${text}</span>` : NONE);

const since = (instant) => (instant ? html`${whenShort(instant)} <span class="muted">(${duration(Date.now() - new Date(instant))} ago)</span>` : NONE);

/** The rows of a facts card, without those that have nothing to say (null). */
const facts = (rows) => html`<dl class="about-facts">${rows.filter(([, value]) => value !== null && value !== undefined)
  .map(([label, value]) => html`<div><dt>${label}</dt><dd>${value}</dd></div>`)}</dl>`;

const card = (id, title, body, meta = "") => html`<section class="card about-card" aria-labelledby="system-${id}">
  <header><h2 id="system-${id}">${title}</h2>${meta ? html`<div class="card-meta">${meta}</div>` : ""}</header>${body}</section>`;

/** An API answer, or null from a server too old to have the endpoint. */
async function ifThere(path) {
  try {
    return await api("GET", path);
  } catch (e) {
    if (e.status === 404) return null;
    throw e;
  }
}

/** Log entries as lines: when, how bad, what. */
const logLines = (entries) => html`${entries.map((e) => html`<div class="log-line" data-level="${e.level}"><time>${whenExact(e.time)}</time><b>${
  e.level}</b><span>${e.message}</span></div>`)}`;

export default {
  id: "system",
  title: "System",
  icon: "activity",
  needsServer: false,

  /** Which log is shown and how, kept between visits. */
  log: { source: "server", level: "INFO", text: "", limit: LINES },

  async mount(root, app) {
    this.root = root;
    this.app = app;
    this.visit = (this.visit ?? 0) + 1;
    // Which jobs are open, by job and start, so a refresh keeps them, and their log lines.
    this.open = new Map();
    this.jobLogs = new Map();
    this.allRuns = false;
    this.checks = null;
    this.entries = null;
    if (!app.state.server) this.log.source = "client";
    render(root, html`<div class="page about-page">
      ${["error", "goldman", "client", "server", "clients", "institutions", "jobs", "schedule", "checks", "log", "config"]
        .map((id) => html`<div class="system-slot" data-slot="${id}"></div>`)}</div>`);
    // On the page, not on #view, which outlives it.
    $(".about-page", root).addEventListener("click", (e) => this.click(e));
    this.drawLog();
    this.drawChecks();
    this.drawConfig();
    await this.refresh();
    this.loadLog();
  },

  slot(id, markup) {
    const slot = $(`[data-slot="${id}"]`, this.root);
    if (slot) render(slot, markup);
  },

  click(e) {
    const button = e.target.closest("button");
    if (!button) return;
    if (button.dataset.toggle) this.toggle(button.dataset.toggle);
    else if ("reconnect" in button.dataset) this.app.go("connect");
    else if ("allRuns" in button.dataset) {
      this.allRuns = !this.allRuns;
      this.drawJobs();
    } else if ("check" in button.dataset) this.runChecks();
    else if ("moreLog" in button.dataset) {
      this.log.limit = MOST_LINES;
      this.loadLog();
    } else if ("copyLog" in button.dataset) this.copyLog();
    else if ("reloadLog" in button.dataset) this.loadLog();
    else if (button.dataset.source) {
      this.log.source = button.dataset.source;
      this.log.limit = LINES;
      this.drawLog();
      this.loadLog();
    }
  },

  async refresh() {
    const { app, visit } = this;
    let about = null, status = null, jobs = null, schedule = null, server = null, clients = null, error = null, latency = null;
    const details = await invoke("details");
    if (app.state.server) {
      try {
        const start = performance.now();
        about = await api("GET", "/about");
        latency = performance.now() - start;
        [status, jobs, schedule, server, clients] = await Promise.all([
          api("GET", "/status"), api("GET", "/jobs"), api("GET", "/schedule"), ifThere("/server"), ifThere("/clients"),
        ]);
      } catch (e) {
        error = messageOf(e);
      }
    }
    if (visit !== this.visit || app.view !== this) return; // left, or opened again, meanwhile
    this.runs = jobs?.runs ?? [];
    this.slot("error", error ? html`<div class="alert" data-variant="destructive" role="alert">${raw(icon("circle-alert"))}<section>${error}</section></div>` : html``);
    this.slot("goldman", this.identity(about));
    this.slot("client", this.client(details, latency));
    this.slot("server", this.server(status, server));
    this.slot("clients", clients ? this.clients(clients, about) : html``);
    this.slot("institutions", status ? this.institutions(status) : html``);
    this.slot("schedule", schedule ? this.schedule(schedule.entries) : html``);
    if (jobs) this.drawJobs();
    else this.slot("jobs", html``);
  },

  identity(about) {
    const state = this.app.state;
    return html`<section class="card about-card" aria-labelledby="system-goldman">
      <header class="about-brand"><span class="logo" aria-hidden="true"></span><h2 id="system-goldman">goldman</h2></header>
      ${facts([
        ["Client", `${state.app_version} (API v${state.api_version})`],
        ["Server", about ? html`${about.app_version} (API v${about.api_version})${about.app_version !== state.app_version
          ? html` ${chip(["warn", "Differs from the client"])}` : ""}` : NONE],
      ])}
    </section>`;
  },

  client(d, latency) {
    const { app } = this;
    const { server } = app.state;
    const [tone, label] = { live: ["ok", "Live"], lost: ["warn", "Reconnecting"], connecting: ["neutral", "Connecting"], none: ["neutral", "Not connected"] }[
      server ? app.connection : "none"];
    return card("client", "This client", facts([
      ["Connection", html`${chip([tone, label])}${latency === null ? "" : html` <span class="muted">answers in ${latency < 10 ? latency.toFixed(1) : Math.round(latency)} ms</span>`}
        ${app.connectionMessage ? html`<p class="fact-note muted">${app.connectionMessage}</p>` : ""}`],
      ["Computer", `${d.hostname} (${d.os} ${d.arch})`],
      ["Running since", html`${since(d.started_at)} <span class="muted">· process ${d.pid}</span>`],
      ["Web engine", d.webview],
      ["Configuration", mono(d.config_file)],
      ["Shortcuts", mono(d.keybindings_file)],
    ]));
  },

  /** `server` is null for a server from before it described itself. */
  server(status, server) {
    const saved = this.app.state.server;
    const button = html`<button type="button" class="btn" data-variant="outline" data-size="sm" data-reconnect>
      ${raw(icon("plug-zap"))} ${saved ? "Connect to another server" : "Connect"}</button>`;
    if (!saved) {
      return card("server", "Server", html`<p class="about-empty muted">Not connected. Connect to a server to see its clients, institutions, jobs, and log.</p>`, button);
    }
    const hooks = status?.webhooks;
    const review = status?.review_count;
    return card("server", "Server", facts([
      ["Address", mono(saved.url)],
      ["Certificate", html`<span class="mono fact-hash">${saved.fingerprint}</span>`],
      ...(server ? [
        ["Computer", `${server.hostname ?? "—"} (${server.os} ${server.arch})`],
        ["Running since", html`${since(server.started_at)} <span class="muted">· process ${server.pid}</span>`],
        ["Listens on", mono(server.address)],
        ["Time zone", server.time_zone],
        ["Database", html`${mono(server.database.path)}${server.database.bytes === null ? "" : html` <span class="muted">${size(server.database.bytes)}</span>`}`],
        ["Data folder", mono(server.data_dir)],
        ["Log file", server.log_file && mono(server.log_file)],
      ] : []),
      ...(status ? [
        ["Plaid environment", status.environment && (ENVIRONMENT[status.environment] ?? status.environment)],
        ["Webhooks", html`${chip(WEBHOOKS[hooks?.state] ?? ["neutral", hooks?.state ?? "—"])}${
          hooks?.since ? html` <span class="muted">since ${whenShort(hooks.since)}</span>` : ""}
          ${hooks?.message ? html`<p class="fact-note muted">${hooks.message}</p>` : ""}`],
        ["Waiting for a category", review ? `${review} transaction${review === 1 ? "" : "s"}` : html`<span class="muted">None</span>`],
      ] : []),
    ]), button);
  },

  clients({ clients, devices }, about) {
    const connected = clients.filter((c) => c.connected_since).length;
    const called = new Set(clients.map((c) => c.device));
    const quiet = devices.filter((d) => !called.has(d.name));
    const { app_version: ours } = this.app.state;
    return card("clients", "Clients", html`<table class="about-table about-clients">
      <caption class="sr-only">The clients connected to the server, those that called it since it started, and the other devices with a token</caption>
      <thead><tr><th scope="col">Device</th><th scope="col">Program</th><th scope="col">Address</th><th scope="col">Status</th><th scope="col" class="num">Requests</th></tr></thead>
      <tbody>${clients.map((c) => html`<tr>
          <td class="cut" title="${c.device}">${c.device}${c.device === about?.device ? html` <span class="muted">(this device)</span>` : ""}</td>
          <td class="cut" title="${[c.version, c.platform].filter(Boolean).join(" · ")}">${PROGRAM[c.program] ?? c.program ?? (c.version ? "goldman" : "Other")}${
            c.version ? html` <span class="${c.version === ours ? "muted" : ""}">${c.version}</span>` : ""}${c.platform ? html`<small class="muted">${c.platform}</small>` : ""}</td>
          <td class="cut mono">${c.address ?? NONE}</td>
          <td>${c.connected_since ? html`${chip(["ok", "Connected"])}<small class="muted">since ${whenShort(c.connected_since)}</small>`
            : html`<span class="muted">Last call ${whenShort(c.last_seen)}</span>`}</td>
          <td class="num">${c.requests.toLocaleString()}</td></tr>`)}
        ${quiet.map((d) => html`<tr><td class="cut" title="${d.name}">${d.name}</td><td>${NONE}</td><td>${NONE}</td>
          <td class="muted">No call since the server started<small>token from ${whenShort(d.created_at)}</small></td><td class="num">0</td></tr>`)}</tbody>
    </table>`, html`<span class="muted">${connected} connected</span>`);
  },

  institutions(status) {
    const institutions = status.last_sync;
    const troubled = institutions.filter((b) => b.status && b.status !== "ok").length;
    return html`<section class="card about-card" aria-labelledby="system-institutions">
      <header><h2 id="system-institutions">Institutions</h2>
        ${institutions.length ? html`<p class="card-meta">${troubled
          ? chip(["bad", troubled === 1 ? "1 needs attention" : `${troubled} need attention`])
          : html`<span class="muted">${institutions.length === 1 ? "1 institution" : `${institutions.length} institutions`}</span>`}</p>` : ""}
      </header>
      ${institutions.length ? html`<table class="about-table about-institutions">
        <caption class="sr-only">When each institution last synced, and whether it needs attention</caption>
        <thead><tr><th scope="col">Institution</th><th scope="col">Last synced</th><th scope="col">Status</th></tr></thead>
        <tbody>${institutions.map((b) => html`<tr>
          <td><span class="institution" title="${b.institution}">${b.institution}</span></td>
          <td class="time">${b.last_synced_at ? whenShort(b.last_synced_at) : html`<span class="muted">Never</span>`}</td>
          <td>${chip(INSTITUTION[b.status] ?? ["neutral", b.status ?? "—"])}</td>
        </tr>`)}</tbody>
      </table>` : html`<p class="about-empty muted">No institution is linked yet.</p>`}
    </section>`;
  },

  schedule(entries) {
    // When in the hour Sync runs belongs to its own row.
    const minute = entries.find((e) => e.key === "sync-minute")?.value;
    return card("schedule", "Schedule", html`<table class="about-table about-schedule">
      <caption class="sr-only">The jobs the server runs by itself, and when each runs next</caption>
      <thead><tr><th scope="col">Job</th><th scope="col">When</th><th scope="col">Next run</th></tr></thead>
      <tbody>${entries.filter((e) => e.key !== "sync-minute").map((e) => {
        const [name, read] = SCHEDULE[e.key] ?? [e.key, (v) => v];
        const at = e.key === "sync-every-hours" && e.value !== "off" && minute !== undefined ? `, at :${String(minute).padStart(2, "0")}` : "";
        const value = `${read(e.value)}${at}`;
        return html`<tr><td title="schedule.${e.key}">${name}</td><td>${value === "off" ? "Off" : value}${e.default ? html` <span class="muted">(default)</span>` : ""}</td>
          <td class="time">${e.next ? whenShort(e.next) : NONE}</td></tr>`;
      })}</tbody></table>`, html`<span class="muted">Change it with <code>goldman schedule set</code></span>`);
  },

  drawJobs() {
    const { runs } = this;
    const shown = this.allRuns ? runs : runs.slice(0, RUNS);
    this.slot("jobs", card("jobs", "Latest jobs", runs.length ? html`<table class="about-table about-jobs">
        <caption class="sr-only">The latest scheduled jobs; each opens on its details</caption>
        <thead><tr><th scope="col" class="col-toggle"><span class="sr-only">Details</span></th><th scope="col" class="col-job">Job</th>
          <th scope="col" class="col-time time">Started</th><th scope="col" class="col-status">Result</th><th scope="col">Message</th></tr></thead>
        ${shown.map((r, i) => this.run(r, i))}
      </table>` : html`<p class="about-empty muted">No job has run yet.</p>`,
    runs.length > RUNS ? html`<button type="button" class="btn" data-variant="ghost" data-size="sm" data-all-runs>${
      this.allRuns ? `Show the last ${RUNS}` : `Show all ${runs.length}`}</button>` : ""));
    for (const r of shown) if (this.isOpen(r)) this.loadJobLog(r);
  },

  keyOf: (r) => `${r.job}@${r.started_at}`,

  /** What each institution did in a run; older runs only have it as text. */
  detailOf: (r) => (r.detail?.length ? r.detail : parseSyncSummary(r.message)),

  /** Closed, unless an institution had a problem. */
  isOpen(r) {
    return this.open.get(this.keyOf(r)) ?? Boolean(this.detailOf(r)?.some((d) => d.outcome !== "ok"));
  },

  toggle(key) {
    const run = this.runs.find((r) => this.keyOf(r) === key);
    if (!run) return;
    this.open.set(key, !this.isOpen(run));
    this.drawJobs();
    $(`[data-toggle="${CSS.escape(key)}"]`, this.root)?.focus({ preventScroll: true });
  },

  /** The server's log while run `r` ran, everything it wrote. */
  async loadJobLog(r) {
    const key = this.keyOf(r);
    if (this.jobLogs.has(key)) return;
    this.jobLogs.set(key, null);
    // The line that says how it ended is written just after it.
    const until = new Date(new Date(r.finished_at).getTime() + 1000).toISOString();
    try {
      const query = new URLSearchParams({ level: "DEBUG", limit: MOST_LINES, since: r.started_at, until });
      this.jobLogs.set(key, (await api("GET", `/logs?${query}`)).entries);
    } catch (e) {
      this.jobLogs.set(key, messageOf(e));
    }
    const box = $(`[data-job-log="${CSS.escape(key)}"]`, this.root);
    if (box) render(box, this.jobLog(key));
  },

  jobLog(key) {
    const lines = this.jobLogs.get(key);
    if (lines === null || lines === undefined) return html`<span class="muted">Loading the log…</span>`;
    if (typeof lines === "string") return html`<span class="negative">${lines}</span>`;
    return lines.length ? logLines(lines) : html`<span class="muted">The server no longer has this run's log.</span>`;
  },

  run(r, i) {
    const detail = this.detailOf(r);
    const key = this.keyOf(r);
    const id = `job-${i}`;
    const open = this.isOpen(r);
    return html`<tbody id="${id}">
      <tr>
        <td class="toggle-cell"><button type="button" class="btn" data-variant="ghost" data-size="icon-xs"
          data-toggle="${key}" aria-controls="${id}" aria-expanded="${String(open)}"
          aria-label="${open ? "Hide" : "Show"} the details of ${jobName(r.job)}">${raw(icon("chevron-right"))}</button></td>
        <td title="${r.job}">${jobName(r.job)}<span class="job-when muted">${whenShort(r.started_at)}</span></td>
        <td class="time">${whenShort(r.started_at)}</td>
        <td>${chip(RUN[r.status] ?? ["neutral", r.status])}</td>
        <td class="msg-cell">${detail ? syncSummary(detail) : r.message ? html`<span class="${r.status === "ok" ? "muted" : ""}">${r.message}</span>` : ""}</td>
      </tr>
      ${open ? html`${(detail ?? []).map((d) => html`<tr class="sub-row">
        <td></td>
        <td class="sub-name" title="${d.institution}"><span>${d.institution}</span></td>
        <td class="time"></td>
        <td>${chip(OUTCOME[d.outcome] ?? ["neutral", d.outcome], d.error ?? "")}</td>
        <td class="msg-cell">${d.outcome === "ok"
          ? changes(d) || html`<span class="muted">No changes</span>`
          : d.error ?? (d.outcome === "needs_login" ? "Log in again in Institutions" : "Failed")}</td>
      </tr>`)}
      <tr class="sub-row"><td></td><td colspan="4" class="job-more">
        <p class="muted">${whenExact(r.started_at)} – ${whenExact(r.finished_at)} · took ${duration(new Date(r.finished_at) - new Date(r.started_at))}</p>
        <div class="log-lines" data-job-log="${key}">${this.jobLog(key)}</div></td></tr>` : ""}
    </tbody>`;
  },

  drawChecks() {
    if (!this.app.state.server) return;
    const { checks } = this;
    const body = checks === "running" ? html`<p class="about-empty muted">Checking…</p>`
      : typeof checks === "string" ? html`<p class="about-empty negative">${checks}</p>`
      : checks ? html`<table class="about-table about-checks"><caption class="sr-only">What the server checked</caption>
        <tbody>${checks.map((c) => html`<tr><td>${c.name}</td><td>${chip(CHECK[c.status] ?? ["neutral", c.status])}</td><td class="msg-cell">${c.detail}</td></tr>`)}</tbody></table>`
      : html`<p class="about-empty muted">Has the server check its configuration, secrets, database, Plaid, and email, as <code>goldman doctor</code> does.</p>`;
    this.slot("checks", card("checks", "Health checks", body, html`<button type="button" class="btn" data-variant="outline" data-size="sm" data-check
      ${checks === "running" ? "disabled" : ""}>${raw(icon("list-checks"))} ${checks && checks !== "running" ? "Check again" : "Run the checks"}</button>`));
  },

  async runChecks() {
    const { visit } = this;
    this.checks = "running";
    this.drawChecks();
    let found;
    try {
      found = (await api("GET", "/doctor")).checks;
    } catch (e) {
      found = messageOf(e);
    }
    if (visit !== this.visit) return;
    this.checks = found;
    this.drawChecks();
  },

  /** The log card's controls; the lines come with loadLog. */
  drawLog() {
    const { log } = this;
    const sources = [["server", "Server"], ["client", "This client"]].filter(([id]) => id === "client" || this.app.state.server);
    this.slot("log", card("log", "Log", html`
      <div class="log-controls">
        <div class="segmented" role="radiogroup" aria-label="Whose log">${sources.map(([id, name]) => html`<button type="button" role="radio"
          data-source="${id}" aria-checked="${String(id === log.source)}">${name}</button>`)}</div>
        <select class="select" id="log-level" aria-label="Which lines">${LEVELS.map(([value, name]) => html`<option value="${value}"
          ${value === log.level ? "selected" : ""}>${name}</option>`)}</select>
        <input class="input" type="search" id="log-text" placeholder="Filter" aria-label="Filter the lines" value="${log.text}" autocomplete="off" spellcheck="false">
      </div>
      <div class="log-lines log-box scrollbar" id="log-lines" tabindex="0" role="log" aria-live="off" aria-label="Log lines"></div>
      <p class="log-foot muted" id="log-foot"></p>`,
    html`<button type="button" class="btn" data-variant="ghost" data-size="sm" data-copy-log>Copy</button>
      <button type="button" class="btn" data-variant="ghost" data-size="sm" data-reload-log>${raw(icon("refresh-cw"))} Reload</button>`));
    $("#log-level", this.root).addEventListener("change", (e) => {
      log.level = e.target.value;
      this.loadLog();
    });
    $("#log-text", this.root).addEventListener("input", (e) => {
      log.text = e.target.value;
      this.drawLines();
    });
  },

  async loadLog() {
    const { log, visit } = this;
    const { source, level, limit } = log;
    let entries;
    try {
      entries = source === "client" ? await invoke("client_log", { level })
        : (await api("GET", `/logs?level=${level}&limit=${limit}`)).entries;
    } catch (e) {
      entries = messageOf(e);
    }
    // Left, or asked for something else, meanwhile.
    if (visit !== this.visit || this.app.view !== this || source !== log.source || level !== log.level || limit !== log.limit) return;
    this.entries = entries;
    this.drawLines();
  },

  /** The loaded lines that match the filter. */
  matching() {
    const words = this.log.text.toLowerCase().split(/\s+/).filter(Boolean);
    return this.entries.filter((e) => words.every((w) => `${e.level} ${e.message}`.toLowerCase().includes(w)));
  },

  drawLines() {
    const box = $("#log-lines", this.root), foot = $("#log-foot", this.root);
    if (!box || this.entries === null) return;
    if (typeof this.entries === "string") {
      render(box, html`<span class="negative">${this.entries}</span>`);
      render(foot, html``);
      return;
    }
    // The newest is last: stay with it, unless the reader has scrolled up.
    const atEnd = !box.childElementCount || box.scrollHeight - box.scrollTop - box.clientHeight < 40;
    const lines = this.matching();
    render(box, lines.length ? logLines(lines) : html`<span class="muted">${this.log.text.trim() ? "No line matches." : "No lines."}</span>`);
    if (atEnd) box.scrollTop = box.scrollHeight;
    const more = this.log.source === "server" && this.log.limit < MOST_LINES && this.entries.length >= this.log.limit;
    render(foot, html`${lines.length.toLocaleString()} ${lines.length === 1 ? "line" : "lines"}, the newest last${
      more ? html` · <button type="button" class="btn" data-variant="link" data-size="sm" data-more-log>Load older lines</button>` : ""}`);
  },

  async copyLog() {
    if (!Array.isArray(this.entries)) return;
    const lines = this.matching();
    try {
      await navigator.clipboard.writeText(lines.map((e) => `${e.time} ${e.level} ${e.message}`).join("\n"));
      toast("success", `Copied ${lines.length.toLocaleString()} ${lines.length === 1 ? "line" : "lines"}`);
    } catch (e) {
      toast("error", "Not copied", messageOf(e));
    }
  },

  /** The server's configuration, asked for when the card is opened. */
  drawConfig() {
    if (!this.app.state.server) return;
    this.slot("config", html`<details class="card about-card about-config">
      <summary>${raw(icon("chevron-right"))}<h2>Server configuration</h2><span class="card-meta muted">Secrets are left out</span></summary>
      <pre class="log-lines" id="server-config">Loading…</pre></details>`);
    const details = $(".about-config", this.root);
    details.addEventListener("toggle", async () => {
      if (!details.open || details.dataset.loaded) return;
      details.dataset.loaded = "";
      const text = $("#server-config", details);
      try {
        text.textContent = (await api("GET", "/config")).text;
      } catch (e) {
        text.textContent = messageOf(e);
      }
    });
  },

  onServerEvent(name) {
    if (!["job_finished", "hello", "clients_changed", "schedule_changed"].includes(name)) return;
    this.refresh().catch(() => {}); // the banner says the server is gone
    if (this.log.source === "server") this.loadLog();
  },
};
