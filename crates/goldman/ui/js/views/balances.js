// Balances: every linked account with its newest balance, net worth now, and net worth
// over time (GET /balances), on a chart that zooms in time and in dollars (zoom.js).
// The balances are what each sync read from Plaid, not live.

import { api, invoke } from "../tauri.js";
import { $, $$, html, raw, render, messageOf, toast } from "../dom.js";
import { icon } from "../icons.js";
import { choose } from "../picker.js";
import { getPref, setPref } from "../prefs.js";
import { Table } from "../table.js";
import { chart, clearCharts, dayNumber, refreshTable } from "../chart.js";
import { ChartZoom } from "../zoom.js";
import { amountOf, cents, centsOf, day, dayOf, dayText, money, when } from "../format.js";

/** The day `months` before `text`; the month's last day when it has no such day. */
function monthsBefore(text, months) {
  const date = dayOf(text);
  const [year, month] = [date.getUTCFullYear(), date.getUTCMonth() - months];
  const last = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
  return dayText(new Date(Date.UTC(year, month, Math.min(date.getUTCDate(), last))));
}

/** How many accounts' balances make up Assets, or Liabilities: one with no balance, or
 * not in dollars, has no `worth` and is in neither. */
export function accountsIn(rows, liability) {
  const n = rows.filter((r) => r.worth && r.liability === liability).length;
  return n === 1 ? "in 1 account" : `across ${n.toLocaleString()} accounts`;
}

/** The chart's ranges, each ending at the last reading: how far back each starts. */
const RANGES = [
  { id: "1m", label: "1M", name: "One month", from: (last) => monthsBefore(last, 1) },
  { id: "3m", label: "3M", name: "Three months", from: (last) => monthsBefore(last, 3) },
  { id: "6m", label: "6M", name: "Six months", from: (last) => monthsBefore(last, 6) },
  { id: "ytd", label: "YTD", name: "This year so far", from: (last) => `${last.slice(0, 4)}-01-01` },
  { id: "1y", label: "1Y", name: "One year", from: (last) => monthsBefore(last, 12) },
  { id: "all", label: "All", name: "Everything", from: () => null },
];

/** Whether `day` is within [from, to], in days since 1970. */
export function isWithin(day, [from, to]) {
  return dayNumber(day) >= from && dayNumber(day) <= to;
}

/** A range's button. One that reaches past the readings can still be reached, so that
 * its tip says why it does nothing. */
export function rangeButton({ id, label, name, open }) {
  return html`<button type="button" role="radio" data-range="${id}" data-focus="range:${id}" aria-label="${label}, ${name}"
    ${open ? "" : raw('aria-disabled="true" title="The readings don\'t go back that far"')}>${label}</button>`;
}

/** The chart's buttons: [what ChartZoom.can() calls it, icon, label, run, command]. */
const ZOOM_BUTTONS = {
  Time: [
    ["earlier", "chevron-left", "Earlier", (z) => z.pan(-0.5)],
    ["timeOut", "minus", "Show more time", (z) => z.zoomOut(), "balances.zoom-out"],
    ["timeIn", "plus", "Show less time", (z) => z.zoomIn(), "balances.zoom-in"],
    ["later", "chevron-right", "Later", (z) => z.pan(0.5)],
  ],
  Dollars: [
    ["dollarsOut", "minus", "Show more dollars", (z) => z.dollarsOut()],
    ["dollarsIn", "plus", "Show fewer dollars", (z) => z.dollarsIn()],
  ],
};

