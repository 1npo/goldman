// About: this app's version and the server's, the API version, this device, and how
// the server is doing (the webhook loop, each institution's last sync and status, the latest
// jobs).
//
// One layout for the whole page: every card has the same header and is made of rows
// with a hairline between them, whether the rows are facts (`.about-facts`: a fixed
// label column) or a table (`.about-table`). No table sits inside another: a sync job's
// institutions are rows of the jobs table, under the job, in the same columns.

import { api } from "../tauri.js";
import { html, raw, render, messageOf, $$ } from "../dom.js";
import { icon } from "../icons.js";
import { whenShort } from "../format.js";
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

export default {
  id: "about",
  title: "About",
  icon: "info",
  needsServer: false,

  mount(root, app) {
    this.root = root;
    this.app = app;
    // Which jobs' institutions are shown, by job and start, so a refresh keeps them.
    this.open = new Map();
    root.addEventListener("click", (e) => {
      const button = e.target.closest("[data-toggle]");
      if (button) this.toggle(button);
    });
    return this.refresh();
  },

  toggle(button) {
    const open = button.getAttribute("aria-expanded") !== "true";
    this.open.set(button.dataset.toggle, open);
    button.setAttribute("aria-expanded", String(open));
    button.setAttribute("aria-label", `${open ? "Hide" : "Show"} each institution's sync`);
    for (const row of $$(`#${button.getAttribute("aria-controls")} .sub-row`, this.root)) row.hidden = !open;
  },

  async refresh() {
    const app = this.app;
    let about = null;
    let status = null;
    let jobs = null;
    let error = null;
    if (app.state.server) {
      try {
        [about, status, jobs] = await Promise.all([
          api("GET", "/about"), api("GET", "/status"), api("GET", "/jobs?limit=5"),
        ]);
      } catch (e) {
        error = messageOf(e);
      }
    }
    render(this.root, html`<div class="page about-page">
      ${this.identity(about)}
      ${error ? html`<div class="alert" data-variant="destructive" role="alert">${raw(icon("circle-alert"))}<section>${error}</section></div>` : ""}
      ${status ? html`${this.server(status)}${this.institutions(status)}${this.jobs(jobs)}`
        : !app.state.server ? html`<section class="card about-card">
          <header><h2>Server</h2></header>
          <p class="about-empty muted">Not connected. Connect to a server to see its institutions and jobs.</p>
        </section>` : ""}
    </div>`);
  },

  identity(about) {
    const state = this.app.state;
    return html`<section class="card about-card" aria-labelledby="about-goldman">
      <header class="about-brand">
        <span class="logo" aria-hidden="true"></span>
        <h2 id="about-goldman">goldman</h2>
      </header>
      <dl class="about-facts">
        <div><dt>Client</dt><dd>${state.app_version} (API v${state.api_version})</dd></div>
        <div><dt>Server</dt><dd>${about ? `${about.app_version} (API v${about.api_version})` : html`<span class="muted">—</span>`}${about && about.app_version !== state.app_version
          ? html` ${chip(["warn", "Differs from the client"])}` : ""}</dd></div>
        <div><dt>This device</dt><dd>${about?.device ?? html`<span class="muted">—</span>`}</dd></div>
        <div><dt>Server address</dt><dd>${state.server?.url ? html`<span class="mono">${state.server.url}</span>` : html`<span class="muted">Not connected</span>`}</dd></div>
      </dl>
    </section>`;
  },

  server(status) {
    const hooks = status.webhooks;
    const review = status.review_count;
    return html`<section class="card about-card" aria-labelledby="about-server">
      <header><h2 id="about-server">Server</h2></header>
      <dl class="about-facts">
        <div><dt>Webhooks</dt><dd>${chip(WEBHOOKS[hooks?.state] ?? ["neutral", hooks?.state ?? "—"])}
          ${hooks?.message ? html`<p class="fact-note muted">${hooks.message}</p>` : ""}</dd></div>
        <div><dt>Waiting for a category</dt><dd>${review ? `${review} transaction${review === 1 ? "" : "s"}` : html`<span class="muted">None</span>`}</dd></div>
        ${status.environment ? html`<div><dt>Plaid environment</dt><dd>${ENVIRONMENT[status.environment] ?? status.environment}</dd></div>` : ""}
      </dl>
    </section>`;
  },

  institutions(status) {
    const institutions = status.last_sync;
    const troubled = institutions.filter((b) => b.status && b.status !== "ok").length;
    return html`<section class="card about-card" aria-labelledby="about-institutions">
      <header><h2 id="about-institutions">Institutions</h2>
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

  jobs(jobs) {
    const runs = jobs?.runs ?? [];
    return html`<section class="card about-card" aria-labelledby="about-jobs">
      <header><h2 id="about-jobs">Latest jobs</h2>
        ${runs.length ? html`<p class="card-meta muted">The last ${runs.length === 1 ? "run" : `${runs.length} runs`}</p>` : ""}
      </header>
      ${runs.length ? html`<table class="about-table about-jobs">
        <caption class="sr-only">The latest scheduled jobs; a sync lists each institution beneath it</caption>
        <thead><tr><th scope="col" class="col-toggle"><span class="sr-only">Institutions</span></th><th scope="col" class="col-job">Job</th>
          <th scope="col" class="col-time time">Started</th><th scope="col" class="col-status">Result</th><th scope="col">Message</th></tr></thead>
        ${runs.map((r, i) => this.run(r, i))}
      </table>` : html`<p class="about-empty muted">No job has run yet.</p>`}
    </section>`;
  },

  run(r, i) {
    // The numbers per bank; older runs only have them as text.
    const detail = r.detail?.length ? r.detail : parseSyncSummary(r.message);
    const key = `${r.job}@${r.started_at}`;
    const id = `job-${i}`;
    // Collapsed, unless an institution had a problem.
    const open = this.open.get(key) ?? Boolean(detail?.some((d) => d.outcome !== "ok"));
    return html`<tbody id="${id}">
      <tr>
        <td class="toggle-cell">${detail ? html`<button type="button" class="btn" data-variant="ghost" data-size="icon-xs"
          data-toggle="${key}" aria-controls="${id}" aria-expanded="${String(open)}"
          aria-label="${open ? "Hide" : "Show"} each bank's sync">${raw(icon("chevron-right"))}</button>` : ""}</td>
        <td title="${r.job}">${jobName(r.job)}<span class="job-when muted">${whenShort(r.started_at)}</span></td>
        <td class="time">${whenShort(r.started_at)}</td>
        <td>${chip(RUN[r.status] ?? ["neutral", r.status])}</td>
        <td class="msg-cell">${detail ? syncSummary(detail) : r.message ? html`<span class="${r.status === "ok" ? "muted" : ""}">${r.message}</span>` : ""}</td>
      </tr>
      ${(detail ?? []).map((d) => html`<tr class="sub-row" ${open ? "" : "hidden"}>
        <td></td>
        <td class="sub-name" title="${d.institution}"><span>${d.institution}</span></td>
        <td class="time"></td>
        <td>${chip(OUTCOME[d.outcome] ?? ["neutral", d.outcome], d.error ?? "")}</td>
        <td class="msg-cell">${d.outcome === "ok"
          ? changes(d) || html`<span class="muted">No changes</span>`
          : d.error ?? (d.outcome === "needs_login" ? "Log in again in Institutions" : "Failed")}</td>
      </tr>`)}
    </tbody>`;
  },

  onServerEvent(name) {
    if (name === "job_finished" || name === "hello") this.refresh();
  },
};
