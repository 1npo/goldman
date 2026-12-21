// Rules: what `goldman rules` manages, in the order they are tried. Add, edit, disable,
// apply, and delete them; each row shows how many transactions it matches now
// (POST /rules/preview, loaded after the table). Categories with good descriptions stay
// the main way to sort transactions (Jev reads them); a rule is for what a description
// can't tell, such as one account's transfers to another.

import { api } from "../tauri.js";
import { $, $$, html, raw, render, messageOf, toast } from "../dom.js";
import { icon } from "../icons.js";
import { form } from "../form.js";
import { choose } from "../picker.js";
import { Table } from "../table.js";
import { applyRule, offerApply, previewText, ruleDialog, spendText, whenText } from "../rules.js";

const ORIGINS = { user: "Added by you", manual_correction: "From a correction" };

/** A rule made from one of Plaid's categories (`goldman rules init`, or by hand). */
const isSeed = (rule) => rule.field === "plaid_pfc";

const originOf = (rule) => (isSeed(rule) ? "Plaid category" : ORIGINS[rule.created_from] ?? rule.created_from);

/** How many previews run at once while the counts load. */
const AT_ONCE = 4;

export default {
  id: "rules",
  title: "Rules",
  icon: "list-checks",
  needsServer: true,

  hideDisabled: true,
  hideSeeds: false,
  text: "",

  commands: {
    "rules.search": (v) => $("#rule-search", v.root)?.focus(),
    "rules.add": (v) => v.add(),
    "rules.edit": (v) => v.edit(),
    "rules.toggle": (v) => v.toggle(),
    "rules.apply": (v) => v.apply(),
    "rules.delete": (v) => v.remove(),
    "rules.show-disabled": (v) => v.setFilter({ hideDisabled: !v.hideDisabled }),
    "rules.show-seeds": (v) => v.setFilter({ hideSeeds: !v.hideSeeds }),
  },

  can(id) {
    if (!this.rules) return false;
    const rule = this.table.selected();
    switch (id) {
      case "rules.edit":
      case "rules.toggle":
      case "rules.delete":
        return Boolean(rule);
      case "rules.apply":
        return Boolean(rule?.enabled);
      default:
        return true;
    }
  },

  focus() {
    this.table?.focus();
  },

  unmount() {
    this.mounted?.abort();
  },

  mount(root, app) {
    this.root = root;
    this.app = app;
    this.rules = null;
    this.counts = new Map();
    this.mounted?.abort();
    this.mounted = new AbortController();
    root.addEventListener("click", (e) => this.tableClick(e), { signal: this.mounted.signal });
    root.addEventListener("change", (e) => this.switched(e), { signal: this.mounted.signal });
    this.table = new Table({
      label: "Rules, in the order they are tried",
      stickyHeader: false,
      key: (r) => String(r.id),
      activate: () => this.actions(),
      rowClass: (r) => (r.enabled ? "" : "disabled-rule"),
      columns: [
        {
          key: "priority", label: "Priority", align: "end", sort: (r) => r.priority,
          cell: (r) => html`<span class="tabular">${r.priority}</span>`,
        },
        {
          key: "when", label: "When", className: "rule-when-cell", sort: (r) => r.pattern.toLowerCase(),
          cell: (r) => html`<span class="rule-sentence">${whenText(r)}</span><div class="muted small rule-origin-line">${originOf(r)}${spendText(r) ? ` · ${spendText(r)}` : ""}</div>`,
        },
        {
          key: "category", label: "Category", className: "rule-category-cell", sort: (r) => this.categoryName(r.transaction_category_id),
          cell: (r) => {
            const name = this.categoryName(r.transaction_category_id);
            const parent = this.parentName(r.transaction_category_id);
            return html`<div>${name}</div>${parent && parent !== name ? html`<div class="muted small">in ${parent}</div>` : ""}`;
          },
        },
        {
          key: "scope", label: "Amount", className: "rule-origin-cell",
          cell: (r) => (spendText(r) ? html`<span class="nowrap">${spendText(r)}</span>` : html`<span class="muted">any</span>`),
        },
        {
          key: "origin", label: "Origin", className: "rule-origin-cell", sort: (r) => originOf(r),
          cell: (r) => html`<span class="muted nowrap">${originOf(r)}</span>`,
        },
        {
          key: "matches", label: "Matches", align: "end", sort: (r) => this.counts.get(r.id)?.matches ?? null,
          cell: (r) => html`<span class="tabular" data-matches="${r.id}">${this.countText(r.id)}</span>`,
        },
        {
          key: "enabled", label: "On", align: "end", sort: (r) => Number(r.enabled),
          cell: (r) => html`<input type="checkbox" role="switch" class="input" data-toggle="${r.id}" data-row-stop tabindex="-1"
            ${r.enabled ? "checked" : ""} aria-label="Rule ${r.id} is ${r.enabled ? "on" : "off"}">`,
        },
        {
          key: "actions", label: html`<span class="sr-only">Actions</span>`, className: "actions-cell", fixed: true,
          cell: (r) => html`<button type="button" class="btn" data-variant="ghost" data-size="icon-xs" data-actions="${r.id}"
            aria-label="Actions for rule ${r.id}" tabindex="-1">${raw(icon("ellipsis"))}</button>`,
        },
      ],
    });
    this.drawShell();
    return this.refresh();
  },

  categoryName(id) {
    return this.txnCategories?.find((c) => c.id === id)?.name ?? `category ${id}`;
  },

  parentName(id) {
    const c = this.txnCategories?.find((t) => t.id === id);
    return this.categories?.find((b) => b.id === c?.budget_category_id)?.name ?? "";
  },

  /** A row's match count, as loaded so far. */
  countText(id) {
    const p = this.counts.get(id);
    if (p === undefined) return "…";
    if (p === null) return "—";
    return p.matches.toLocaleString();
  },

  async refresh() {
    const { signal } = this.mounted;
    const [rules, txnCategories, categories] = await Promise.all([
      api("GET", "/rules?include_disabled=true"),
      api("GET", "/transaction-categories?include_archived=true"),
      api("GET", "/categories?include_archived=true"),
    ]);
    if (signal.aborted) return;
    this.rules = rules;
    this.txnCategories = txnCategories;
    this.categories = categories;
    this.counts = new Map();
    this.draw();
    this.loadCounts(signal);
  },

  onServerEvent(name) {
    if (!["rules_changed", "categories_changed", "categorized", "job_finished", "hello"].includes(name)) return;
    this.refresh().catch((e) => toast("error", "The rules did not load", messageOf(e)));
  },

  /** Asks how many transactions each rule matches, a few at a time, and fills in the column. */
  async loadCounts(signal) {
    const queue = [...this.rules];
    const one = async () => {
      while (queue.length && !signal.aborted) {
        const rule = queue.shift();
        let p = null;
        try {
          p = await api("POST", "/rules/preview", { id: rule.id });
        } catch {
          // A rule the server can't run (a regex from an older build): no count.
        }
        if (signal.aborted) return;
        this.counts.set(rule.id, p);
        const cell = $(`[data-matches="${rule.id}"]`, this.root);
        if (cell) {
          cell.textContent = this.countText(rule.id);
          if (p) cell.title = previewText(p);
        }
      }
    };
    await Promise.all(Array.from({ length: AT_ONCE }, one));
  },

  /** The rules the filters let through, in the order they are tried. */
  shown() {
    const words = this.text.toLowerCase().split(/\s+/).filter(Boolean);
    return this.rules.filter((r) => {
      if (this.hideDisabled && !r.enabled) return false;
      if (this.hideSeeds && isSeed(r)) return false;
      const text = `${whenText(r)} ${this.categoryName(r.transaction_category_id)} ${this.parentName(r.transaction_category_id)} ${originOf(r)}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
  },

  /** The bar that stays while the rows change: the search, the two filters, and New rule. */
  drawShell() {
    const hint = (id) => this.app.keyHint(id);
    render(this.root, html`<div class="page wide rules-page">
      <header class="view-head">
        <p class="muted view-note">A rule sends a transaction to a category by what its text says; the first one that matches decides.
          Most transactions don't need one: Jev reads each category's description. A category you choose by hand is never changed.</p>
      </header>
      <div class="toolbar" role="toolbar" aria-label="Search and filter rules">
        <div class="search">
          ${raw(icon("search"))}
          <input class="input" type="search" id="rule-search" placeholder="Search text, category, or origin"
            aria-label="Search rules${hint("rules.search")}" value="${this.text}" autocomplete="off" spellcheck="false">
        </div>
        <label class="show-archived" title="Hide disabled rules${hint("rules.show-disabled")}">
          <input type="checkbox" class="input" id="hide-disabled" ${this.hideDisabled ? "checked" : ""}> Hide disabled</label>
        <label class="show-archived" title="Hide the rules made from Plaid's categories${hint("rules.show-seeds")}">
          <input type="checkbox" class="input" id="hide-seeds" ${this.hideSeeds ? "checked" : ""}> Hide Plaid categories</label>
        <button type="button" class="btn" data-size="sm" id="add-rule" title="Add a rule${hint("rules.add")}">${raw(icon("plus"))} New rule</button>
      </div>
      <div id="rule-results"></div>
    </div>`);
    const search = $("#rule-search", this.root);
    search.addEventListener("input", () => {
      this.text = search.value;
      this.draw();
    });
    search.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown" || e.key === "Enter") {
        e.preventDefault();
        this.table.focus();
      }
    });
    $("#hide-disabled", this.root).addEventListener("change", (e) => this.setFilter({ hideDisabled: e.target.checked }, true));
    $("#hide-seeds", this.root).addEventListener("change", (e) => this.setFilter({ hideSeeds: e.target.checked }, true));
    $("#add-rule", this.root).addEventListener("click", () => this.app.run("rules.add"));
  },

  setFilter(changes, fromBox = false) {
    Object.assign(this, changes);
    this.draw();
    if (!fromBox) this.table.focus();
  },

  draw() {
    if (!$("#rule-results", this.root)) this.drawShell();
    // A change may have turned a filter off, to keep its row in view.
    $("#hide-disabled", this.root).checked = this.hideDisabled;
    $("#hide-seeds", this.root).checked = this.hideSeeds;
    const results = $("#rule-results", this.root);
    const rows = this.shown();
    const hidden = this.rules.length - rows.length;
    this.table.setRows(rows);
    if (rows.length) {
      if (!$("#rule-table", results)) {
        render(results, html`<section class="card table-card"><div id="rule-table"></div></section>
          <p class="muted small table-end" id="rule-more"></p>`);
      }
      this.table.draw($("#rule-table", results));
      $("#rule-more", results).textContent = hidden ? `${hidden.toLocaleString()} more hidden by the filters.` : "";
      return;
    }
    this.table.root = null;
    const none = !this.rules.length;
    render(results, html`<div class="empty-state">
      ${raw(icon("list-checks"))}
      <h2>${none ? "No rules yet" : "No rule matches"}</h2>
      ${none ? html`<p>Add one for transactions a category's description can't sort, such as transfers to a savings account.
          Or make one from a transaction: its <b>…</b> menu has <b>Make a rule from this…</b></p>
          <button type="button" class="btn" id="add-empty">${raw(icon("plus"))} New rule</button>`
        : html`<p>${hidden.toLocaleString()} ${hidden === 1 ? "rule is" : "rules are"} hidden by the search or the filters.</p>`}
    </div>`);
    $("#add-empty", results)?.addEventListener("click", () => this.app.run("rules.add"));
  },

  tableClick(event) {
    const button = event.target.closest("[data-actions]");
    if (!button) return;
    this.table.selectKey(button.dataset.actions);
    this.actions();
  },

  /** The On switch in a row. */
  async switched(event) {
    const box = event.target.closest("[data-toggle]");
    if (!box) return;
    this.table.selectKey(box.dataset.toggle);
    await this.toggle();
  },

  async actions() {
    const rule = this.table.selected();
    if (!rule) return;
    const offer = [
      ["rules.edit", "Edit…"],
      ["rules.toggle", rule.enabled ? "Disable" : "Enable"],
      rule.enabled && ["rules.apply", "Apply to existing transactions…"],
      ["rules.delete", "Delete…"],
    ].filter(Boolean);
    const id = await choose({
      title: `Rule ${rule.id}: ${whenText(rule)}`,
      items: offer.map(([value, label]) => ({ value, label, detail: this.app.keyHint(value).replace(/[()]/g, "").trim() })),
    });
    if (id) this.app.run(id);
    else this.table.focus();
  },

  /** After a change: reloads and selects rule `id`. */
  async changed(id) {
    await this.refresh();
    if (id !== undefined) this.table.selectKey(String(id), true);
    this.table.focus();
  },

  async add() {
    await this.openDialog(null);
  },

  async edit() {
    const rule = this.table.selected();
    if (rule) await this.openDialog(rule);
  },

  async openDialog(rule) {
    const done = await ruleDialog({ rule, categories: this.categories, txnCategories: this.txnCategories.filter((c) => !c.archived_at) });
    if (!done) {
      this.table.focus();
      return;
    }
    toast("success", rule ? `Rule ${done.rule.id} saved` : `Rule ${done.rule.id} added`, previewText(done.preview ?? { matches: 0 }));
    // Show it, even where a filter would hide it.
    if (!done.rule.enabled) this.hideDisabled = false;
    if (isSeed(done.rule)) this.hideSeeds = false;
    await this.changed(done.rule.id);
    await offerApply(done.rule, done.preview, this.txnCategories);
    this.table.focus();
  },

  async toggle() {
    const rule = this.table.selected();
    if (!rule) return;
    const action = rule.enabled ? "disable" : "enable";
    try {
      await api("POST", `/rules/${rule.id}/${action}`, {});
      toast("success", `Rule ${rule.id} ${action}d`, rule.enabled
        ? "It no longer sorts new transactions. Those it sorted keep their category." : "");
      if (rule.enabled && this.hideDisabled) this.hideDisabled = false; // keep the row where it was
      await this.changed(rule.id);
    } catch (e) {
      toast("error", `Rule ${rule.id} was not ${action}d`, messageOf(e));
      await this.changed(rule.id);
    }
  },

  async apply() {
    const rule = this.table.selected();
    if (!rule?.enabled) return;
    const preview = await api("POST", "/rules/preview", { id: rule.id });
    if (!preview.change) {
      toast("info", "Nothing to change", previewText(preview));
      return;
    }
    await offerApply(rule, preview, this.txnCategories);
    await this.changed(rule.id);
  },

  async remove() {
    const rule = this.table.selected();
    if (!rule) return;
    const deleted = await form({
      title: `Delete rule ${rule.id}?`,
      description: `${whenText(rule)} → ${this.categoryName(rule.transaction_category_id)}. Transactions it sorted keep their category. `
        + "To stop it for now and keep it, disable it instead.",
      fields: "",
      submit: "Delete",
      danger: true,
      save: () => api("DELETE", `/rules/${rule.id}`),
    });
    if (!deleted) {
      this.table.focus();
      return;
    }
    toast("success", `Rule ${rule.id} deleted`);
    const at = this.table.order.findIndex((r) => r.id === rule.id);
    await this.refresh();
    const next = this.table.order[Math.min(at, this.table.order.length - 1)];
    if (next) this.table.selectKey(String(next.id), true);
    this.table.focus();
  },
};