export default {
  id: "balances",
  title: "Balances",
  icon: "landmark",
  needsServer: true,

  commands: {
    "balances.show-transactions": (v) => v.showTransactions(),
    "balances.sort.reverse": (v) => v.table.reverse(),
    "balances.range": (v) => v.pickRange(),
    "balances.zoom-in": (v) => v.zoom.zoomIn(),
    "balances.zoom-out": (v) => v.zoom.zoomOut(),
    "balances.zoom-reset": (v) => v.showRange("all"),
  },

  /** Kept while the app runs, so the chart is as it was when the view comes back. */
  zoom: null,
  /** Whether the table shows in the chart's place: there is nothing to zoom then. */
  tabled: false,
  /** The range shown: an id, or null once the user zoomed or panned away from it. */
  range: undefined,

  can(id) {
    switch (id) {
      case "balances.range": return this.hasChart();
      case "balances.zoom-in": return this.hasChart() && !this.tabled && this.zoom.can().timeIn;
      case "balances.zoom-out": return this.hasChart() && !this.tabled && this.zoom.can().timeOut;
      case "balances.zoom-reset": return this.hasChart() && this.zoom.can().reset;
      default: return Boolean(this.table?.selected());
    }
  },

  /** A line needs two days. */
  hasChart() {
    return (this.data?.series.length ?? 0) > 1;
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
    if (this.hasChart()) this.loadZoom();
    this.draw();
  },

  /** Gives the zoom the points; a range moves along with the last reading. */
  loadZoom() {
    this.zoom ??= new ChartZoom({
      changed: () => {
        const shown = String(this.zoom.view.x);
        this.range = this.ranges().find((r) => r.open && String(this.windowFrom(r.start)) === shown)?.id ?? null;
        this.syncZoom();
      },
    });
    this.zoom.setPoints(this.data.series.map((p) => ({ x: dayNumber(p.day), y: amountOf(p.worth.net) })));
    if (this.range === undefined) this.range = getPref("balances.range", "all");
    if (this.range === null) return;
    const open = this.ranges().find((r) => r.id === this.range && r.open) ?? { id: "all", start: null };
    this.range = open.id;
    this.zoom.view = { ...this.zoom.view, x: this.windowFrom(open.start) };
  },

  /** The ranges, each with its first day; one that reaches past the data isn't `open`. */
  ranges() {
    const { series } = this.data;
    return RANGES.map((r) => {
      const start = r.from(series.at(-1).day);
      return { ...r, start, open: start === null || start > series[0].day };
    });
  },

  windowFrom(start) {
    return start && this.zoom.days([dayNumber(start), dayNumber(this.data.series.at(-1).day)]);
  },

  /** Shows range `id`, with the dollars fitted to it, and remembers it. */
  showRange(id) {
    const { start } = this.ranges().find((r) => r.id === id);
    this.zoom.set({ x: this.windowFrom(start), y: null });
    this.range = id;
    setPref("balances.range", id);
    this.syncZoom();
  },

  async pickRange() {
    const id = await choose({
      title: "Show net worth over",
      items: this.ranges().filter((r) => r.open).map((r) => ({ value: r.id, label: r.name, detail: r.label })),
      current: this.range ?? undefined,
    });
    if (id !== null) this.showRange(id);
  },

  /** The controls and the net worth tile, after the chart's view changed. */
  syncZoom() {
    const root = this.root;
    if (!$("#worth-chart", root)) return;
    const can = this.zoom.can();
    for (const b of $$("[data-zoom]", root)) b.disabled = !can[b.dataset.zoom];
    for (const b of $$("[data-range]", root)) b.setAttribute("aria-checked", String(b.dataset.range === this.range));
    render($("#worth-moved", root), this.moved());
    refreshTable($("#worth-chart", root));
  },

  /** How net worth moved between the first and the last reading in view. */
  moved() {
    const { series } = this.data;
    if (series.length < 2) return "";
    const inView = series.filter((p) => isWithin(p.day, this.zoom.x));
    if (inView.length < 2) return "";
    const [first, last] = [inView[0], inView.at(-1)];
    const by = cents(centsOf(last.worth.net) - centsOf(first.worth.net));
    const down = amountOf(by) < 0;
    return html`<span class="${down ? "negative" : "positive"}">${down ? "" : "+"}${money(by)}</span> ${
      last === series.at(-1) ? `since ${day(first.day)}` : `from ${day(first.day)} to ${day(last.day)}`}`;
  },

  zoomControls() {
    const button = (id, glyph, label, command) => html`<button type="button" class="btn" data-variant="outline" data-size="icon-sm"
      data-zoom="${id}" data-focus="zoom:${id}" aria-label="${label}" title="${label}${command ? this.app.keyHint(command) : ""}">${raw(icon(glyph))}</button>`;
    const text = (id, label, title) => html`<button type="button" class="btn" data-variant="outline" data-size="sm"
      data-zoom="${id}" data-focus="zoom:${id}" title="${title}">${label}</button>`;
    return html`<div class="chart-controls">
      <div class="segmented" role="radiogroup" aria-label="Range" title="Range${this.app.keyHint("balances.range")}">
        ${this.ranges().map(rangeButton)}
      </div>
      <div class="zoom-groups">${Object.entries(ZOOM_BUTTONS).map(([group, buttons]) => html`<div class="zoom-group" role="group" aria-label="${group}">
        <span class="muted small">${group}</span>
        ${buttons.map(([id, glyph, label, , command]) => button(id, glyph, label, command))}
        ${group === "Dollars" ? text("fit", "Fit", "Fit the dollars to the days shown") : ""}</div>`)}
      ${text("reset", "Reset", `Show everything${this.app.keyHint("balances.zoom-reset")}`)}</div>
    </div>`;
  },

  wireZoom() {
    const run = Object.fromEntries(Object.values(ZOOM_BUTTONS).flat().map(([id, , , go]) => [id, go]));
    run.fit = (z) => z.fitDollars();
    run.reset = () => this.showRange("all");
    for (const b of $$("[data-zoom]", this.root)) {
      b.addEventListener("click", () => run[b.dataset.zoom](this.zoom));
    }
    for (const b of $$("[data-range]", this.root)) {
      b.addEventListener("click", () => {
        if (b.getAttribute("aria-disabled") !== "true") this.showRange(b.dataset.range);
      });
    }
  },

  draw() {
    clearCharts();
    const { rows, net_worth: now, series } = this.data;
    render(this.root, html`<div class="page wide">
      ${rows.length ? html`
        <section class="stats" aria-label="Net worth">
          <div class="stat"><span>Assets</span><strong>${money(now.assets)}</strong>
            <small class="muted">${accountsIn(rows, false)}</small></div>
          <div class="stat"><span>Liabilities</span><strong>${money(now.liabilities)}</strong>
            <small class="muted">${accountsIn(rows, true)}</small></div>
          <div class="stat"><span>Net worth</span><strong class="${amountOf(now.net) < 0 ? "negative" : ""}">${money(now.net)}</strong>
            <small class="muted" id="worth-moved">${this.moved()}</small></div>
        </section>
        ${series.length > 1 ? html`<section class="card">
          <header class="card-head"><h3>Net worth over time</h3></header>
          ${this.zoomControls()}
          <canvas class="chart-medium" id="worth-chart"></canvas>
        </section>` : ""}
        <section class="card table-card">
          <header class="card-head"><h3>Overview</h3></header>
          <div id="accounts"></div>
        </section>`
        : html`<div class="empty-state">
          <h2>No accounts yet</h2>
          <p>Balances will appear after the first sync.</p>
          <button type="button" class="btn" id="link-new">${raw(icon("plus"))} Link an account</button>
          <p>Link an institution with <code>goldman link</code>.</p>
        </div>`}
    </div>`);
    if (!rows.length) {
      // As Institutions' button does (`institutions.link`).
      $("#link-new", this.root).addEventListener("click", () => invoke("open_link", { itemId: null })
        .catch((e) => toast("error", "The Link window did not open", messageOf(e))));
      return;
    }
    this.table.draw($("#accounts", this.root));
    if (series.length > 1) {
      const canvas = $("#worth-chart", this.root);
      chart(canvas, {
        label: "Net worth over time; the arrow keys pan it",
        table: {
          key: "net-worth", head: "Date", values: ["Net worth"],
          heading: canvas.closest("section").querySelector(".card-head"),
          label: "Net worth over time",
          // The range says which readings the table holds; zooming is the chart's alone.
          keep: (row) => isWithin(row.day, this.zoom.x),
          shown: (table) => {
            this.tabled = table;
            $(".zoom-groups", this.root).hidden = table;
          },
        },
        type: "line",
        rows: series.map((p) => ({ day: p.day, net: amountOf(p.worth.net) })),
        series: {
          net: {
            label: "Net worth",
            color: "var(--chart-3)",
            fill: "color-mix(in oklab, var(--chart-3) 22%, transparent)",
            // A dot for each reading, until there are so many that they run together.
            dataset: { fill: true, pointRadius: () => (this.zoom.inView() > 90 ? 0 : 2), tension: 0 },
          },
        },
        timeline: true,
        zero: false,
        zoom: this.zoom,
      });
      this.wireZoom();
      this.syncZoom();
    }
  },

  showTransactions() {
    const r = this.table.selected();
    if (!r) return;
    this.app.go("transactions", { filters: { account_id: r.account.account_id } });
  },
};
