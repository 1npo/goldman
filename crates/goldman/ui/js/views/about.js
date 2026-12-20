// About: this app's version and the server's, the API version, this device, and how
// the server is doing (last syncs, Items that need attention, the webhook loop, the
// latest jobs).

import { api } from "../tauri.js";
import { html, raw, render, messageOf } from "../dom.js";
import { icon } from "../icons.js";
import { when } from "../format.js";
import { parseSyncSummary, resultTable, syncResultTable } from "../results.js";

const WEBHOOKS = {
  off: "Off",
  starting: "Starting",
  running: "Running",
  retrying: "Retrying",
  stopped: "Stopped",
};

export default {
  id: "about",
  title: "About",
  icon: "info",
  needsServer: false,

  mount(root, app) {
    this.root = root;
    this.app = app;
    return this.refresh();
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
    const hooks = status?.webhooks;
    render(this.root, html`<div class="page">
      <section class="card about-card">
        <header class="about-head">
          <img src="icon.svg" alt="" width="56" height="56">
          <div><h2>goldman</h2><p>Personal finance on a home server.</p></div>
        </header>
        <section>
          <dl class="facts">
            <dt>Client</dt><dd>goldman ${app.state.app_version}</dd>
            <dt>Server</dt><dd>${about ? `goldman ${about.app_version}` : "—"}
              ${about && about.app_version !== app.state.app_version
                ? html`<span class="badge" data-variant="outline">differs</span>` : ""}</dd>
            <dt>API</dt><dd>v${app.state.api_version}${about ? ` (server v${about.api_version})` : ""}</dd>
            <dt>This device</dt><dd>${about?.device ?? "—"}</dd>
            <dt>Server address</dt><dd>${app.state.server?.url ?? "not connected"}</dd>
          </dl>
        </section>
      </section>
      ${error ? html`<div class="alert" data-variant="destructive" role="alert">${raw(icon("circle-alert"))}<section>${error}</section></div>` : ""}
      ${status ? html`<section class="card">
        <header><h2>Server status</h2></header>
        <section>
          <dl class="facts">
            <dt>Last sync</dt><dd>${status.last_sync.length
              ? resultTable({
                caption: "When each bank last synced",
                columns: [
                  { label: "Institution", cell: (s) => s.institution },
                  { label: "Last synced", cell: (s) => when(s.last_synced_at) },
                ],
                rows: status.last_sync,
              })
              : "never"}</dd>
            <dt>Needs attention</dt><dd>${status.attention.length
              ? resultTable({
                caption: "Banks that need attention",
                columns: [
                  { label: "Institution", cell: (i) => i.institution_name ?? i.item_id },
                  { label: "Problem", cell: (i) => i.status },
                ],
                rows: status.attention,
              })
              : "nothing"}</dd>
            <dt>Waiting for a category</dt><dd>${status.review_count}</dd>
            <dt>Webhooks</dt><dd>${WEBHOOKS[hooks?.state] ?? hooks?.state ?? "—"}${hooks?.message ? html` <span class="muted">· ${hooks.message}</span>` : ""}</dd>
          </dl>
        </section>
      </section>
      <section class="card">
        <header><h2>Latest jobs</h2></header>
        <section>${jobs.runs.length ? html`<div class="table-container"><table class="table jobs-table">
          <thead><tr><th>Job</th><th>Started</th><th>Result</th></tr></thead>
          ${jobs.runs.map((r) => {
            // The numbers per bank, as a table; older runs only have them as text.
            const detail = r.detail?.length ? r.detail : parseSyncSummary(r.message);
            return html`<tbody><tr><td>${r.job}</td><td>${when(r.started_at)}</td>
              <td><span class="badge" data-variant="${r.status === "ok" ? "secondary" : "destructive"}">${r.status}</span>
                ${r.message && !detail ? html` <span class="muted">${r.message}</span>` : ""}</td></tr>
              ${detail ? html`<tr class="detail-row"><td colspan="3">${syncResultTable(detail)}</td></tr>` : ""}</tbody>`;
          })}
        </table></div>` : html`<p class="muted">No job has run yet.</p>`}</section>
      </section>` : ""}
    </div>`);
  },

  onServerEvent(name) {
    if (name === "job_finished" || name === "hello") this.refresh();
  },
};
