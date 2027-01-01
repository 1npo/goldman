// System: the app and the server in detail, in three sections: the two ends of the
// connection and who else is connected; what the server does by itself (the institutions,
// the job history, the schedule); and what to look at when something is wrong (health
// checks, both logs, the configuration).
//
// Every card has the same header and is made of rows with a hairline between them, whether
// the rows are facts (`.about-facts`: a fixed label column) or a table (`.about-table`).
// Groups of facts have a heading like a table's, and come in the same order in every card:
// the connection, its files, then what is its own. No table sits inside
// another: a sync job's institutions are rows of the jobs table, under the
// job, in the same columns. The cards are drawn one by one, so that an update from the server
// leaves the log where it was scrolled to.

import { api, invoke, listen } from "../tauri.js";
import { $, $$, announce, fragment, html, messageOf, raw, render, toast } from "../dom.js";
import { icon } from "../icons.js";
import { duration, size, whenExact, whenShort } from "../format.js";
import { parseSyncSummary } from "../results.js";
import { JOBS, describeWhen, editSchedule } from "../schedule.js";
import { waiting } from "../spinner.js";
import { copyButton, copyText } from "../copy.js";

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

/**
 * Attributes for what has a tip: `title`, and a place in the Tab order, so that the
 * keyboard reaches it too. `focus` is its `data-focus` key, kept through redraws.
 */
const tipped = (title, focus) => (title ? html`title="${title}" tabindex="0" data-focus="${focus}"` : "");

/** A coloured dot and a word: `tone` is ok, warn, bad, or neutral. */
function chip([tone, label], title = "", focus = "") {
  return html`<span class="status" data-tone="${tone}" ${tipped(title, focus)}>${label}</span>`;
}

/** A short data point that goes with a value. */
const tag = (text, title = "", focus = "") => html`<span class="tag" ${tipped(title, focus)}>${text}</span>`;

/** A value and what is added to it (tags and chips; the empty ones are left out). */
const withTags = (value, ...tags) => html`<span class="with-tags"><span class="value">${value}</span>${tags.filter(Boolean)}</span>`;

/** A date and time that a narrow card can show on two lines: "Dec 30," and "12:18 AM". */
function twoParts(text) {
  const at = text.lastIndexOf(", ");
  return at < 0 ? text : html`<span class="when"><span>${text.slice(0, at + 1)}</span> <span>${text.slice(at + 2)}</span></span>`;
}

/** Whether version `a` is older than `b`. */
function older(a, b) {
  const [x, y] = [a, b].map((v) => v.split(".").map((n) => parseInt(n, 10) || 0));
  const i = x.findIndex((n, k) => n !== y[k]);
  return i >= 0 && x[i] < y[i];
}

const OUTDATED = chip(["warn", "Outdated"]);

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
    parts.push(html`<span class="part muted">${parts.length ? `${quiet} unchanged` : "No changes"}</span>`);
  }
  return parts.map((p, i) => html`${i ? html`<span class="sep" aria-hidden="true"> · </span>` : ""}${p}`);
}

const CHECK = { ok: ["ok", "OK"], warn: ["warn", "Warning"], fail: ["bad", "Failed"], skip: ["neutral", "Skipped"] };

const PROGRAM = { app: "App", cli: "CLI" };

const LEVELS = [["DEBUG", "Everything"], ["INFO", "Info and worse"], ["WARNING", "Warnings and errors"], ["ERROR", "Errors only"]];

/** How many runs show before "Show all", and how many log lines load at first and at most. */
const RUNS = 5;
const LINES = 500;

/** How soon after the server starts the clients it had are connected again (they try every 30 s at most). */
const RECONNECTED_WITHIN = 60_000;
const MOST_LINES = 5000;

const NONE = html`<span class="muted">—</span>`;

const mono = (text) => (text ? html`<span class="mono">${text}</span>` : NONE);

