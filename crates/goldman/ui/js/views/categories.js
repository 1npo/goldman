// Categories: each budget category with the transaction categories that count toward it.
// Add, rename, describe, move, archive, and restore them: what `goldman budget category`
// and `goldman txn-category` do. Nothing is ever deleted, only archived.

import { api } from "../tauri.js";
import { $, html, raw, render, messageOf, toast } from "../dom.js";
import { icon } from "../icons.js";
import { form } from "../form.js";
import { alertBox } from "../alert.js";
import { choose } from "../picker.js";
import { showPeriod, shownMonth } from "../period.js";
import { suggestRecategorize } from "../recategorize.js";
import { Table } from "../table.js";
import { money } from "../format.js";

const byName = (a, b) => a.name.localeCompare(b.name);

/** A budget's cap and its period: "$600.00 a month". */
const capText = (budget) => `${money(budget.cap)} a ${budget.period_kind}`;

/** How many transactions `members` have together; undefined if the server doesn't say. */
const total = (members) => (members.some((m) => m.transactions === undefined) ? undefined
  : members.reduce((sum, m) => sum + m.transactions, 0));

/** Where a row's kind of category is in the API. */
const pathOf = (row) => (row.isGroup ? "/categories" : "/transaction-categories");

/** The name input, with what is wrong with it beside it. `label` shows its "Name" label. */
const nameField = (value = "", { label = true } = {}) => html`<div class="field">
    ${label ? html`<label for="name">Name</label>` : ""}
    <input class="input" id="name" name="name" autocomplete="off" spellcheck="false" required value="${value}"
      ${label ? "" : raw('aria-label="Name"')} aria-describedby="name-error">
    <p class="field-error" id="name-error" role="alert" hidden></p>
  </div>`;

const hintField = (value = "") => html`<div class="field">
    <label for="hint">Description</label>
    <input class="input" id="hint" name="hint" autocomplete="off" value="${value}">
  </div>
  ${alertBox("notice", "Description is sent to the decision model. Including it may improve the accuracy of the model's decisions.")}`;

/** A form's `check` for its name: says beside the field that it is missing. */
function checkName(dialog) {
  const input = $("#name", dialog);
  const error = $("#name-error", dialog);
  const say = () => {
    const missing = !input.value.trim();
    error.textContent = missing ? "Give it a name." : "";
    error.hidden = !missing;
    input.setAttribute("aria-invalid", String(missing));
    return !missing;
  };
  input.addEventListener("input", () => { if (!error.hidden) say(); });
  return say;
}

/** `form()` for a dialog with a `nameField`. */
function nameForm({ fields, ...options }) {
  let check;
  return form({
    ...options,
    fields,
    errorFirst: true,
    init: (dialog) => { check = checkName(dialog); },
    check: () => {
      if (check()) return true;
      $("#name").focus();
      return false;
    },
  });
}

