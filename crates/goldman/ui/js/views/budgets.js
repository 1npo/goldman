// Budgets: where a month's income goes. The Overview card (overview.js) sums up the
// month; the table has each budget against what was spent, and spending with no budget.
// A contribution's budget is a target: under it is red, at it or past it is green. The
// server judges each budget (`standing`). Step through months, edit a cap, add a budget,
// and open a category's transactions for the month.

import { api } from "../tauri.js";
import { $, html, raw, render, toast } from "../dom.js";
import { icon } from "../icons.js";
import { form } from "../form.js";
import { overview } from "../overview.js";
import { Table } from "../table.js";
import { addDays, amountOf, fullDate, money, percent } from "../format.js";
import {
  bindPeriodHead, elapsed, periodHead, periodQuery, showPeriod, shownMonth, stepPeriod,
} from "../period.js";

/** What a standing says, for the ones an icon marks besides the color. */
const STANDINGS = {
  over: ["triangle-alert", "Over budget"],
  short: ["triangle-alert", "Under target"],
  met: ["circle-check", "Target met"],
};

function bar(fraction, standing, marker) {
  const width = Math.min(Math.max(fraction, 0), 1) * 100;
  return html`<div class="budget-bar" data-level="${standing}" role="presentation">
    <span data-width="${width.toFixed(1)}"></span>
    ${marker === null ? "" : html`<i data-left="${(marker * 100).toFixed(1)}" title="Today"></i>`}
  </div>`;
}

/** The icon for a standing; the ones without one keep its space, so the bars line up. */
function mark(standing) {
  if (!STANDINGS[standing]) return html`<span class="standing"></span>`;
  const [glyph, label] = STANDINGS[standing];
  return html`<span class="standing" data-level="${standing}" role="img" aria-label="${label}" title="${label}">${raw(icon(glyph))}</span>`;
}

/** What is left of a budget; a contribution past its target shows how far, as a gain. */
function leftCell(s) {
  if (!s.budget) return html`<span class="muted">—</span>`;
  const left = amountOf(s.remaining);
  if (s.category.is_contribution) {
    if (left > 0) return html`<span class="negative">${money(s.remaining)}</span>`;
    const past = { ...s.remaining, amount: s.remaining.amount.replace(/^-/, "") };
    return html`<span class="positive">${left < 0 ? "+" : ""}${money(past)}</span>`;
  }
  return html`<span class="${left < 0 ? "negative" : ""}">${money(s.remaining)}</span>`;
}