/**
 * The rows of facts, without those that have nothing to say (null). A row's third entry,
 * `[text, what]`, gives it a button that copies `text`, the value alone, when there is one.
 */
const facts = (rows) => html`<dl class="about-facts">${rows.filter(([, value]) => value !== null && value !== undefined)
  .map(([label, value, copy]) => html`<div><dt>${label}</dt><dd>${value}</dd>${copy?.[0] ? copyButton(...copy) : ""}</div>`)}</dl>`;

/** Facts under headings: `[heading, rows]` each. */
const grouped = (groups) => html`${groups.map(([heading, rows]) => html`<h4 class="about-group">${heading}</h4>${facts(rows)}`)}`;

const byName = (key) => (a, b) => a[key].localeCompare(b[key], undefined, { sensitivity: "base", numeric: true });

/** The page's sections, and the cards in each. */
const SECTIONS = [
  ["Client and server", ["goldman", "client", "server", "clients"]],
  ["Syncing and jobs", ["institutions", "jobs", "schedule"]],
  ["Diagnostics", ["checks", "log", "config"]],
];

const card = (id, title, body, meta = "") => html`<section class="card about-card" aria-labelledby="system-${id}">
  <header><h3 id="system-${id}">${title}</h3>${meta ? html`<div class="card-meta">${meta}</div>` : ""}</header>${body}</section>`;