export default {
  id: "categories",
  title: "Categories",
  icon: "tags",
  needsServer: true,

  showArchived: false,

  commands: {
    "categories.add": (v) => v.add(),
    "categories.rename": (v) => v.rename(),
    "categories.describe": (v) => v.describe(),
    "categories.assign": (v) => v.assign(),
    "categories.archive": (v) => (v.table.selected().category.archived_at ? v.restore() : v.archive()),
    "categories.show-archived": (v) => v.toggleArchived(),
    "categories.show-transactions": (v) => v.showTransactions(),
  },

  can(id) {
    if (!this.groups) return false;
    const row = this.table.selected();
    switch (id) {
      case "categories.add":
      case "categories.show-archived":
        return true;
      case "categories.describe":
      case "categories.assign":
        return Boolean(row && !row.isGroup);
      default:
        return Boolean(row);
    }
  },

  focus() {
    this.table?.focus();
  },

  unmount() {
    this.mounted.abort();
    this.sized?.disconnect();
  },

  mount(root, app) {
    this.root = root;
    this.app = app;
    this.groups = null;
    this.mounted?.abort();
    this.mounted = new AbortController();
    root.addEventListener("click", (e) => this.tableClick(e), { signal: this.mounted.signal });
    root.addEventListener("scroll", () => this.markStuck(), { signal: this.mounted.signal });
    this.table = new Table({
      label: "Categories",
      stickyHeader: true,
      key: (r) => r.key,
      activate: () => this.actions(),
      rowClass: (r) => `${r.isGroup ? "group-row" : "member-row"}${r.category.archived_at ? " archived" : ""}`,
      columns: [
        {
          key: "name", label: "Category", className: "category-name",
          // Which is under which is otherwise told only by how the rows look.
          cell: (r) => html`<span class="${r.isGroup ? "strong" : ""}">${r.category.name}</span><span class="sr-only">${
            r.isGroup ? ", budget category" : `, in ${r.parent.name}`}</span>${
            r.category.archived_at ? html` <span class="badge" data-variant="outline">archived</span>` : ""}${
            this.note(r) ? html`<div class="muted small">${this.note(r)}</div>` : ""}`,
        },
        {
          key: "counts", label: "Counts as spending",
          cell: (r) => {
            if (!r.isGroup) return "";
            if (!r.category.counts_toward_spend) return html`<span class="muted">No</span>`;
            return r.category.is_contribution ? "As a contribution" : "Yes";
          },
        },
        {
          key: "budget", label: "Budget", align: "end",
          cell: (r) => {
            if (!r.isGroup) return "";
            if (!r.budget) return html`<span class="muted">—</span>`;
            return html`<button type="button" class="btn" data-variant="link" data-size="sm" data-budget="${r.key}" data-row-stop tabindex="-1"
              title="Show it in Budgets">${capText(r.budget)}</button>`;
          },
        },
        {
          key: "transactions", label: "Transactions", align: "end",
          cell: (r) => {
            if (r.transactions === undefined) return html`<span class="muted">—</span>`; // a server before counts
            if (!r.transactions) return html`<span class="muted">0</span>`;
            return html`<button type="button" class="btn" data-variant="link" data-size="sm" data-transactions="${r.key}" data-row-stop tabindex="-1"
              title="Show them in Transactions">${r.transactions.toLocaleString()}</button>`;
          },
        },
        {
          key: "actions", label: html`<span class="sr-only">Actions</span>`, className: "actions-cell", fixed: true,
          cell: (r) => html`<button type="button" class="btn" data-variant="ghost" data-size="icon-xs" data-actions="${r.key}"
            aria-label="Actions for ${r.category.name}" tabindex="-1">${raw(icon("ellipsis"))}</button>`,
        },
      ],
    });
    return this.refresh();
  },

  /** The line under a row's name. */
  note(row) {
    if (!row.isGroup) return row.category.description;
    if (row.hidden) return `${row.hidden.toLocaleString()} of its transactions ${row.hidden === 1 ? "is" : "are"} in archived categories`;
    return row.members ? "" : "No transaction categories";
  },

  async refresh() {
    const { signal } = this.mounted;
    const [categories, members, budgets] = await Promise.all([
      api("GET", "/categories?include_archived=true"),
      api("GET", "/transaction-categories?include_archived=true&counts=true"),
      api("GET", "/budgets/current"),
    ]);
    if (signal.aborted) return;
    const caps = new Map(budgets.map((b) => [b.category.id, b.budget]));
    const archivedLast = (a, b) => Number(Boolean(a.archived_at)) - Number(Boolean(b.archived_at)) || byName(a, b);
    this.groups = categories.sort(archivedLast).map((category) => ({
      category,
      budget: caps.get(category.id) ?? null,
      members: members.filter((m) => m.budget_category_id === category.id).sort(archivedLast),
    }));
    this.draw();
  },

  onServerEvent(name) {
    if (!["categories_changed", "categorized", "job_finished", "budget_changed", "hello"].includes(name)) return;
    this.refresh().catch((e) => toast("error", "The categories did not load", messageOf(e)));
  },

  /** The table's rows: each group's own, then its members'. */
  rows() {
    const shown = (c) => this.showArchived || !c.archived_at;
    return this.groups.flatMap((group) => {
      const members = group.members.filter(shown);
      if (!shown(group.category) && !members.length) return [];
      return [
        {
          key: `b${group.category.id}`, isGroup: true, category: group.category, budget: group.budget, members: members.length,
          // Archived ones too, shown or not: their transactions still count toward it.
          transactions: total(group.members),
          hidden: total(group.members.filter((m) => !shown(m))),
        },
        ...members.map((m) => ({ key: `t${m.id}`, isGroup: false, category: m, parent: group.category, transactions: m.transactions })),
      ];
    });
  },

  draw() {
    const rows = this.rows();
    const archived = this.groups.flatMap((g) => [g.category, ...g.members]).filter((c) => c.archived_at).length;
    const hint = (id) => this.app.keyHint(id);
    this.table.setRows(rows);
    render(this.root, html`<div class="page wide sticky-page">
      <div class="sticky-bar"><header class="view-head">
        <div class="view-actions">
          <label class="show-archived" title="Show archived categories${hint("categories.show-archived")}">
            <input type="checkbox" class="input" id="show-archived" ${this.showArchived ? "checked" : ""}> Show archived${archived ? ` (${archived})` : ""}</label>
          <button type="button" class="btn" data-variant="outline" data-size="sm" id="recategorize"
            title="Run rules and the decision model again${hint("classify.reclassify")}">${raw(icon("refresh-cw"))} Re-categorize…</button>
          <button type="button" class="btn" data-size="sm" id="add" title="Add a category${hint("categories.add")}">${raw(icon("plus"))} Add a category</button>
        </div>
      </header></div>
      ${rows.length ? html`<section class="card table-card"><div id="category-table"></div></section>`
        : html`<div class="empty-state">
          ${raw(icon("tags"))}
          <h2>${archived ? "Every category is archived" : "No categories yet"}</h2>
          ${archived ? html`<p>Show the archived ones to restore them, or add another.</p>`
            : html`<p>Add one here, or create a starter set with the button or command below.</p>
              <button type="button" class="btn" id="starter-set">${raw(icon("plus"))} Add the starter set</button>
              <code>goldman budget init --with-txn-categories</code>`}
        </div>`}
    </div>`);
    if (rows.length) this.table.draw($("#category-table", this.root));
    else this.table.root = null;
    this.stick();
    $("#recategorize", this.root).addEventListener("click", () => this.app.run("classify.reclassify"));
    $("#add", this.root).addEventListener("click", () => this.app.run("categories.add"));
    $("#show-archived", this.root).addEventListener("change", () => this.toggleArchived());
    $("#starter-set", this.root)?.addEventListener("click", (e) => this.addStarterSet(e.currentTarget));
  },

  /** The default categories, as `goldman budget init --with-txn-categories` makes them. */
  async addStarterSet(button) {
    button.disabled = true;
    try {
      await api("POST", "/categories/init", { with_transaction_categories: true });
      toast("success", "Added the starter set");
      suggestRecategorize();
      await this.refresh();
      this.table.focus();
    } catch (e) {
      toast("error", "The starter set was not added", messageOf(e));
      button.disabled = false;
    }
  },

  /** The headings stick beneath the bar, whose height is that of its row. */
  stick() {
    const bar = $(".sticky-bar", this.root);
    const page = $(".sticky-page", this.root);
    this.sized?.disconnect();
    let top = null; // set only when it changes: it restyles the whole table
    this.sized = new ResizeObserver(() => {
      if (top === bar.offsetHeight) return;
      top = bar.offsetHeight;
      page.style.setProperty("--table-top", `${top}px`);
    });
    this.sized.observe(bar);
    this.markStuck();
  },

  markStuck() {
    $(".sticky-page", this.root)?.toggleAttribute("data-stuck", this.root.scrollTop > 12);
  },

  toggleArchived() {
    const focused = document.activeElement?.id;
    this.showArchived = !this.showArchived;
    this.draw();
    if (focused === "show-archived") $("#show-archived", this.root).focus();
    else this.table.focus();
  },

  tableClick(event) {
    const button = event.target.closest("[data-actions], [data-budget], [data-transactions]");
    if (!button) return;
    this.table.selectKey(button.dataset.actions ?? button.dataset.budget ?? button.dataset.transactions);
    if (button.dataset.actions) this.actions();
    else if (button.dataset.transactions) this.showTransactions();
    else this.showBudget();
  },

  /** What can be done with the selected row, as a list to pick from. */
  async actions() {
    const row = this.table.selected();
    if (!row) return;
    const archived = Boolean(row.category.archived_at);
    const offer = [
      row.isGroup && !archived && ["add-member", "Add a transaction category to it…"],
      ["categories.rename", "Rename…"],
      !row.isGroup && ["categories.describe", "Edit the description…"],
      !row.isGroup && ["categories.assign", "Move to another budget category…"],
      ["categories.show-transactions", "Show its transactions"],
      row.isGroup && !archived && ["budget", row.budget ? "Show its budget" : "Go to Budgets to set a budget"],
      row.isGroup && !archived && row.category.counts_toward_spend && ["contribution",
        row.category.is_contribution ? "Make its budget a limit" : "Make its budget a target (contributions)"],
      ["categories.archive", archived ? "Restore" : "Archive…"],
    ].filter(Boolean);
    const id = await choose({
      title: row.isGroup ? `${row.category.name} (budget category)` : `${row.category.name} (in ${row.parent.name})`,
      items: offer.map(([value, label]) => ({ value, label, detail: this.app.keyHint(value).replace(/[()]/g, "").trim() })),
    });
    if (id === "add-member") await this.addMember();
    else if (id === "budget") this.showBudget();
    else if (id === "contribution") await this.toggleContribution(row);
    else if (id) this.app.run(id);
    else this.table.focus();
  },

  /** Makes a budget category's budget a target to reach, or a limit again. */
  async toggleContribution(row) {
    const { name, is_contribution: was } = row.category;
    try {
      await api("POST", "/categories/contribution", { name, contribution: !was });
      await this.changed(row.key, was ? `The ${name} budget is a limit` : `The ${name} budget is a target`, "", { affects: false });
    } catch (e) {
      toast("error", `${name} was not changed`, messageOf(e));
    }
  },

  /** After a change: says so, reloads, and selects the row `key`. */
  async changed(key, title, description = "", { affects = true } = {}) {
    toast("success", title, description);
    if (affects) suggestRecategorize();
    await this.refresh();
    this.table.selectKey(key, true);
  },

  async add() {
    const open = this.groups.filter((g) => !g.category.archived_at);
    if (!open.length) {
      await this.addGroup();
      return;
    }
    const kind = await choose({
      title: "Add a category",
      items: [
        { value: "member", label: "Transaction category" },
        { value: "group", label: "Budget category" },
      ],
    });
    if (kind === "member") await this.addMember();
    if (kind === "group") await this.addGroup();
  },

  /** Adds a transaction category, under the selected group unless the user picks another. */
  async addMember() {
    const row = this.table.selected();
    const under = row?.isGroup ? row.category.id : row?.parent.id;
    const added = await nameForm({
      title: "Add a transaction category",
      fields: html`${nameField()}
        <div class="field">
          <label for="budget_category">Budget category</label>
          <select class="select" id="budget_category" name="budget_category">
            ${this.groups.filter((g) => !g.category.archived_at).map(({ category: c }) => html`<option value="${c.name}"
              ${c.id === under ? "selected" : ""}>${c.name}</option>`)}
          </select>
        </div>
        ${hintField()}`,
      submit: "Add",
      save: (values) => api("POST", "/transaction-categories", {
        name: values.name.trim(), budget_category: values.budget_category, hint: values.hint,
      }),
    });
    if (added) await this.changed(`t${added.id}`, `Added ${added.name}`);
  },

  async addGroup() {
    let member = false;
    const added = await nameForm({
      title: "Add a budget category",
      fields: html`${nameField("", { label: false })}
        <fieldset class="field choice">
          <label><input class="input" type="checkbox" name="counts" checked> Counts as spending</label>
          <label><input class="input" type="checkbox" name="member" checked> Also add a transaction category of this name</label>
        </fieldset>`,
      submit: "Add",
      save: (values) => {
        member = "member" in values;
        return api("POST", "/categories", {
          name: values.name.trim(), counts_toward_spend: "counts" in values, with_transaction_category: member,
        });
      },
    });
    // Only a transaction category gives the classifier a new choice.
    if (added) await this.changed(`b${added.id}`, `Added ${added.name}`, "", { affects: member });
  },

  async rename() {
    const row = this.table.selected();
    const old = row.category.name;
    const renamed = await nameForm({
      title: `Rename ${old}`,
      fields: html`${nameField(old)}${alertBox("notice", "Applies to all transactions using this category")}`,
      submit: "Rename",
      save: (values) => api("POST", `${pathOf(row)}/rename`, { old, new: values.name.trim() }),
    });
    if (renamed) await this.changed(row.key, `${old} is now ${renamed.name}`, "", { affects: !row.isGroup });
  },

  async describe() {
    const row = this.table.selected();
    const { name, description } = row.category;
    const saved = await form({
      title: `Describe ${name}`,
      errorFirst: true,
      fields: hintField(description ?? ""),
      save: (values) => api("POST", "/transaction-categories/describe", { name, hint: values.hint }),
    });
    if (saved) await this.changed(row.key, `${name}: ${saved.description ? "description saved" : "no description"}`);
  },

  async assign() {
    const row = this.table.selected();
    const { name } = row.category;
    const to = await choose({
      title: `Move ${name} and its past transactions to`,
      placeholder: "Type a budget category…",
      items: this.groups.filter((g) => !g.category.archived_at).map(({ category: c }) => ({
        value: c.name, label: c.name, detail: c.counts_toward_spend ? "" : "not spending",
      })),
      current: row.parent.name,
    });
    if (to === null || to === row.parent.name) {
      this.table.focus();
      return;
    }
    try {
      const { alerts } = await api("POST", "/transaction-categories/assign", { name, budget_category: to });
      const sent = alerts?.subjects?.length ?? 0;
      await this.changed(row.key, `${name} is now in ${to}`, sent ? `${sent} budget ${sent === 1 ? "alert" : "alerts"} sent.` : "");
    } catch (e) {
      toast("error", `${name} was not moved`, messageOf(e));
    }
  },

  async archive() {
    const row = this.table.selected();
    const { name } = row.category;
    let description = html`The <strong>${name}</strong> category will remain on existing transactions, but it won't be available to new transactions. You can restore it at any time.`;
    let budget = null;
    if (row.isGroup) {
      const members = this.groups.find((g) => g.category.id === row.category.id).members.filter((m) => !m.archived_at);
      if (members.length) {
        toast("info", `${name} still has transaction categories`,
          `Move or archive these first: ${members.map((m) => m.name).join(", ")}.`);
        return;
      }
      // The newest version, which may start later than today.
      budget = (await api("GET", `/budgets/history?category=${encodeURIComponent(name)}`)).at(-1);
      if (!budget?.cap) budget = null;
      description = budget
        ? html`The <strong>${name}</strong> category will be removed from Budgets, and its budget of ${capText(budget)} will end now. You can restore the category at any time, but not its budget. Past spending will remain in reports.`
        : html`The <strong>${name}</strong> category will be removed from Budgets. You can restore it at any time. Past spending will remain in reports.`;
    }
    const archived = await form({
      title: `Archive ${name}?`,
      description,
      fields: "",
      submit: budget ? "End the budget and archive" : "Archive",
      errorFirst: true,
      danger: true,
      save: () => api("POST", `${pathOf(row)}/archive`, row.isGroup ? { name, force: Boolean(budget) } : { name }),
    });
    if (archived) await this.changed(row.key, `Archived ${name}`, this.showArchived ? "" : "Show archived lists it, to restore it.", { affects: !row.isGroup });
  },

  async restore() {
    const row = this.table.selected();
    const { name } = row.category;
    try {
      await api("POST", `${pathOf(row)}/restore`, { name });
      await this.changed(row.key, `Restored ${name}`, "", { affects: !row.isGroup });
    } catch (e) {
      toast("error", `${name} was not restored`, messageOf(e));
    }
  },

  showTransactions() {
    const row = this.table.selected();
    this.app.go("transactions", {
      filters: { [row.isGroup ? "category_id" : "txn_category_id"]: row.category.id },
    });
  },

  /** Budgets, at this month. */
  showBudget() {
    showPeriod("month", null, shownMonth);
    this.app.go("budgets");
  },
};
