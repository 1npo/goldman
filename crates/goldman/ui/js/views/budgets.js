// Budgets: each budget of one kind (week, month, quarter, year) against what was spent
// in a period, with the period's totals. Step through periods, edit a cap, add a
// budget, and open a category's transactions for the period.

import { api } from "../tauri.js";
import { $, html, raw, render, toast } from "../dom.js";
import { icon } from "../icons.js";
import { form } from "../form.js";
import { Table } from "../table.js";
import {
  addDays, amountOf, dayOf, fullDate, money, percent, periodDays, periodName, today,
} from "../format.js";

const KINDS = ["week", "month", "quarter", "year"];
const KIND_LABELS = { week: "Week", month: "Month", quarter: "Quarter", year: "Year" };
const ADJECTIVE = { week: "weekly", month: "monthly", quarter: "quarterly", year: "yearly" };

/** How full a budget is: under 80% is fine, then a warning, then over. */
function level(fraction) {
  if (fraction >= 1) return "over";
  if (fraction >= 0.8) return "near";
  return "ok";
}

/** "2 close to the cap" (80% or more), or "None close to the cap". */
function nearCap(statuses) {
  const near = statuses.filter((s) => level(s.fraction) === "near").length;
  return `${near || "None"} close to the cap`;
}

/** How far through the period today is (0–1), or null when today is outside it. */
function elapsed(period) {
  const now = today();
  if (now < period.start || now >= period.end) return null;
  const span = dayOf(period.end) - dayOf(period.start);
  return (dayOf(now) - dayOf(period.start) + 86400000 / 2) / span;
}

function bar(fraction, marker) {
  const width = Math.min(fraction, 1) * 100;
  return html`<div class="budget-bar" data-level="${level(fraction)}" role="presentation">
    <span data-width="${width.toFixed(1)}"></span>
    ${marker === null ? "" : html`<i data-left="${(marker * 100).toFixed(1)}" title="Today"></i>`}
  </div>`;
}

