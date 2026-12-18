// Analytics: five views of a period's spending (Overview, Trends, Spending, Recurring,
// Anomalies) under a headline strip. The period is the one Budgets shows (period.js).
// The server works out every figure (GET /analytics); this only lays them out. Enter
// (or T) on a row opens Transactions filtered to it.

import { api } from "../tauri.js";
import { $, $$, html, raw, render } from "../dom.js";
import { icon } from "../icons.js";
import { Table } from "../table.js";
import { chart, clearCharts, sparkline } from "../chart.js";
import {
  addDays, amountOf, cents, change, day, money, monthShort, percent, periodName,
} from "../format.js";
import {
  bindPeriodHead, elapsed, nextKind, periodHead, periodQuery, showPeriod, shown, stepPeriod,
} from "../period.js";

const TABS = [
  { id: "overview", label: "Overview" },
  { id: "trends", label: "Trends" },
  { id: "spending", label: "Spending" },
  { id: "recurring", label: "Recurring" },
  { id: "anomalies", label: "Anomalies" },
];

const PACE = {
  ok: ["ok", "On pace", "secondary"],
  watch: ["near", "A little ahead", "outline"],
  ahead: ["over", "Ahead of pace", "destructive"],
  over: ["over", "Over the cap", "destructive"],
};

const BUCKETS = {
  fixed: ["Fixed", "housing, utilities, subscriptions, health"],
  variable: ["Variable", "groceries, transport, and the rest"],
  discretionary: ["Discretionary", "dining, entertainment, shopping, travel"],
};

const CADENCE = {
  weekly: "Weekly", biweekly: "Every 2 weeks", monthly: "Monthly", quarterly: "Quarterly", annual: "Yearly",
};

const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/** Money as whole cents, for sums and differences of the server's amounts. */
const centsOf = (m) => Math.round(Number(m.amount) * 100);

/** The first and last day of a period, as Transactions filters take them. */
const daysOf = (p) => ({ since: p.start, until: addDays(p.end, -1) });

