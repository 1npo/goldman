// Alerts: the budget and large-charge alerts the server has sent, newest first, as
// `goldman alerts list` shows them (GET /alerts).

import { api } from "../tauri.js";
import { $, html, render } from "../dom.js";
import { Table } from "../table.js";
import { fullDate, percent, when } from "../format.js";

/** What an alert was about, in words. */
function describe(a) {
  if (a.key.kind === "budget_threshold") {
    const category = a.category_name ?? "A budget";
    const reached = a.key.threshold === null ? "reached a threshold" : `reached ${percent(a.key.threshold)} of its cap`;
    return html`<span class="strong">${category}</span> ${reached}${a.key.period_start ? html` <span class="muted">in the period from ${fullDate(a.key.period_start)}</span>` : ""}`;
  }
  return html`<span class="strong">Large charge</span> ${a.subject ?? ""}${a.category_name ? html` <span class="muted">in ${a.category_name}</span>` : ""}`;
}

export default {
  id: "alerts",
  title: "Alerts",
  icon: "bell",
  needsServer: true,

  commands: {
    "alerts.sort": (v) => v.table.pickSort(),
    "alerts.sort.reverse": (v) => v.table.reverse(),
  },

  can() {
    return Boolean(this.table?.selected());
  },

  focus() {
    this.table?.focus();
  },

  mount(root, app) {
    this.root = root;
    this.app = app;
    this.table = new Table({
      label: "Alerts",
      key: (a) => JSON.stringify(a.key),
      columns: [
        { key: "when", label: "When", sort: (a) => a.sent_at ?? a.claimed_at, cell: (a) => html`<span class="nowrap">${when(a.sent_at ?? a.claimed_at)}</span>` },
        {
          key: "kind", label: "Kind", sort: (a) => a.key.kind,
          cell: (a) => html`<span class="badge" data-variant="outline">${a.key.kind === "budget_threshold" ? "Budget" : "Charge"}</span>`,
        },
        { key: "about", label: "Alert", className: "wide-cell", cell: (a) => describe(a) },
        {
          key: "status", label: "Status", sort: (a) => a.status,
          cell: (a) => (a.status === "sent" ? html`<span class="muted">sent</span>` : html`<span class="badge" data-variant="secondary">sending</span>`),
        },
      ],
    });
    return this.refresh();
  },

  async refresh() {
    const alerts = await api("GET", "/alerts");
    this.table.setRows(alerts.reverse());
    render(this.root, html`<div class="page wide">
      ${alerts.length ? html`<section class="card table-card"><div id="alerts"></div>
          <footer class="table-actions"><p class="muted small">The server emails an alert when a budget crosses one of its thresholds or a single charge is large; see <code>goldman alerts</code>.</p></footer>
        </section>`
        : html`<div class="empty-state">
          <h2>No alerts sent</h2>
          <p>The server emails an alert when a budget crosses one of its thresholds or a single charge is large. It needs <code>[email]</code> in its <code>config.toml</code>.</p>
        </div>`}
    </div>`);
    if (alerts.length) this.table.draw($("#alerts", this.root));
  },
};