export default {
  id: "budgets",
  title: "Budgets",
  icon: "wallet",
  needsServer: true,

  commands: {
    "budgets.period.previous": (v) => v.step(-1),
    "budgets.period.next": (v) => v.step(1),
    "budgets.period.current": (v) => v.show(() => showPeriod("month", null, shownMonth)),
    "budgets.edit-cap": (v) => v.editCap(v.table.selected()),
    "budgets.add": (v) => v.add(),
    "budgets.show-transactions": (v) => v.showTransactions(v.table.selected()),
    "budgets.sort.reverse": (v) => v.table.reverse(),
  },

  /** Whether command `id` can run now. */
  can(id) {
    if (!this.period) return false;
    if (id === "budgets.edit-cap" && this.table?.selected()?.category.id === null) return false;
    if (["budgets.edit-cap", "budgets.show-transactions", "budgets.sort.reverse"].includes(id)) {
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
    this.plan = null;
    this.table = new Table({
      label: "Budgets",
      key: (s) => String(s.category.id),
      activate: (s) => this.showTransactions(s),
      columns: [
        {
          key: "category", label: "Category", sort: (s) => s.category.name,
          cell: (s) => html`<span class="${s.budget ? "strong" : "muted"}">${s.category.name}</span>${s.standing === "near"
            ? html`<span class="near-mark"><span aria-hidden="true">▲</span> Near</span>` : ""}`,
        },
        {
          key: "payments", label: "Transactions", align: "end", sort: (s) => s.payments,
          cell: (s) => (s.payments ? s.payments.toLocaleString() : html`<span class="muted">0</span>`),
        },
        { key: "spent", label: "Spent", align: "end", sort: (s) => amountOf(s.spent), cell: (s) => money(s.spent) },
        {
          key: "cap", label: "Budget", align: "end", sort: (s) => (s.budget ? amountOf(s.budget.cap) : null),
          cell: (s) => (s.budget ? money(s.budget.cap) : html`<span class="muted">None</span>`),
        },
        {
          key: "remaining", label: "Left", align: "end", sort: (s) => (s.budget ? amountOf(s.remaining) : null),
          cell: leftCell,
        },
        {
          key: "fraction", label: "Used", sort: (s) => s.fraction ?? null, className: "bar-cell",
          cell: (s) => (s.budget ? html`<div class="bar-with-value">${bar(s.fraction, s.standing, this.marker)}${mark(s.standing)}<span class="num">${percent(s.fraction)}</span></div>` : ""),
        },
        {
          key: "actions", fixed: true, className: "row-actions",
          label: html`<span class="sr-only">Actions</span>`,
          cell: (s) => html`<div class="row-buttons">
            ${s.category.id === null ? "" : html`<button type="button" class="btn" data-variant="outline" data-size="icon-sm" data-row-action="edit" data-row-stop tabindex="-1"
              aria-label="${s.budget ? "Edit the budget" : "Set a budget"}" title="${s.budget ? "Edit the budget" : "Set a budget"}${app.keyHint("budgets.edit-cap")}">${raw(icon(s.budget ? "pencil" : "plus"))}</button>`}
            <button type="button" class="btn" data-variant="outline" data-size="icon-sm" data-row-action="transactions" data-row-stop tabindex="-1"
              aria-label="Show the transactions"
              title="Show the transactions${app.keyHint("budgets.show-transactions")}">${raw(icon("receipt-text"))}</button></div>`,
        },
      ],
    });
    return this.refresh();
  },

  async refresh() {
    const plan = await api("GET", `/budgets/plan?${periodQuery(shownMonth)}`);
    // A server older than this app sends no sources or interest.
    if (!plan.sources || !plan.interest) {
      throw new Error("This page needs a newer goldman on the server. Upgrade the server, then try again.");
    }
    this.plan = plan;
    this.period = plan.period;
    this.statuses = plan.budgets;
    this.marker = elapsed(plan.period);
    this.table.setRows([
      ...plan.budgets,
      ...plan.unbudgeted.map((c) => ({
        category: { id: c.category_id, name: c.name }, spent: c.spend, payments: c.payments,
      })),
    ]);
    this.draw();
  },

  /** Moves the shown period with `move()` (from period.js), then reloads. */
  async show(move) {
    move();
    await this.refresh();
  },

  step(direction) {
    return this.show(() => stepPeriod(this.period, direction, shownMonth));
  },

  draw() {
    const p = this.period;
    const statuses = this.table.rows;
    const hint = (id) => this.app.keyHint(id);

    render(this.root, html`<div class="page wide">
      <header class="view-head">${periodHead(p, "budgets", hint, shownMonth)}
        ${statuses.length ? html`<button type="button" class="btn" data-size="sm" id="add" title="Add a budget${hint("budgets.add")}">
          ${raw(icon("plus"))} Add a budget</button>` : ""}</header>

      ${statuses.length ? html`
        ${overview(this.plan, mark)}
        <section class="card sums budget-categories" aria-labelledby="categories-title">
          <h3 id="categories-title">Categories</h3>
          <div class="sum-card" id="budget-table"></div>
        </section>` : html`
        <div class="empty-state">
          ${raw(icon("wallet"))}
          <h2>No budgets in this month</h2>
          <button type="button" class="btn" id="add">${raw(icon("plus"))} Add a budget</button>
        </div>`}
    </div>`);

    if (statuses.length) {
      const container = $("#budget-table", this.root);
      this.table.onRowAction(container, (action, s) => (action === "edit" ? this.editCap(s) : this.showTransactions(s)));
      this.table.draw(container);
    }
    bindPeriodHead(this.root, p, () => this.refresh(), shownMonth);
    $("#add", this.root).addEventListener("click", () => this.add());
  },

  /** The "applies from" choice: the shown period's start, or the next one's. */
  effectiveField() {
    const p = this.period;
    return html`<fieldset class="field choice">
      <legend>Applies from</legend>
      <label><input class="input" type="radio" name="effective" value="${p.start}" checked>
        This month: ${fullDate(p.start)}</label>
      <label><input class="input" type="radio" name="effective" value="${p.end}">
        Next month: ${fullDate(p.end)}</label>
    </fieldset>`;
  },

  async saveCap(category, values) {
    const budget = await api("PUT", "/budgets", {
      category, kind: "month", cap: values.cap, effective: values.effective,
    });
    toast("success", `${category}: ${money(budget.cap)} a month`, `From ${fullDate(budget.effective_from)}`);
    await this.refresh();
    this.table.focus();
    return budget;
  },

  async editCap(s) {
    if (!s) return;
    if (!s.budget) {
      await this.add(s.category.name);
      return;
    }
    await form({
      title: `Edit the ${s.category.name} budget`,
      errorFirst: true,
      description: `Now ${money(s.budget.cap)} a month, since ${fullDate(s.budget.effective_from)}.`,
      fields: html`<div class="field">
          <label for="cap">Allocation</label>
          <input class="input mono" id="cap" name="cap" inputmode="decimal" autocomplete="off" required
            value="${s.budget.cap.amount}">
        </div>
        ${this.effectiveField()}`,
      save: (values) => this.saveCap(s.category.name, values),
    });
  },

  /** Asks for a budget, for `name` unless the user picks another category. */
  async add(name = null) {
    const categories = await api("GET", "/categories");
    const budgeted = new Set(this.statuses.map((s) => s.category.id));
    // Only categories that count toward spending; by name, as the server sends them.
    const open = categories
      .filter((c) => c.counts_toward_spend && !budgeted.has(c.id));
    if (!open.length) {
      toast("info", "Every category has a budget", "Add more in Categories.");
      return;
    }
    await form({
      title: "Add a budget",
      errorFirst: true,
      fields: html`<div class="field">
          <label for="category">Category</label>
          <select class="select" id="category" name="category">
            ${open.map((c) => html`<option value="${c.name}" ${c.name === name ? "selected" : ""}>${c.name}</option>`)}
          </select>
        </div>
        <div class="field">
          <label for="cap">Allocation</label>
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

  showTransactions(s) {
    if (!s) return;
    const p = this.period;
    this.app.go("transactions", {
      filters: {
        ...(s.category.id === null ? { review_only: true } : { category_id: s.category.id }),
        since: p.start, until: addDays(p.end, -1),
      },
    });
  },
};
