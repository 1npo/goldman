// Balances: every linked account with its newest balance, net worth now, and net worth
// over time (GET /balances). The balances are what each sync read from Plaid, not live.

import { api } from "../tauri.js";
import { $, html, render } from "../dom.js";
import { Table } from "../table.js";
import { chart, clearCharts } from "../chart.js";
import { amountOf, cents, day, money, when } from "../format.js";

const centsOf = (m) => Math.round(Number(m.amount) * 100);

export default {
  id: "balances",
  title: "Balances",
  icon: "landmark",
  needsServer: true,

  commands: {
    "balances.show-transactions": (v) => v.showTransactions(),
    "balances.sort": (v) => v.table.pickSort(),
    "balances.sort.reverse": (v) => v.table.reverse(),
  },

  can() {
    return Boolean(this.table?.selected());
  },

  focus() {
    this.table?.focus();
  },

  unmount() {
    clearCharts();
  },

  mount(root, app) {
    this.root = root;
    this.app = app;
    this.table = new Table({
      label: "Accounts",
      key: (r) => r.account.account_id,
      activate: () => this.showTransactions(),
      columns: [
        { key: "institution", label: "Institution", sort: (r) => r.institution, cell: (r) => r.institution },
        {
          key: "account", label: "Account", sort: (r) => r.account.name,
          cell: (r) => html`<span class="strong">${r.account.name}</span>${r.account.mask ? html` <span class="muted mono">··${r.account.mask}</span>` : ""}`,
        },
        {
          key: "type", label: "Type", sort: (r) => r.account.subtype ?? r.account.kind,
          cell: (r) => html`<span class="muted">${r.account.subtype ?? r.account.kind}</span>`,
        },
        {
          key: "worth", label: "Balance", align: "end", sort: (r) => amountOf(r.worth),
          cell: (r) => html`<span class="${r.worth && amountOf(r.worth) < 0 ? "negative" : ""}">${money(r.worth)}</span>`,
        },
        { key: "available", label: "Available", align: "end", sort: (r) => amountOf(r.snapshot?.available), cell: (r) => money(r.snapshot?.available) },
        { key: "limit", label: "Limit", align: "end", sort: (r) => amountOf(r.snapshot?.limit), cell: (r) => money(r.snapshot?.limit) },
        {
          key: "updated", label: "Updated", sort: (r) => r.snapshot?.taken_at,
          cell: (r) => html`<span class="nowrap ${r.snapshot ? "" : "muted"}">${r.snapshot ? when(r.snapshot.taken_at) : "never"}</span>`,
        },
      ],
    });
    return this.refresh();
  },

  async refresh() {
    this.data = await api("GET", "/balances");
    this.table.setRows(this.data.rows);
    this.draw();
  },

  draw() {
    clearCharts();
    const { rows, net_worth: now, series } = this.data;
    const first = series[0];
    const last = series.at(-1);
    const moved = first && last && first !== last ? cents(centsOf(last.worth.net) - centsOf(first.worth.net)) : null;
    render(this.root, html`<div class="page wide">
      ${rows.length ? html`
        <section class="stats" aria-label="Net worth">
          <div class="stat"><span>Assets</span><strong>${money(now.assets)}</strong>
            <small class="muted">bank and investment accounts</small></div>
          <div class="stat"><span>Liabilities</span><strong>${money(now.liabilities)}</strong>
            <small class="muted">cards and loans</small></div>
          <div class="stat"><span>Net worth</span><strong class="${amountOf(now.net) < 0 ? "negative" : ""}">${money(now.net)}</strong>
            <small class="muted">${moved ? html`<span class="${amountOf(moved) < 0 ? "negative" : "positive"}">${amountOf(moved) < 0 ? "" : "+"}${money(moved)}</span> since ${day(first.day)}` : "assets less liabilities"}</small></div>
        </section>
        <section class="card">
          <header class="card-head"><h3>Net worth over time</h3>
            <p class="muted">At the end of each day a sync read balances; accounts not read that day count at their latest reading.</p></header>
          ${series.length > 1 ? html`<canvas class="chart-medium" id="worth-chart"></canvas>`
            : html`<p class="card-empty muted">The line starts after a second day of syncs.</p>`}
        </section>
        <section class="card table-card">
          <div id="accounts"></div>
          <footer class="table-actions"><p class="muted small">The balances the banks last gave Plaid, read at each sync; not live. Accounts in other currencies are left out of the totals.</p></footer>
        </section>`
        : html`<div class="empty-state">
          <h2>No accounts yet</h2>
          <p>Link a bank with <code>goldman link</code>; its balances appear after the first sync.</p>
        </div>`}
    </div>`);
    if (!rows.length) return;
    this.table.draw($("#accounts", this.root));
    if (series.length > 1) {
      chart($("#worth-chart", this.root), {
        type: "line",
        rows: series.map((p) => ({ day: p.day, net: amountOf(p.worth.net) })),
        series: {
          net: {
            label: "Net worth",
            color: "var(--chart-3)",
            fill: "color-mix(in oklab, var(--chart-3) 22%, transparent)",
            dataset: { fill: true, pointRadius: 2, tension: 0 },
          },
        },
        timeline: true,
        zero: false,
      });
    }
  },

  showTransactions() {
    const r = this.table.selected();
    if (!r) return;
    this.app.go("transactions", { filters: { account_id: r.account.account_id } });
  },
};