export default {
  id: "budgets",
  title: "Budgets",
  icon: "wallet",
  needsServer: true,

  kind: "month",
  /** A day in the period shown; null for today's. */
  date: null,

  commands: {
    "budgets.period.previous": (v) => v.step(-1),
    "budgets.period.next": (v) => v.step(1),
    "budgets.period.current": (v) => v.show(v.kind, null),
    "budgets.period.kind": (v) => v.show(KINDS[(KINDS.indexOf(v.kind) + 1) % KINDS.length], null),
    "budgets.edit-cap": (v) => v.editCap(),
    "budgets.add": (v) => v.add(),
    "budgets.show-transactions": (v) => v.showTransactions(),
    "budgets.sort": (v) => v.table.pickSort(),
    "budgets.sort.reverse": (v) => v.table.reverse(),
  },

  /** Whether command `id` can run now. */
  can(id) {
    if (!this.period) return false;
    if (["budgets.edit-cap", "budgets.show-transactions", "budgets.sort", "budgets.sort.reverse"].includes(id)) {
      return Boolean(this.table?.selected());
    }
    return true;
  },

  /** Puts the keyboard focus on the table, so the arrow keys move through it. */
  focus() {
    this.table?.focus();
  },

  mount(root, app) {
    this.root = root;
    this.app = app;
    this.period = null;
    this.table = new Table({
      label: "Budgets",
      key: (s) => String(s.category.id),
      activate: () => this.showTransactions(),
      columns: [
        {
          key: "category", label: "Category", sort: (s) => s.category.name,
          cell: (s) => html`<span class="strong">${s.category.name}</span>
            ${s.category.counts_toward_spend ? "" : html` <span class="badge" data-variant="outline" title="Not counted in total spending">not counted</span>`}`,
        },
        { key: "spent", label: "Spent", align: "end", sort: (s) => amountOf(s.spent), cell: (s) => money(s.spent) },
        { key: "cap", label: "Cap", align: "end", sort: (s) => amountOf(s.budget.cap), cell: (s) => money(s.budget.cap) },
        {
          key: "remaining", label: "Left", align: "end", sort: (s) => amountOf(s.remaining),
          cell: (s) => html`<span class="${amountOf(s.remaining) < 0 ? "negative" : ""}">${money(s.remaining)}</span>`,
        },
        {
          key: "fraction", label: "Used", sort: (s) => s.fraction, className: "bar-cell",
          cell: (s) => html`<div class="bar-with-value">${bar(s.fraction, this.marker)}<span class="num">${percent(s.fraction)}</span></div>`,
        },
      ],
    });
    return this.refresh();
  },

  async refresh() {
    const query = `kind=${this.kind}${this.date ? `&date=${this.date}` : ""}`;
    const [period, statuses] = await Promise.all([
      api("GET", `/period?${query}`),
      api("GET", `/budgets?${query}`),
    ]);
    this.period = period;
    this.statuses = statuses;
    this.marker = elapsed(period);
    this.table.setRows(statuses);
    this.draw();
  },

  /** Shows the period of `kind` holding `date` (null: today's). */
  async show(kind, date) {
    this.kind = kind;
    this.date = date;
    await this.refresh();
  },

  step(direction) {
    const p = this.period;
    return this.show(this.kind, direction < 0 ? addDays(p.start, -1) : p.end);
  },

  draw() {
    const p = this.period;
    const statuses = this.statuses;
    const counted = statuses.filter((s) => s.category.counts_toward_spend);
    const sum = (pick) => counted.reduce((total, s) => total + Math.round(amountOf(pick(s)) * 100), 0);
    const cents = (n) => ({ amount: (n / 100).toFixed(2), currency: counted[0]?.spent.currency ?? "USD" });
    const capTotal = sum((s) => s.budget.cap);
    const spentTotal = sum((s) => s.spent);
    const isCurrent = this.marker !== null;
    const hint = (id) => this.app.keyHint(id);

    render(this.root, html`<div class="page wide">
      <header class="view-head">
        <div class="period-nav">
          <button type="button" class="btn" data-variant="outline" data-size="icon-sm" id="prev"
            aria-label="Previous period" title="Previous period${hint("budgets.period.previous")}">${raw(icon("chevron-left"))}</button>
          <div class="period-name">
            <h2>${periodName(p)}</h2>
            <p class="muted">${periodDays(p)}${isCurrent ? " · now" : ""}</p>
          </div>
          <button type="button" class="btn" data-variant="outline" data-size="icon-sm" id="next"
            aria-label="Next period" title="Next period${hint("budgets.period.next")}">${raw(icon("chevron-right"))}</button>
          ${isCurrent ? "" : html`<button type="button" class="btn" data-variant="ghost" data-size="sm" id="current"
            title="Back to this ${this.kind}${hint("budgets.period.current")}">This ${this.kind}</button>`}
        </div>
        <div class="segmented" role="radiogroup" aria-label="Budget period" title="Switch period${hint("budgets.period.kind")}">
          ${KINDS.map((k) => html`<button type="button" role="radio" data-kind="${k}" aria-checked="${String(k === this.kind)}">${KIND_LABELS[k]}</button>`)}
        </div>
      </header>

      ${statuses.length ? html`
        <section class="stats" aria-label="Totals">
          <div class="stat"><span>Spent</span><strong>${money(cents(spentTotal))}</strong>
            <small class="muted">of ${money(cents(capTotal))} budgeted</small></div>
          <div class="stat"><span>Left</span><strong class="${spentTotal > capTotal ? "negative" : ""}">${money(cents(capTotal - spentTotal))}</strong>
            <small class="muted">${capTotal ? percent(spentTotal / capTotal) : "0%"} used</small></div>
          <div class="stat"><span>Over budget</span><strong>${statuses.filter((s) => s.fraction >= 1).length}</strong>
            <small class="muted">${nearCap(statuses)}</small></div>
          ${isCurrent ? html`<div class="stat"><span>Period gone</span><strong>${percent(this.marker)}</strong>
            <small class="muted">the line on each bar</small></div>` : ""}
        </section>
        <section class="card table-card">
          <div id="budget-table"></div>
          <footer class="table-actions">
            <button type="button" class="btn" data-variant="outline" data-size="sm" id="edit" title="Edit the cap${hint("budgets.edit-cap")}">
              ${raw(icon("pencil"))} Edit cap</button>
            <button type="button" class="btn" data-variant="outline" data-size="sm" id="transactions" title="Show the transactions${hint("budgets.show-transactions")}">
              ${raw(icon("receipt-text"))} Transactions</button>
            <span class="spacer"></span>
            <button type="button" class="btn" data-size="sm" id="add" title="Add a budget${hint("budgets.add")}">
              ${raw(icon("plus"))} Add a budget</button>
          </footer>
        </section>` : html`
        <div class="empty-state">
          ${raw(icon("wallet"))}
          <h2>No ${ADJECTIVE[this.kind]} budgets in this period</h2>
          <p>Add one to see what is spent against it.</p>
          <button type="button" class="btn" id="add">${raw(icon("plus"))} Add a budget</button>
        </div>`}
    </div>`);

    if (statuses.length) this.table.draw($("#budget-table", this.root));
    $("#prev", this.root).addEventListener("click", () => this.step(-1));
    $("#next", this.root).addEventListener("click", () => this.step(1));
    $("#current", this.root)?.addEventListener("click", () => this.show(this.kind, null));
    for (const b of this.root.querySelectorAll("[data-kind]")) {
      b.addEventListener("click", () => this.show(b.dataset.kind, null));
    }
    $("#edit", this.root)?.addEventListener("click", () => this.editCap());
    $("#transactions", this.root)?.addEventListener("click", () => this.showTransactions());
    $("#add", this.root).addEventListener("click", () => this.add());
  },

  /** The "applies from" choice: the shown period's start, or the next one's. */
  effectiveField() {
    const p = this.period;
    return html`<fieldset class="field choice">
      <legend>Applies from</legend>
      <label><input class="input" type="radio" name="effective" value="${p.start}" checked>
        This ${this.kind}: ${fullDate(p.start)}</label>
      <label><input class="input" type="radio" name="effective" value="${p.end}">
        Next ${this.kind}: ${fullDate(p.end)}</label>
    </fieldset>`;
  },

  async saveCap(category, values) {
    const budget = await api("PUT", "/budgets", {
      category, kind: this.kind, cap: values.cap, effective: values.effective,
    });
    toast("success", `${category}: ${money(budget.cap)} a ${this.kind}`, `From ${fullDate(budget.effective_from)}`);
    await this.refresh();
    this.table.focus();
    return budget;
  },

  async editCap() {
    const s = this.table.selected();
    if (!s) return;
    await form({
      title: `Edit the ${s.category.name} cap`,
      description: `Now ${money(s.budget.cap)} a ${this.kind}, since ${fullDate(s.budget.effective_from)}.`,
      fields: html`<div class="field">
          <label for="cap">Cap</label>
          <input class="input mono" id="cap" name="cap" inputmode="decimal" autocomplete="off" required
            value="${s.budget.cap.amount}">
        </div>
        ${this.effectiveField()}`,
      save: (values) => this.saveCap(s.category.name, values),
    });
  },

  async add() {
    const categories = await api("GET", "/categories");
    const budgeted = new Set(this.statuses.map((s) => s.category.id));
    // Categories that count toward spending first; each list by name, as the server sends it.
    const open = categories
      .filter((c) => !budgeted.has(c.id))
      .sort((a, b) => Number(b.counts_toward_spend) - Number(a.counts_toward_spend));
    if (!open.length) {
      toast("info", `Every category has a ${ADJECTIVE[this.kind]} budget`, "Add categories with goldman categories add.");
      return;
    }
    await form({
      title: `Add a ${ADJECTIVE[this.kind]} budget`,
      fields: html`<div class="field">
          <label for="category">Category</label>
          <select class="select" id="category" name="category">
            ${open.map((c) => html`<option value="${c.name}">${c.name}${c.counts_toward_spend ? "" : " (not counted)"}</option>`)}
          </select>
        </div>
        <div class="field">
          <label for="cap">Cap</label>
          <input class="input mono" id="cap" name="cap" inputmode="decimal" autocomplete="off" required placeholder="250.00">
        </div>
        ${this.effectiveField()}`,
      submit: "Add",
      save: async (values) => {
        const budget = await this.saveCap(values.category, values);
        this.table.selectKey(String(budget.category_id), true);
        return budget;
      },
    });
  },

  showTransactions() {
    const s = this.table.selected();
    if (!s) return;
    const p = this.period;
    this.app.go("transactions", {
      filters: { category_id: s.category.id, since: p.start, until: addDays(p.end, -1) },
    });
  },
};