/** Numbers the log followers, on from those of a page loaded before this one. */
let follower = Date.now();
let listening = null;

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
    this.behind = 0;
    this.drawn = false;
    this.details = null;
    if (!app.state.server) this.log.source = "client";
    render(root, html`<div class="page about-page">
      <div class="system-slot" data-slot="error"></div>
      ${SECTIONS.map(([title, slots], i) => html`<section class="about-section" aria-labelledby="system-section-${i}">
        <h2 id="system-section-${i}">${title}</h2>
        ${slots.map((id) => html`<div class="system-slot" data-slot="${id}"></div>`)}</section>`)}</div>`);
    // On the page, not on #view, which outlives it.
    $(".about-page", root).addEventListener("click", (e) => this.click(e));
    listening ??= listen("log-lines", (more) => this.hearLog(more));
    this.drawLog();
    this.drawChecks();
    this.drawConfig();
    this.followLog();
    await this.refresh();
  },

  unmount() {
    follower++;
    invoke("follow_log", { id: follower, source: "", level: "", limit: 0 }).catch(() => {});
  },

  /** Draws a card. What is on screen stays where it is when one above it changes height. */
  slot(id, markup) {
    const slot = $(`[data-slot="${id}"]`, this.root);
    if (!slot) return;
    const view = $("#view");
    const before = slot.getBoundingClientRect();
    // An empty slot takes no room, and measures as if it were at the top of the window.
    const above = before.height > 0 && before.bottom <= view.getBoundingClientRect().top;
    const at = view.scrollTop;
    render(slot, markup);
    // Set even when nothing changed height: the page may have scrolled up while the card was gone.
    const to = at + (above ? slot.getBoundingClientRect().height - before.height : 0);
    if (view.scrollTop !== to) view.scrollTop = to;
  },

  click(e) {
    const button = e.target.closest("button");
    if (!button) return;
    if (button.dataset.copy !== undefined) copyText(button.dataset.copy, button.dataset.what);
    else if ("disconnect" in button.dataset) this.app.run("server.disconnect");
    else if (button.dataset.toggle) this.toggle(button.dataset.toggle);
    else if ("reconnect" in button.dataset) this.app.go("connect");
    else if ("allRuns" in button.dataset) {
      this.allRuns = !this.allRuns;
      this.drawJobs();
    } else if ("check" in button.dataset) this.runChecks();
    else if ("moreLog" in button.dataset) {
      this.log.limit = MOST_LINES;
      this.followLog();
    } else if ("copyLog" in button.dataset) this.copyLog();
    else if ("latestLog" in button.dataset) this.setFollowing(true);
    else if ("editSchedule" in button.dataset) this.changeSchedule();
    else if (button.dataset.source) this.pickLog(button.dataset.source);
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
          api("GET", "/status"), api("GET", "/jobs"), api("GET", "/schedule"), api("GET", "/server"), api("GET", "/clients"),
        ]);
      } catch (e) {
        error = messageOf(e);
      }
    }
    if (visit !== this.visit || app.view !== this) return; // left, or opened again, meanwhile
    this.details = details;
    this.latency = latency;
    this.slot("error", error ? html`<div class="alert" data-variant="destructive" role="alert">${raw(icon("circle-alert"))}<section>${error}</section></div>` : html``);
    this.slot("client", this.client(details, latency));
    // The server went away: what it said last stays, and so does the place on the page.
    if (error && this.drawn) return;
    this.drawn = !error;
    this.slot("goldman", this.identity(about));
    this.slot("server", this.server(status, server));
    this.slot("clients", clients ? this.clients(clients, about, server) : html``);
    this.slot("institutions", status ? this.institutions(status) : html``);
    this.slot("schedule", schedule ? this.schedule(schedule.entries) : html``);
    this.entriesNow = schedule?.entries ?? null;
    this.runs = jobs?.runs ?? [];
    if (jobs) this.drawJobs();
    else this.slot("jobs", html``);
  },

  /** The connection dropped or came back: the Client card says which. */
  connectionChanged() {
    if (!this.details) return; // its first answers are on the way, and draw it
    // A response time measured before the connection dropped says nothing now.
    this.slot("client", this.client(this.details, this.app.connection === "live" ? this.latency : null));
  },

  identity(about) {
    const state = this.app.state;
    return html`<section class="card about-card" aria-labelledby="system-goldman">
      <header class="about-brand"><span class="logo" aria-hidden="true"></span><h3 id="system-goldman">goldman</h3></header>
      ${facts([
        ["Client", withTags(state.app_version, tag(`API v${state.api_version}`), about && older(state.app_version, about.app_version) && OUTDATED),
          [state.app_version, "Client version"]],
        ["Server", about ? withTags(about.app_version, tag(`API v${about.api_version}`), older(about.app_version, state.app_version) && OUTDATED) : NONE,
          [about?.app_version, "Server version"]],
      ])}
    </section>`;
  },

  client(d, latency) {
    const { app } = this;
    const { server } = app.state;
    const [tone, label] = { live: ["ok", "Live"], lost: ["warn", "Reconnecting"], connecting: ["neutral", "Connecting"], none: ["neutral", "Not connected"] }[
      server ? app.connection : "none"];
    const button = server
      ? html`<button type="button" class="btn" data-variant="destructive" data-size="sm" data-disconnect data-focus="disconnect">Disconnect</button>`
      : html`<button type="button" class="btn" data-variant="outline" data-size="sm" disabled>Disconnected</button>`;
    return card("client", "Client", facts([
      ["Status", withTags(chip([tone, label]), latency !== null && tag(`${latency < 10 ? latency.toFixed(1) : Math.round(latency)} ms`, "Response time", "latency"))],
      ["Error", app.connectionMessage || null],
      ["Web engine", d.webview, [d.webview, "Web engine version"]],
      ["Configuration", mono(d.config_file), [d.config_file, "Configuration path"]],
      ["Shortcuts", mono(d.keybindings_file), [d.keybindings_file, "Shortcuts path"]],
    ]), button);
  },

  /** `server` is null when the server did not answer. */
  server(status, server) {
    const saved = this.app.state.server;
    const button = saved
      ? html`<button type="button" class="btn" data-variant="outline" data-size="sm" data-reconnect data-focus="reconnect">
          ${raw(icon("plug-zap"))} Change servers</button>`
      : html`<button type="button" class="btn connect-go" data-size="sm" data-reconnect data-focus="reconnect">
          ${raw(icon("plug-zap"))} Connect to a server</button>`;
    if (!saved) {
      return card("server", "Server", html`<p class="about-empty muted">Not connected</p>`, button);
    }
    const hooks = status?.webhooks;
    const review = status?.review_count;
    return card("server", "Server", grouped([
      ["Connection", [
        ["Address", mono(saved.url), [saved.url, "Address"]],
        ["Certificate", html`<span class="mono fact-hash">${saved.fingerprint}</span>`, [saved.fingerprint, "Certificate fingerprint"]],
      ]],
      ...(server ? [
        ["Files", [
          ["Data folder", mono(server.data_dir), [server.data_dir, "Data folder path"]],
          ["Database", withTags(mono(server.database.path), server.database.bytes !== null && tag(size(server.database.bytes))),
            [server.database.path, "Database path"]],
          ["Log", server.log_file && mono(server.log_file), [server.log_file, "Log path"]],
        ]],
      ] : []),
      ...(status ? [["Transactions", [
        ["Plaid environment", status.environment && (ENVIRONMENT[status.environment] ?? status.environment)],
        ["Webhooks", withTags(chip(WEBHOOKS[hooks?.state] ?? ["neutral", hooks?.state ?? "—"]), hooks?.since && tag(`since ${whenShort(hooks.since)}`))],
        ["Webhook error", hooks?.message || null],
        ["Needs a category", (review ?? 0).toLocaleString()],
      ]]] : []),
    ]), button);
  },

  /** Those connected now, then everyone else with a token, in one table. */
  clients({ clients, devices }, about, server) {
    const ours = this.app.state.app_version;
    const newest = about && older(ours, about.app_version) ? about.app_version : ours;
    const own = (c) => c.device === about?.device;
    const sorted = [...clients].sort((a, b) => own(b) - own(a) || byName("device")(a, b));
    const connected = sorted.filter((c) => c.connected_since);
    const called = new Set(clients.map((c) => c.device));
    const others = [
      ...sorted.filter((c) => !c.connected_since),
      ...devices.filter((d) => !called.has(d.name)).sort(byName("name")).map((d) => ({ device: d.name, requests: 0, created_at: d.created_at })),
    ];
    const program = (c) => {
      if (!c.program && !c.version) return c.last_seen ? "Other" : NONE;
      return withTags(PROGRAM[c.program] ?? c.program ?? "goldman", c.version && (older(c.version, newest) ? chip(["warn", c.version], "Outdated", `outdated:${c.device}`) : tag(c.version)));
    };
    const platform = (c) => c.platform ?? NONE;
    // Connected since then, or offline since its last call.
    const since = (c) => (c.connected_since ? twoParts(this.connectedAt(c, server)) : c.last_seen ? twoParts(whenShort(c.last_seen)) : NONE);
    // A table laid out as a grid loses its semantics in WebKit: the roles keep them.
    return card("clients", "Connected clients", html`<table class="about-table about-clients" role="table">
      <caption class="sr-only">The clients connected to the server now, then the other devices that may call it</caption>
      <thead role="rowgroup"><tr role="row">
        ${["Device", "Program", "Platform", "Address", "Status", "Since"].map((name) => html`<th role="columnheader" scope="col">${name}</th>`)}
        <th role="columnheader" scope="col" class="num">Requests</th></tr></thead>
      <tbody role="rowgroup">${[...connected, ...others].map((c) => html`<tr role="row">
        <td role="cell" ${tipped(c.device, `device:${c.device}`)}>${withTags(html`<span class="device-name">${c.device}</span>`, own(c) && tag("You", "This device", "you"))}</td>
        <td role="cell" class="cut">${program(c)}</td>
        <td role="cell" class="cut">${platform(c)}</td>
        <td role="cell" class="cut mono">${c.address ?? NONE}</td>
        <td role="cell">${chip(c.connected_since ? ["ok", "Connected"] : ["neutral", "Offline"])}</td>
        <td role="cell" class="time">${since(c)}</td>
        <td role="cell" class="num">${c.requests.toLocaleString()}</td></tr>`)}</tbody></table>`,
    html`<span class="muted">${connected.length} connected</span>`);
  },

  /**
   * When a client connected. One that doesn't say how long it has been connected, and came
   * back as the server started, was most likely connected before that.
   */
  connectedAt(c, server) {
    const at = whenShort(c.connected_since);
    const started = server && new Date(c.connected_since) - new Date(server.started_at);
    if (c.connected_since_known || !server || started > RECONNECTED_WITHIN) return at;
    return `Before ${at}`;
  },

  institutions(status) {
    const institutions = [...status.last_sync].sort(byName("institution"));
    const troubled = institutions.filter((b) => b.status && b.status !== "ok").length;
    return html`<section class="card about-card" aria-labelledby="system-institutions">
      <header><h3 id="system-institutions">Institutions</h3>
        ${institutions.length ? html`<p class="card-meta">${troubled
          ? chip(["bad", troubled === 1 ? "1 needs attention" : `${troubled} need attention`])
          : html`<span class="muted">${institutions.length === 1 ? "1 institution" : `${institutions.length} institutions`}</span>`}</p>` : ""}
      </header>
      ${institutions.length ? html`<table class="about-table about-institutions">
        <caption class="sr-only">When each institution last synced, and whether it needs attention</caption>
        <thead><tr><th scope="col">Institution</th><th scope="col">Last synced</th><th scope="col">Status</th></tr></thead>
        <tbody>${institutions.map((b, i) => html`<tr>
          <td><span class="institution" ${tipped(b.institution, `institution:${i} ${b.institution}`)}>${b.institution}</span></td>
          <td class="time">${b.last_synced_at ? whenShort(b.last_synced_at) : html`<span class="muted">Never</span>`}</td>
          <td>${chip(INSTITUTION[b.status] ?? ["neutral", b.status ?? "—"])}</td>
        </tr>`)}</tbody>
      </table>` : html`<p class="about-empty muted">No institutions</p>`}
    </section>`;
  },

  schedule(entries) {
    const values = Object.fromEntries(entries.map((e) => [e.key, e.value]));
    const jobs = JOBS.map(([key, name]) => [name, entries.find((e) => e.key === key)]).filter(([, e]) => e);
    return card("schedule", "Schedule", html`<table class="about-table about-schedule">
      <caption class="sr-only">The jobs the server runs by itself, and when each runs next</caption>
      <thead><tr><th scope="col">Job</th><th scope="col">When</th><th scope="col">Next run</th></tr></thead>
      <tbody>${jobs.map(([name, e]) => html`<tr><td ${tipped(`schedule.${e.key}`, `schedule:${e.key}`)}>${name}</td>
        <td>${withTags(describeWhen(e.key, values), !e.default && tag("Custom"))}</td>
        <td class="time">${e.next ? whenShort(e.next) : NONE}</td></tr>`)}</tbody></table>`,
    html`<button type="button" class="btn" data-variant="outline" data-size="sm" data-edit-schedule data-focus="edit-schedule">${raw(icon("pencil"))} Change the schedule</button>`);
  },

  async changeSchedule() {
    const { visit } = this;
    if (!this.entriesNow) return;
    const entries = await editSchedule(this.entriesNow);
    if (!entries || entries === this.entriesNow || visit !== this.visit || this.app.view !== this) return;
    this.entriesNow = entries;
    this.slot("schedule", this.schedule(entries));
    toast("success", "Schedule changed");
  },

  drawJobs() {
    const { runs } = this;
    const shown = this.allRuns ? runs : runs.slice(0, RUNS);
    this.slot("jobs", card("jobs", "Latest jobs", runs.length ? html`<table class="about-table about-jobs">
        <caption class="sr-only">The latest scheduled jobs; each opens on its details</caption>
        <thead><tr><th scope="col" class="col-toggle"><span class="sr-only">Details</span></th><th scope="col" class="col-job">Job</th>
          <th scope="col" class="col-time time">Started</th><th scope="col" class="col-status">Result</th><th scope="col">Message</th></tr></thead>
        ${shown.map((r, i) => this.run(r, i))}
      </table>` : html`<p class="about-empty muted">No jobs</p>`,
    runs.length > RUNS ? html`<button type="button" class="btn" data-variant="ghost" data-size="sm" data-all-runs data-focus="all-runs">${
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
    if (lines === null || lines === undefined) return html`<span class="muted">${waiting("Loading the log…")}</span>`;
    if (typeof lines === "string") return html`<span class="negative">${lines}</span>`;
    return lines.length ? logLines(lines) : html`<span class="muted">No log</span>`;
  },

  run(r, i) {
    const detail = this.detailOf(r);
    const key = this.keyOf(r);
    const id = `job-${i}`;
    const open = this.isOpen(r);
    return html`<tbody id="${id}">
      <tr>
        <td class="toggle-cell"><button type="button" class="btn" data-variant="ghost" data-size="icon-xs"
          data-toggle="${key}" data-focus="job-toggle:${key}" aria-controls="${id}" aria-expanded="${String(open)}"
          aria-label="${open ? "Hide" : "Show"} the details of ${jobName(r.job)}">${raw(icon("chevron-right"))}</button></td>
        <td ${tipped(r.job, `job:${key}`)}>${jobName(r.job)}</td>
        <td class="time">${whenShort(r.started_at)}</td>
        <td>${chip(RUN[r.status] ?? ["neutral", r.status])}</td>
        <td class="msg-cell">${detail ? syncSummary(detail) : r.message ? html`<span class="${r.status === "ok" ? "muted" : ""}">${r.message}</span>` : ""}</td>
      </tr>
      ${open ? html`${(detail ?? []).map((d, i) => html`<tr class="sub-row">
        <td></td>
        <td class="sub-name" ${tipped(d.institution, `name:${key} ${i} ${d.institution}`)}><span>${d.institution}</span></td>
        <td class="time"></td>
        <td>${chip(OUTCOME[d.outcome] ?? ["neutral", d.outcome], d.error ?? "", `outcome:${key} ${i} ${d.institution}`)}</td>
        <td class="msg-cell">${d.outcome === "ok"
          ? changes(d) || html`<span class="muted">No changes</span>`
          : d.error ?? ""}</td>
      </tr>`)}
      <tr class="sub-row"><td></td><td colspan="4" class="job-more">
        <p>${withTags(html`<span class="muted">${whenExact(r.started_at)} – ${whenExact(r.finished_at)}</span>`, tag(duration(new Date(r.finished_at) - new Date(r.started_at)), "Duration", `duration:${key}`))}</p>
        <div class="log-lines" data-job-log="${key}">${this.jobLog(key)}</div></td></tr>` : ""}
    </tbody>`;
  },

  drawChecks() {
    if (!this.app.state.server) return;
    const { checks } = this;
    const body = checks === "running" ? html`<p class="about-empty muted">${waiting("Checking…")}</p>`
      : typeof checks === "string" ? html`<p class="about-empty negative">${checks}</p>`
      : checks ? html`<table class="about-table about-checks"><caption class="sr-only">What the server checked</caption>
        <tbody>${checks.map((c) => html`<tr><td>${c.name}</td><td>${chip(CHECK[c.status] ?? ["neutral", c.status])}</td><td class="msg-cell">${c.detail}</td></tr>`)}</tbody></table>`
      : html`<p class="about-empty muted">Not run</p>`;
    this.slot("checks", card("checks", "Health checks", body, html`<button type="button" class="btn" data-variant="outline" data-size="sm" data-check data-focus="check"
      ${checks === "running" ? raw('aria-disabled="true"') : ""}>${raw(icon("list-checks"))} ${checks && checks !== "running" ? "Check again" : "Run the checks"}</button>`));
  },

  async runChecks() {
    if (this.checks === "running") return;
    const { visit } = this;
    this.checks = "running";
    this.drawChecks();
    announce("Checking");
    let found;
    try {
      found = (await api("GET", "/doctor")).checks;
    } catch (e) {
      found = messageOf(e);
    }
    if (visit !== this.visit) return;
    this.checks = found;
    this.drawChecks();
    if (Array.isArray(found)) announce(`${found.length} ${found.length === 1 ? "check" : "checks"} done`);
    else announce(found);
  },

  /** The log card's controls; the lines come with followLog. */
  drawLog() {
    const { log } = this;
    const sources = [["server", "Server"], ["client", "Client"]].filter(([id]) => id === "client" || this.app.state.server);
    this.slot("log", card("log", "Logs", html`
      <div class="log-controls">
        <div class="segmented" role="radiogroup" aria-label="Whose log">${sources.map(([id, name]) => html`<button type="button" role="radio"
          data-source="${id}" aria-checked="${String(id === log.source)}">${name}</button>`)}</div>
        <select class="select" id="log-level" aria-label="Which lines">${LEVELS.map(([value, name]) => html`<option value="${value}"
          ${value === log.level ? "selected" : ""}>${name}</option>`)}</select>
        <input class="input" type="search" id="log-text" placeholder="Filter" aria-label="Filter the lines" value="${log.text}" autocomplete="off" spellcheck="false">
      </div>
      <div class="log-lines log-box scrollbar" id="log-lines" tabindex="0" role="log" aria-live="off" aria-label="Log lines">${waiting("Loading the log…")}</div>
      <p class="log-foot muted" id="log-foot"></p>`,
    html`<label class="log-follow"><input class="input" type="checkbox" role="switch" id="log-follow" checked> Follow</label>
      <button type="button" class="btn" data-variant="ghost" data-size="sm" data-copy-log>Copy</button>`));
    $("#log-follow", this.root).addEventListener("change", (e) => this.setFollowing(e.target.checked));
    const box = $("#log-lines", this.root);
    box.addEventListener("scroll", () => {
      // The reader scrolled away from the newest line, or back to it. A box that shows
      // everything, or that has just been filled, was not scrolled.
      const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 24;
      const up = box.scrollTop < this.lastTop;
      this.lastTop = box.scrollTop;
      if (this.following && up && !atEnd) this.setFollowing(false);
      else if (!this.following && !up && atEnd) this.setFollowing(true);
    }, { passive: true });
    $("#log-level", this.root).addEventListener("change", (e) => {
      log.level = e.target.value;
      this.followLog();
    });
    $("#log-text", this.root).addEventListener("input", (e) => {
      log.text = e.target.value;
      this.drawLines();
      if (Array.isArray(this.entries)) {
        const n = this.matching().length;
        announce(n ? `${n.toLocaleString()} ${n === 1 ? "line" : "lines"}` : "No line matches");
      }
    });
  },

  /** Shows the other log in the same box: the card stays as it is, and so does the page. */
  pickLog(source) {
    const { log } = this;
    if (source === log.source) return;
    log.source = source;
    log.limit = LINES;
    for (const b of $$("[data-source]", this.root)) b.setAttribute("aria-checked", String(b.dataset.source === source));
    this.followLog();
  },

  /** Has the log's lines sent here from now on, the ones there are first. */
  followLog() {
    const { source, level, limit } = this.log;
    follower++;
    this.lost = null;
    this.setFollowing(true);
    invoke("follow_log", { id: follower, source, level, limit }).catch((e) => {
      this.entries = messageOf(e);
      this.drawLines();
    });
  },

  /** Whether the newest line stays in sight. Lines come either way. */
  setFollowing(on) {
    this.following = on;
    const toggle = $("#log-follow", this.root), box = $("#log-lines", this.root);
    if (toggle) toggle.checked = on;
    if (on && box) {
      this.behind = 0;
      box.scrollTop = box.scrollHeight;
      this.lastTop = box.scrollTop;
    }
    if (Array.isArray(this.entries)) this.drawFoot();
  },

  /** What the app sends of the log (`log-lines`; see app.rs). */
  hearLog({ id, kind, entries, missed, message }) {
    if (id !== follower || this.app.view !== this) return;
    if (kind === "failed") {
      this.entries = message;
      this.drawLines();
    } else if (kind === "lost") {
      if (this.lost === null) announce("Reconnecting"); // once, not at every retry
      this.lost = message ?? "";
      if (Array.isArray(this.entries)) this.drawFoot();
      else if (message) {
        this.entries = message;
        this.drawLines();
      }
    } else if (kind === "start") {
      this.lost = null;
      this.entries = entries;
      this.drawLines();
    } else {
      if (missed) {
        entries.push({ time: new Date().toISOString(), level: "WARNING",
          message: `${missed.toLocaleString()} ${missed === 1 ? "line" : "lines"} skipped` });
      }
      this.addLines(entries);
    }
  },

  /** Puts new lines under the ones shown, and takes as many off the top once there are plenty. */
  addLines(entries) {
    const box = $("#log-lines", this.root);
    if (!box || !Array.isArray(this.entries)) return;
    const matches = this.matcher();
    const shown = this.entries.some(matches);
    this.entries.push(...entries);
    // Read back through old lines, they stay where they are, up to a point.
    const most = this.following ? this.log.limit : 2 * MOST_LINES;
    const gone = this.entries.splice(0, Math.max(0, this.entries.length - most));
    const added = entries.filter(matches);
    if (!shown || entries.length >= most) {
      this.drawLines(); // in place of "No lines", or of every line
      return;
    }
    for (let n = gone.filter(matches).length; n > 0; n--) box.firstElementChild?.remove();
    box.append(fragment(logLines(added)));
    if (this.following) {
      box.scrollTop = box.scrollHeight;
      this.lastTop = box.scrollTop;
    } else {
      this.behind += added.length;
    }
    this.drawFoot();
  },


  /** Whether a line matches the filter. */
  matcher() {
    const words = this.log.text.toLowerCase().split(/\s+/).filter(Boolean);
    return (e) => words.every((w) => `${e.level} ${e.message}`.toLowerCase().includes(w));
  },

  /** The loaded lines that match the filter. */
  matching() {
    return this.entries.filter(this.matcher());
  },

  drawLines() {
    const box = $("#log-lines", this.root), foot = $("#log-foot", this.root);
    if (!box || this.entries === null) return;
    if (typeof this.entries === "string") {
      render(box, html`<span class="negative">${this.entries}</span>`);
      render(foot, html``);
      return;
    }
    const lines = this.matching();
    render(box, lines.length ? logLines(lines) : html`<span class="muted">${this.log.text.trim() ? "No line matches." : "No lines."}</span>`);
    this.behind = 0;
    if (this.following) box.scrollTop = box.scrollHeight;
    this.lastTop = box.scrollTop;
    this.drawFoot(lines.length);
  },

  drawFoot(count = this.matching().length) {
    const foot = $("#log-foot", this.root);
    if (!foot) return;
    const more = this.log.source === "server" && this.log.limit < MOST_LINES && this.entries.length >= this.log.limit;
    const link = (name, text) => html` · <button type="button" class="btn" data-variant="link" data-size="sm" ${raw(name)} data-focus="${name}">${text}</button>`;
    render(foot, html`${count.toLocaleString()} ${count === 1 ? "line" : "lines"}${
      this.behind ? link("data-latest-log", `${this.behind.toLocaleString()} new`) : ""}${
      more ? link("data-more-log", "Load older") : ""}${
      this.lost === null ? "" : html` · ${waiting("Reconnecting…")}`}`);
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
      <summary>${raw(icon("chevron-right"))}<h3>Server configuration</h3><span class="card-meta">${tag("Secrets redacted")}</span></summary>
      <pre class="log-lines" id="server-config">${waiting("Loading…")}</pre></details>`);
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
  },
};