export default {
  id: "analytics",
  title: "Analytics",
  icon: "chart-column",
  needsServer: true,

  tab: "overview",

  commands: {
    "analytics.period.previous": (v) => v.move(() => stepPeriod(v.data.period, -1)),
    "analytics.period.next": (v) => v.move(() => stepPeriod(v.data.period, 1)),
    "analytics.period.current": (v) => v.move(() => showPeriod(shown.kind, null)),
    "analytics.period.kind": (v) => v.move(nextKind),
    "analytics.tab.next": (v) => v.stepTab(1),
    "analytics.tab.previous": (v) => v.stepTab(-1),
    "analytics.show-transactions": (v) => v.showTransactions(),
    "analytics.sort": (v) => v.active?.pickSort(),
    "analytics.sort.reverse": (v) => v.active?.reverse(),
  },

  can(id) {
    if (!this.data) return false;
    if (["analytics.show-transactions", "analytics.sort", "analytics.sort.reverse"].includes(id)) {
      return Boolean(this.active?.selected());
    }
    return true;
  },

  focus() {
    this.active?.focus();
  },

  unmount() {
    clearCharts();
  },

  mount(root, app) {
    this.root = root;
    this.app = app;
    this.data = null;
    return this.refresh();
  },

  async refresh() {
    const [data, categories] = await Promise.all([
      api("GET", `/analytics?${periodQuery()}`),
      api("GET", "/categories"),
    ]);
    this.data = data;
    this.categoryIds = new Map(categories.map((c) => [c.name.toLowerCase(), c.id]));
    this.draw();
  },

  async move(change) {
    change();
    await this.refresh();
  },

  stepTab(direction) {
    const at = TABS.findIndex((t) => t.id === this.tab);
    this.tab = TABS[(at + direction + TABS.length) % TABS.length].id;
    this.draw();
    $(`[role="tab"][data-tab="${this.tab}"]`, this.root)?.focus();
  },

  draw() {
    clearCharts();
    const d = this.data;
    const p = d.period;
    const hint = (id) => this.app.keyHint(id);
    render(this.root, html`<div class="page wide">
      <header class="view-head">${periodHead(p, "analytics", hint)}</header>
      ${this.headline()}
      <div class="tabs analytics-tabs" data-tabs-initialized="true">
        <nav role="tablist" aria-label="Analytics views" title="Next view${hint("analytics.tab.next")}">
          ${TABS.map((t) => html`<button type="button" role="tab" id="tab-${t.id}" data-tab="${t.id}"
            aria-controls="panel" aria-selected="${String(t.id === this.tab)}" tabindex="${t.id === this.tab ? "0" : "-1"}">${t.label}</button>`)}
        </nav>
      </div>
      <div role="tabpanel" id="panel" aria-labelledby="tab-${this.tab}" class="analytics-panel"></div>
    </div>`);
    bindPeriodHead(this.root, p, () => this.refresh());
    const tablist = $('[role="tablist"]', this.root);
    for (const b of $$('[role="tab"]', tablist)) {
      b.addEventListener("click", () => {
        this.tab = b.dataset.tab;
        this.draw();
      });
    }
    tablist.addEventListener("keydown", (e) => {
      const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (!step) return;
      e.preventDefault();
      this.stepTab(step);
    });
    this.tables = [];
    this.active = null;
    const panel = $("#panel", this.root);
    this[this.tab](panel);
    this.active = this.tables[0] ?? null;
  },

  /** A table for the panel: the one last focused is the one the commands act on. */
  table(root, options) {
    const t = new Table(options);
    t.options = options;
    this.tables.push(t);
    t.setRows(options.rows);
    t.draw(root);
    root.addEventListener("focusin", () => { this.active = t; });
    return t;
  },

  /** Spent, budget left, savings rate, and the projection, over every view. */
  headline() {
    const i = this.data.insights;
    const left = i.budget_remaining;
    const projection = i.projection;
    const gone = elapsed(this.data.period);
    return html`<section class="stats" aria-label="Headline">
      <div class="stat"><span>Spent${gone === null ? "" : " so far"}</span><strong>${money(i.spent)}</strong>
        <small class="muted">${gone === null ? periodName(this.data.period) : `${percent(gone)} of the ${shown.kind} gone`}</small></div>
      <div class="stat"><span>Budget left</span>
        <strong class="${left && amountOf(left) < 0 ? "negative" : ""}">${left ? money(left) : "—"}</strong>
        <small class="muted">${left ? "across the budgeted categories" : `No ${shown.kind}ly budgets`}</small></div>
      <div class="stat"><span>Savings rate</span><strong>${i.savings_rate === null ? "—" : percent(i.savings_rate)}</strong>
        <small class="muted">${money(i.income)} came in</small></div>
      <div class="stat"><span>Projected</span><strong>${projection ? money(projection.total) : "—"}</strong>
        <small class="muted">${projection
          ? (projection.budget ? `against ${money(projection.budget)} budgeted` : "by the end of the period")
          : "only for the current period"}</small></div>
    </section>`;
  },

  // --- Overview: budgets against the calendar, and the projection -------------------

  overview(panel) {
    const i = this.data.insights;
    const gone = elapsed(this.data.period);
    render(panel, html`<div class="analytics-grid">
      <section class="card table-card span-2">
        <header class="card-head"><h3>Budgets against the calendar</h3>
          <p class="muted">${gone === null
            ? "How much of each cap the period used."
            : "The line is how much of the period is gone: a bar past it is spending faster than time passes."}</p></header>
        ${i.pace.length ? html`<div id="pace"></div>` : html`<p class="card-empty muted">No ${shown.kind}ly budgets. Add one in Budgets.</p>`}
      </section>
      ${i.projection ? this.projection(i.projection) : ""}
    </div>`);
    if (!i.pace.length) return;
    this.table($("#pace", panel), {
      label: "Budgets against the calendar",
      rows: i.pace,
      key: (l) => String(l.status.category.id),
      activate: () => this.showTransactions(),
      columns: [
        { key: "category", label: "Category", sort: (l) => l.status.category.name, cell: (l) => html`<span class="strong">${l.status.category.name}</span>` },
        { key: "spent", label: "Spent", align: "end", sort: (l) => amountOf(l.status.spent), cell: (l) => money(l.status.spent) },
        { key: "cap", label: "Cap", align: "end", sort: (l) => amountOf(l.status.budget.cap), cell: (l) => money(l.status.budget.cap) },
        {
          key: "fraction", label: "Used", sort: (l) => l.status.fraction, className: "bar-cell",
          cell: (l) => html`<div class="bar-with-value">
            <div class="budget-bar" data-level="${PACE[l.level][0]}" role="presentation">
              <span data-width="${(Math.min(l.status.fraction, 1) * 100).toFixed(1)}"></span>
              ${gone === null ? "" : html`<i data-left="${(l.elapsed * 100).toFixed(1)}" title="Today"></i>`}
            </div><span class="num">${percent(l.status.fraction)}</span></div>`,
        },
        {
          key: "pace", label: "Pace", sort: (l) => l.gap,
          cell: (l) => html`<span class="badge" data-variant="${PACE[l.level][2]}">${PACE[l.level][1]}</span>`,
        },
      ],
      category: (l) => l.status.category.id,
    });
  },

  projection(pr) {
    const rest = cents(centsOf(pr.total) - centsOf(pr.spent) - centsOf(pr.upcoming));
    const over = pr.budget && amountOf(pr.total) > amountOf(pr.budget);
    const ofBudget = pr.budget && amountOf(pr.budget) > 0 ? amountOf(pr.total) / amountOf(pr.budget) : null;
    return html`<section class="card projection">
      <header class="card-head"><h3>Where the ${shown.kind} is heading</h3>
        <p class="muted">What is spent, the recurring charges still due, and the last two weeks' daily rate for the days left.</p></header>
      <dl class="sum">
        <dt>Spent so far</dt><dd>${money(pr.spent)}</dd>
        <dt>Recurring still due</dt><dd>${money(pr.upcoming)}</dd>
        <dt>${money(pr.daily_rate)} a day × ${pr.days_left} ${pr.days_left === 1 ? "day" : "days"} left</dt><dd>${money(rest)}</dd>
        <dt class="total">Projected</dt><dd class="total ${over ? "negative" : ""}">${money(pr.total)}</dd>
      </dl>
      ${ofBudget === null ? "" : html`<div class="budget-bar" data-level="${ofBudget >= 1 ? "over" : ofBudget >= 0.8 ? "near" : "ok"}" role="presentation">
          <span data-width="${(Math.min(ofBudget, 1) * 100).toFixed(1)}"></span></div>
        <p class="muted small">${percent(ofBudget)} of the ${money(pr.budget)} budgeted${over ? html` · <span class="negative">${money(cents(centsOf(pr.total) - centsOf(pr.budget)))} over</span>` : ""}</p>`}
    </section>`;
  },

  // --- Trends: twelve months, categories, the split, and year over year --------------

  trends(panel) {
    const i = this.data.insights;
    const anchor = i.trend_anchor;
    const months = i.months.map((m, n) => ({ ...m, net: cents(centsOf(m.income) - centsOf(m.spend)), cumulative: i.cumulative[n] }));
    render(panel, html`<div class="analytics-grid">
      <section class="card span-2">
        <header class="card-head"><h3>Twelve months to ${periodName(anchor)}</h3>
          <p class="muted">Income and spending each month. Click a month for its transactions.</p></header>
        <canvas class="chart-medium" id="months-chart"></canvas>
      </section>
      <section class="card table-card span-2">
        <header class="card-head"><h3>Categories</h3>
          <p class="muted">${periodName(anchor)} against the month before and the average of the three before that; new categories first, then the biggest change.</p></header>
        ${i.trends.length ? html`<div id="trends"></div>` : html`<p class="card-empty muted">No spending in these months.</p>`}
      </section>
      <section class="card table-card span-2">
        <header class="card-head"><h3>Month by month</h3></header>
        <div id="months"></div>
      </section>
      ${this.split(i.split)}
      ${this.yearOverYear(i.year_over_year)}
    </div>`);

    chart($("#months-chart", panel), {
      rows: months.map((m) => ({ label: monthShort(m.month.start), income: amountOf(m.income), spend: amountOf(m.spend) })),
      series: { income: { label: "Income", color: "var(--chart-1)" }, spend: { label: "Spending", color: "var(--chart-4)" } },
      legend: true,
      click: (n) => this.app.go("transactions", { filters: daysOf(months[n].month) }),
    });
    if (i.trends.length) {
      this.table($("#trends", panel), {
        label: "Categories",
        rows: i.trends,
        key: (t) => t.name,
        activate: () => this.showTransactions(),
        columns: [
          { key: "name", label: "Category", sort: (t) => t.name, cell: (t) => html`<span class="strong">${t.name}</span>` },
          { key: "this", label: monthShort(anchor.start), align: "end", sort: (t) => amountOf(t.this), cell: (t) => money(t.this) },
          { key: "last", label: "Month before", align: "end", sort: (t) => amountOf(t.last), cell: (t) => money(t.last) },
          { key: "average", label: "3-month average", align: "end", sort: (t) => amountOf(t.average), cell: (t) => money(t.average) },
          {
            key: "delta", label: "Change", align: "end", sort: (t) => t.delta ?? Infinity,
            cell: (t) => (t.delta === null
              ? (amountOf(t.this) > 0 ? html`<span class="badge" data-variant="outline">new</span>` : "—")
              : html`<span class="${t.delta > 0.1 ? "negative" : t.delta < -0.1 ? "positive" : ""}">${change(t.delta)}</span>`),
          },
          { key: "history", label: "Six months", className: "spark-cell", cell: (t) => raw(sparkline(t.history, `${t.name}, six months`)) },
        ],
        category: (t) => t.name,
        dates: () => daysOf(anchor),
      });
    }
    this.table($("#months", panel), {
      label: "Month by month",
      rows: [...months].reverse(),
      key: (m) => m.month.start,
      activate: () => this.showTransactions(),
      columns: [
        { key: "month", label: "Month", sort: (m) => m.month.start, cell: (m) => periodName(m.month) },
        { key: "income", label: "Income", align: "end", sort: (m) => amountOf(m.income), cell: (m) => money(m.income) },
        { key: "spend", label: "Spending", align: "end", sort: (m) => amountOf(m.spend), cell: (m) => money(m.spend) },
        { key: "net", label: "Net", align: "end", sort: (m) => amountOf(m.net), cell: (m) => this.signed(m.net) },
        { key: "rate", label: "Saved", align: "end", sort: (m) => m.savings_rate, cell: (m) => (m.savings_rate === null ? "—" : percent(m.savings_rate)) },
        { key: "cumulative", label: "Running net", align: "end", sort: (m) => amountOf(m.cumulative), cell: (m) => this.signed(m.cumulative) },
      ],
      dates: (m) => daysOf(m.month),
    });
  },

  split(lines) {
    const total = lines.reduce((sum, l) => sum + centsOf(l.spend), 0);
    return html`<section class="card">
      <header class="card-head"><h3>Fixed, variable, discretionary</h3>
        <p class="muted">The ${shown.kind}'s spending by how much choice it leaves.</p></header>
      ${total ? html`<div class="split-bar" role="presentation">
          ${lines.map((l) => html`<span data-bucket="${l.bucket}" data-width="${(l.fraction * 100).toFixed(1)}"></span>`)}
        </div>
        <dl class="split-list">${lines.map((l) => html`
          <dt><i data-bucket="${l.bucket}"></i>${BUCKETS[l.bucket][0]} <small class="muted">${BUCKETS[l.bucket][1]}</small></dt>
          <dd>${money(l.spend)} <span class="muted">${percent(l.fraction)}</span></dd>`)}
        </dl>` : html`<p class="card-empty muted">No spending in this ${shown.kind}.</p>`}
    </section>`;
  },

  yearOverYear(y) {
    return html`<section class="card">
      <header class="card-head"><h3>Year over year</h3>
        <p class="muted">${y ? `${y.label}, and the year to date, against a year earlier.` : "Shown once there is a year of history."}</p></header>
      ${y ? html`<dl class="sum yoy">
        <dt>This ${shown.kind}</dt><dd>${money(y.current)} <span class="muted">vs ${money(y.previous)}</span> ${this.changeBadge(y.change)}</dd>
        <dt>Year to date</dt><dd>${money(y.ytd_current)} <span class="muted">vs ${money(y.ytd_previous)}</span> ${this.changeBadge(y.ytd_change)}</dd>
      </dl>` : ""}
    </section>`;
  },

  /** A change in spending as a badge: up is red, down is green. */
  changeBadge(fraction) {
    if (fraction === null) return "";
    return html`<span class="change ${fraction > 0 ? "negative" : fraction < 0 ? "positive" : ""}">${change(fraction)}</span>`;
  },

  /** Money with its sign coloured: red below zero. */
  signed(m) {
    return html`<span class="${amountOf(m) < 0 ? "negative" : ""}">${money(m)}</span>`;
  },

  // --- Spending: by category, merchants, and when ---------------------------------

  spending(panel) {
    const d = this.data;
    const i = d.insights;
    const p = d.period;
    const total = d.by_category.reduce((sum, c) => sum + centsOf(c.spend), 0);
    const monthDays = Math.round((new Date(`${p.end}T00:00:00Z`) - new Date(`${p.start}T00:00:00Z`)) / 86400000) <= 31;
    render(panel, html`<div class="analytics-grid">
      <section class="card table-card">
        <header class="card-head"><h3>By category</h3></header>
        ${d.by_category.length ? html`<div id="by-category"></div>` : html`<p class="card-empty muted">No spending in this ${shown.kind}.</p>`}
      </section>
      <section class="card table-card">
        <header class="card-head"><h3>Top merchants</h3>
          <p class="muted">Against the ${shown.kind} before.</p></header>
        ${i.merchants.length ? html`<div id="merchants"></div>` : html`<p class="card-empty muted">No spending in this ${shown.kind}.</p>`}
      </section>
      <section class="card">
        <header class="card-head"><h3>By day of the week</h3></header>
        <canvas class="chart-short" id="weekday-chart"></canvas>
      </section>
      <section class="card">
        <header class="card-head"><h3>By day of the month</h3>
          ${monthDays ? "" : html`<p class="muted">Every month of the ${shown.kind} together.</p>`}</header>
        <canvas class="chart-short" id="month-day-chart"></canvas>
      </section>
    </div>`);

    if (d.by_category.length) {
      this.table($("#by-category", panel), {
        label: "Spending by category",
        rows: d.by_category,
        key: (c) => c.name,
        activate: () => this.showTransactions(),
        columns: [
          { key: "name", label: "Category", sort: (c) => c.name, cell: (c) => html`<span class="strong">${c.name}</span>` },
          { key: "count", label: "Count", align: "end", sort: (c) => c.count, cell: (c) => c.count },
          { key: "spend", label: "Spent", align: "end", sort: (c) => amountOf(c.spend), cell: (c) => money(c.spend) },
          {
            key: "share", label: "Share", className: "bar-cell", sort: (c) => amountOf(c.spend),
            cell: (c) => {
              const share = total ? centsOf(c.spend) / total : 0;
              return html`<div class="bar-with-value"><div class="share-bar" role="presentation"><span data-width="${(share * 100).toFixed(1)}"></span></div>
                <span class="num">${percent(share)}</span></div>`;
            },
          },
        ],
        category: (c) => c.category_id ?? c.name,
        dates: () => daysOf(p),
      });
    }
    if (i.merchants.length) {
      this.table($("#merchants", panel), {
        label: "Top merchants",
        rows: i.merchants,
        key: (m) => m.merchant,
        activate: () => this.showTransactions(),
        columns: [
          { key: "merchant", label: "Merchant", sort: (m) => m.merchant, cell: (m) => html`<span class="strong">${m.merchant}</span>` },
          { key: "count", label: "Visits", align: "end", sort: (m) => m.count, cell: (m) => m.count },
          { key: "spend", label: "Spent", align: "end", sort: (m) => amountOf(m.spend), cell: (m) => money(m.spend) },
          { key: "average", label: "Average", align: "end", sort: (m) => amountOf(m.average), cell: (m) => money(m.average) },
          {
            key: "change", label: "Change", align: "end", sort: (m) => m.change ?? Infinity,
            cell: (m) => (m.change === null ? html`<span class="badge" data-variant="outline">new</span>` : this.changeBadge(m.change)),
          },
        ],
        text: (m) => m.merchant,
        dates: () => daysOf(p),
      });
    }
    chart($("#weekday-chart", panel), {
      rows: i.weekday.map((c, n) => ({ label: WEEKDAYS[n], spend: c / 100 })),
      series: { spend: { label: "Spending", color: "var(--chart-3)" } },
    });
    chart($("#month-day-chart", panel), {
      rows: i.month_day.map((c, n) => ({ label: String(n + 1), spend: c / 100 })),
      series: { spend: { label: "Spending", color: "var(--chart-3)" } },
    });
  },

  // --- Recurring and anomalies ----------------------------------------------------

  recurring(panel) {
    const rows = this.data.insights.recurring;
    const annual = rows.reduce((sum, r) => sum + centsOf(r.annual), 0);
    const risen = rows.filter((r) => r.increase).length;
    render(panel, html`
      ${rows.length ? html`<section class="stats" aria-label="Recurring totals">
        <div class="stat"><span>Recurring charges</span><strong>${rows.length}</strong>
          <small class="muted">${risen ? `${risen} went up` : "none went up"}</small></div>
        <div class="stat"><span>A year</span><strong>${money(cents(annual))}</strong>
          <small class="muted">about ${money(cents(annual / 12))} a month</small></div>
      </section>` : ""}
      <section class="card table-card">
        <header class="card-head"><h3>Charges on a steady cadence</h3>
          <p class="muted">Found in the last two years of transactions: three charges at a steady amount and interval (two for a yearly one), the latest recent enough to be active.</p></header>
        ${rows.length ? html`<div id="recurring"></div>` : html`<p class="card-empty muted">Nothing recurring found yet.</p>`}
      </section>`);
    if (!rows.length) return;
    this.table($("#recurring", panel), {
      label: "Recurring charges",
      rows,
      key: (r) => r.merchant,
      activate: () => this.showTransactions(),
      rowClass: (r) => (r.increase ? "flagged" : ""),
      columns: [
        { key: "merchant", label: "Merchant", sort: (r) => r.merchant, cell: (r) => html`<span class="strong">${r.merchant}</span>` },
        { key: "category", label: "Category", sort: (r) => r.category, cell: (r) => r.category ?? html`<span class="muted">none</span>` },
        { key: "cadence", label: "Every", sort: (r) => Object.keys(CADENCE).indexOf(r.cadence), cell: (r) => CADENCE[r.cadence] },
        {
          key: "amount", label: "Latest", align: "end", sort: (r) => amountOf(r.amount),
          cell: (r) => html`${r.increase ? html`<span class="badge" data-variant="destructive" title="Up from ${money(r.previous)}">+${money(r.increase)}</span> ` : ""}${money(r.amount)}`,
        },
        { key: "last", label: "Last", sort: (r) => r.last, cell: (r) => html`<span class="nowrap">${day(r.last)}</span>` },
        { key: "next", label: "Next", sort: (r) => r.next, cell: (r) => html`<span class="nowrap">${day(r.next)}</span>` },
        { key: "annual", label: "A year", align: "end", sort: (r) => amountOf(r.annual), cell: (r) => money(r.annual) },
      ],
      text: (r) => r.merchant,
    });
  },

  anomalies(panel) {
    const rows = this.data.insights.anomalies;
    const flagged = rows.filter((a) => a.flagged).length;
    render(panel, html`<section class="card table-card">
      <header class="card-head"><h3>The ${shown.kind}'s largest purchases</h3>
        <p class="muted">Flagged when at least 2.5 times the usual purchase in its category (three earlier ones needed), or $100 or more at a merchant not paid before. ${flagged ? `${flagged} flagged.` : "None flagged."}</p></header>
      ${rows.length ? html`<div id="anomalies"></div>` : html`<p class="card-empty muted">No purchases in this ${shown.kind}.</p>`}
    </section>`);
    if (!rows.length) return;
    this.table($("#anomalies", panel), {
      label: "Largest purchases",
      rows,
      key: (a) => a.entry.txn.transaction_id,
      activate: () => this.showTransactions(),
      rowClass: (a) => (a.flagged ? "flagged" : ""),
      columns: [
        { key: "date", label: "Date", sort: (a) => a.entry.txn.date, cell: (a) => html`<span class="nowrap">${day(a.entry.txn.date)}</span>` },
        { key: "merchant", label: "Merchant", sort: (a) => a.merchant, cell: (a) => html`<span class="strong">${a.merchant}</span>` },
        { key: "category", label: "Category", sort: (a) => a.entry.category, cell: (a) => a.entry.category ?? html`<span class="muted">none</span>` },
        { key: "spend", label: "Amount", align: "end", sort: (a) => amountOf(a.spend), cell: (a) => money(a.spend) },
        { key: "typical", label: "Usual", align: "end", sort: (a) => amountOf(a.typical), cell: (a) => money(a.typical) },
        {
          key: "flag", label: "", sort: (a) => (a.flagged ? 1 : 0),
          cell: (a) => (a.flagged ? html`<span class="badge" data-variant="destructive">${raw(icon("triangle-alert"))} ${a.flag}</span>` : ""),
        },
      ],
      text: (a) => a.merchant,
      dates: (a) => ({ since: a.entry.txn.date, until: a.entry.txn.date }),
    });
  },

  // --- to Transactions ----------------------------------------------------------

  /**
   * Opens Transactions filtered to the selected row of the active table: its
   * category (`category(row)`: an id, or a name), its merchant (`text(row)`), and its
   * days (`dates(row)`; by default the period shown).
   */
  showTransactions() {
    const t = this.active;
    const row = t?.selected();
    if (!row) return;
    const o = t.options;
    const filters = { ...(o.dates ? o.dates(row) : daysOf(this.data.period)) };
    if (o.text) filters.text = o.text(row);
    if (o.category) {
      let id = o.category(row);
      if (typeof id === "string") {
        if (id.toLowerCase() === "unclassified") {
          filters.review_only = true;
          id = null;
        } else {
          id = this.categoryIds.get(id.toLowerCase()) ?? null;
        }
      }
      if (id !== null) filters.category_id = id;
    }
    this.app.go("transactions", { filters });
  },
};
