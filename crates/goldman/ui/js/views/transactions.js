// Transactions: newest first, up to the server's 500, with a search and filters (budget
// category, account, dates, only those waiting for a category). Change a category
// (and add a rule, as `goldman review` offers), link a detail (an Amazon or PayPal
// purchase) to the charge that paid for it, unlink, and show what a row is linked with.

import { api } from "../tauri.js";
import { $, $$, html, raw, render, messageOf, toast } from "../dom.js";
import { icon } from "../icons.js";
import { choose } from "../picker.js";
import { form } from "../form.js";
import { Table } from "../table.js";
import { addDays, amountOf, day, fullDate, isDay, money, today } from "../format.js";

/** The server's limit, when no `limit` is given. */
const LIMIT = 500;

const SOURCES = {
  rule: "Set by a rule",
  jev: "Set by Jev",
  manual: "Chosen by hand",
  inherited: "Kept from the pending transaction",
};

const EMPTY_FILTERS = {
  text: "", category_id: null, account_id: null, since: null, until: null, review_only: false,
  only_ids: null, only_label: null,
};

const idOf = (row) => row.transaction.transaction_id;

/** A transaction id as a path segment. Amazon ids hold colons, which paths allow. */
const segment = (id) => encodeURIComponent(id).replace(/%3A/gi, ":");
const describe = (t) => t.merchant_name || t.name;

/** The bank's own text, when it says more than the merchant's name. */
const subline = (t) => (t.merchant_name && t.name.toLowerCase() !== t.merchant_name.toLowerCase() ? t.name : "");

/** A transaction in a title: "Amazon: Book", "Nopa". */
const titleOf = (t) => (subline(t) ? `${t.merchant_name}: ${t.name}` : describe(t));

export default {
  id: "transactions",
  title: "Transactions",
  icon: "receipt-text",
  needsServer: true,

  filters: { ...EMPTY_FILTERS },

  commands: {
    "transactions.search": (v) => $("#search", v.root)?.focus(),
    "transactions.filter.category": (v) => v.pickCategoryFilter(),
    "transactions.filter.account": (v) => v.pickAccountFilter(),
    "transactions.filter.dates": (v) => v.pickDates(),
    "transactions.filter.review": (v) => v.setFilters({ review_only: !v.filters.review_only }),
    "transactions.filter.clear": (v) => v.setFilters({ ...EMPTY_FILTERS }),
    "transactions.categorize": (v) => v.categorize(),
    "transactions.link": (v) => v.link(),
    "transactions.unlink": (v) => v.unlink(),
    "transactions.show-linked": (v) => v.showLinked(),
    "transactions.sort": (v) => v.table.pickSort(),
    "transactions.sort.reverse": (v) => v.table.reverse(),
  },

  can(id) {
    const row = this.table?.selected();
    switch (id) {
      case "transactions.categorize":
      case "transactions.sort":
      case "transactions.sort.reverse":
        return Boolean(row);
      case "transactions.link":
        return Boolean(row?.is_detail);
      case "transactions.unlink":
      case "transactions.show-linked":
        return Boolean(row && (row.linked_to || row.covers > 0));
      default:
        return Boolean(this.rows);
    }
  },

  /** Puts the keyboard focus on the table, so the arrow keys move through it. */
  focus() {
    this.table?.focus();
  },

  /** options.filters: filters to show (from another view), replacing the current ones. */
  mount(root, app, options = {}) {
    this.root = root;
    this.app = app;
    this.rows = null;
    if (options.filters) this.filters = { ...EMPTY_FILTERS, ...options.filters };
    this.table = new Table({
      label: "Transactions",
      key: idOf,
      activate: () => this.categorize(),
      rowClass: (r) => [r.covers > 0 ? "superseded" : "", r.transaction.pending ? "pending" : ""].join(" "),
      columns: [
        { key: "date", label: "Date", sort: (r) => r.transaction.date, cell: (r) => html`<span class="nowrap">${day(r.transaction.date)}</span>` },
        {
          key: "description", label: "Description", sort: (r) => describe(r.transaction).toLowerCase(), className: "wide-cell",
          cell: (r) => this.descriptionCell(r),
        },
        { key: "account", label: "Account", sort: (r) => r.account_name, cell: (r) => html`<span class="muted">${r.account_name}</span>` },
        { key: "category", label: "Category", sort: (r) => r.category?.name ?? null, cell: (r) => this.categoryCell(r) },
        {
          key: "amount", label: "Amount", align: "end", sort: (r) => amountOf(r.transaction.amount),
          cell: (r) => {
            const inflow = amountOf(r.transaction.amount) > 0;
            return html`<span class="amount${inflow ? " inflow" : ""}">${inflow ? "+" : ""}${money(r.transaction.amount)}</span>`;
          },
        },
        {
          key: "actions", label: raw('<span class="sr-only">Actions</span>'), className: "actions-cell",
          cell: (r) => html`<button type="button" class="btn" data-variant="ghost" data-size="icon-xs" data-actions="${idOf(r)}"
            aria-label="Actions for ${describe(r.transaction)}" tabindex="-1">${raw(icon("ellipsis"))}</button>`,
        },
      ],
    });
    return this.refresh();
  },

  descriptionCell(r) {
    const t = r.transaction;
    const badges = [];
    if (t.pending) badges.push(html`<span class="badge" data-variant="outline">pending</span>`);
    if (r.linked_to) badges.push(html`<span class="badge" data-variant="secondary" title="Linked to the charge that paid for it">${raw(icon("link"))} linked</span>`);
    if (r.covers > 0) {
      badges.push(html`<span class="badge" data-variant="secondary" title="Its linked purchases carry the spending">
        ${raw(icon("link"))} ${r.covers} ${r.covers === 1 ? "purchase" : "purchases"}</span>`);
    }
    const sub = subline(t);
    return html`<div class="txn-desc"><span class="strong">${describe(t)}</span>${badges}</div>
      ${sub ? html`<div class="muted small txn-sub">${sub}</div>` : ""}`;
  },

  categoryCell(r) {
    if (r.covers > 0) return html`<span class="muted">split among its purchases</span>`;
    if (!r.category) return html`<span class="needs-category">${raw(icon("circle-alert"))} Needs a category</span>`;
    const parent = r.budget_category && r.budget_category.name !== r.category.name
      ? html`<small class="muted"> · ${r.budget_category.name}</small>` : "";
    return html`<span title="${SOURCES[r.source] ?? ""}">${r.category.name}${parent}
      ${r.source === "manual" ? "" : html` <span class="source">${r.source}</span>`}</span>`;
  },

  async refresh() {
    const f = this.filters;
    const query = new URLSearchParams();
    if (f.text.trim()) query.set("text", f.text.trim());
    if (f.category_id !== null) query.set("category_id", f.category_id);
    if (f.account_id) query.set("account_id", f.account_id);
    if (f.since) query.set("since", f.since);
    if (f.until) query.set("until", f.until);
    if (f.review_only) query.set("review_only", "true");
    if (f.only_ids) query.set("only_ids", f.only_ids.join(","));
    const [rows, categories, txnCategories, accounts] = await Promise.all([
      api("GET", `/transactions?${query}`),
      api("GET", "/categories"),
      api("GET", "/transaction-categories"),
      api("GET", "/accounts"),
    ]);
    if (f !== this.filters) return; // the filters changed while this was loading
    this.rows = rows;
    this.categories = categories;
    this.txnCategories = txnCategories;
    this.accounts = accounts;
    this.table.setRows(rows);
    this.draw();
  },

  /** Changes some filters and reloads; the search keeps its focus. */
  async setFilters(changes) {
    this.filters = { ...this.filters, ...changes };
    try {
      await this.refresh();
    } catch (e) {
      toast("error", "The transactions did not load", messageOf(e));
    }
  },

  /** The active filters as removable chips. */
  chips() {
    const f = this.filters;
    const chips = [];
    const name = (list, id, key = "id") => list?.find((x) => x[key] === id)?.name ?? id;
    if (f.only_ids) chips.push(["only_ids", "link", f.only_label ?? "Linked transactions"]);
    if (f.review_only) chips.push(["review_only", "circle-alert", "Needs a category"]);
    if (f.category_id !== null) chips.push(["category_id", "tag", `Category: ${name(this.categories, f.category_id)}`]);
    if (f.account_id) chips.push(["account_id", "credit-card", `Account: ${name(this.accounts, f.account_id, "account_id")}`]);
    if (f.since || f.until) {
      const text = f.since && f.until
        ? (f.since === f.until ? fullDate(f.since) : `${fullDate(f.since)} – ${fullDate(f.until)}`)
        : f.since ? `From ${fullDate(f.since)}` : `Until ${fullDate(f.until)}`;
      chips.push(["dates", "calendar", text]);
    }
    return chips;
  },

  draw() {
    const f = this.filters;
    const hint = (id) => this.app.keyHint(id);
    const chips = this.chips();
    const filtered = chips.length || f.review_only || f.text.trim();
    const count = this.rows.length;
    const searchFocused = document.activeElement?.id === "search";
    const caret = searchFocused ? document.activeElement.selectionStart : null;

    render(this.root, html`<div class="page wide">
      <div class="toolbar" role="toolbar" aria-label="Filters">
        <div class="search">
          ${raw(icon("search"))}
          <input class="input" type="search" id="search" placeholder="Search merchant or description"
            aria-label="Search${hint("transactions.search")}" value="${f.text}" autocomplete="off" spellcheck="false">
        </div>
        <button type="button" class="btn" data-variant="outline" data-size="sm" id="by-category" title="Filter by budget category${hint("transactions.filter.category")}">
          ${raw(icon("tag"))} Category</button>
        <button type="button" class="btn" data-variant="outline" data-size="sm" id="by-account" title="Filter by account${hint("transactions.filter.account")}">
          ${raw(icon("credit-card"))} Account</button>
        <button type="button" class="btn" data-variant="outline" data-size="sm" id="by-dates" title="Filter by dates${hint("transactions.filter.dates")}">
          ${raw(icon("calendar"))} Dates</button>
        <button type="button" class="btn" data-variant="${f.review_only ? "secondary" : "outline"}" data-size="sm" id="review"
          aria-pressed="${String(f.review_only)}" title="Only those without a category${hint("transactions.filter.review")}">
          ${raw(icon("circle-alert"))} Needs a category</button>
      </div>

      ${chips.length ? html`<div class="chips" aria-label="Active filters">
        ${chips.map(([key, glyph, text]) => html`<span class="chip">${raw(icon(glyph))}${text}
          <button type="button" class="chip-remove" data-clear="${key}" aria-label="Remove the filter ${text}">${raw(icon("x"))}</button></span>`)}
        <button type="button" class="btn" data-variant="link" data-size="sm" id="clear" title="Clear the filters${hint("transactions.filter.clear")}">Clear all</button>
      </div>` : ""}

      <p class="muted small count" aria-live="polite">${count === 0 ? "" : count >= LIMIT
        ? `The newest ${LIMIT} that match; narrow the filters to see older ones.`
        : `${count} ${count === 1 ? "transaction" : "transactions"}${filtered ? " match" : ""}`}</p>

      ${count ? html`<section class="card table-card"><div id="txn-table"></div></section>`
        : html`<div class="empty-state">
          ${raw(icon(f.review_only && !chips.length && !f.text ? "circle-check" : "receipt-text"))}
          <h2>${f.review_only && !chips.length && !f.text ? "Everything has a category" : "No transaction matches"}</h2>
          ${filtered ? html`<button type="button" class="btn" data-variant="outline" id="clear-empty">Clear the filters</button>` : ""}
        </div>`}
    </div>`);

    if (count) this.table.draw($("#txn-table", this.root));
    this.wire();
    if (searchFocused) {
      const search = $("#search", this.root);
      search.focus();
      search.setSelectionRange(caret, caret);
    }
  },

  wire() {
    const root = this.root;
    const search = $("#search", root);
    let timer = null;
    search.addEventListener("input", () => {
      clearTimeout(timer);
      timer = setTimeout(() => this.setFilters({ text: search.value }), 200);
    });
    search.addEventListener("keydown", (e) => {
      if (e.key === "Enter" || e.key === "Escape" || e.key === "ArrowDown") {
        e.preventDefault();
        if (e.key === "Escape" && search.value) {
          search.value = "";
          this.setFilters({ text: "" });
        }
        this.table.focus();
      }
    });
    $("#by-category", root).addEventListener("click", () => this.pickCategoryFilter());
    $("#by-account", root).addEventListener("click", () => this.pickAccountFilter());
    $("#by-dates", root).addEventListener("click", () => this.pickDates());
    $("#review", root).addEventListener("click", () => this.setFilters({ review_only: !this.filters.review_only }));
    for (const id of ["#clear", "#clear-empty"]) {
      $(id, root)?.addEventListener("click", () => this.setFilters({ ...EMPTY_FILTERS }));
    }
    for (const b of $$("[data-clear]", root)) {
      b.addEventListener("click", () => {
        const key = b.dataset.clear;
        if (key === "dates") this.setFilters({ since: null, until: null });
        else if (key === "only_ids") this.setFilters({ only_ids: null, only_label: null });
        else if (key === "review_only") this.setFilters({ review_only: false });
        else this.setFilters({ [key]: null });
      });
    }
    for (const b of $$("[data-actions]", root)) {
      b.addEventListener("click", () => {
        this.table.selectKey(b.dataset.actions);
        this.actions();
      });
    }
  },

  async pickCategoryFilter() {
    const items = [
      { value: "", label: "Any category" },
      ...this.categories.map((c) => ({ value: c.id, label: c.name, detail: c.counts_toward_spend ? "" : "not counted" })),
    ];
    const id = await choose({ title: "Filter by budget category", items, current: this.filters.category_id ?? "" });
    if (id !== null) this.setFilters({ category_id: id === "" ? null : id });
  },

  async pickAccountFilter() {
    const items = [
      { value: "", label: "Any account" },
      ...this.accounts.map((a) => ({
        value: a.account_id, label: a.name,
        detail: [a.subtype ?? a.kind, a.mask ? `···${a.mask}` : ""].filter(Boolean).join(" "),
      })),
    ];
    const id = await choose({ title: "Filter by account", items, current: this.filters.account_id ?? "" });
    if (id !== null) this.setFilters({ account_id: id || null });
  },

  async pickDates() {
    const f = this.filters;
    const now = today();
    const monthStart = `${now.slice(0, 7)}-01`;
    const lastMonthEnd = addDays(monthStart, -1);
    const presets = [
      ["This month", monthStart, now],
      ["Last month", `${lastMonthEnd.slice(0, 7)}-01`, lastMonthEnd],
      ["Last 30 days", addDays(now, -29), now],
      ["This year", `${now.slice(0, 4)}-01-01`, now],
    ];
    await form({
      title: "Filter by dates",
      description: "Days as YYYY-MM-DD. Either end can be left empty; the same day twice shows that day.",
      fields: html`<div class="presets">${presets.map(([label, since, until]) => html`<button type="button" class="btn" data-variant="outline" data-size="sm"
          data-since="${since}" data-until="${until}">${label}</button>`)}</div>
        <div class="field-row">
          <div class="field"><label for="since">From</label>
            <input class="input mono" id="since" name="since" placeholder="YYYY-MM-DD" autocomplete="off" value="${f.since ?? ""}"></div>
          <div class="field"><label for="until">Until</label>
            <input class="input mono" id="until" name="until" placeholder="YYYY-MM-DD" autocomplete="off" value="${f.until ?? ""}"></div>
        </div>`,
      submit: "Apply",
      init: (dialog) => {
        for (const b of $$("[data-since]", dialog)) {
          b.addEventListener("click", () => {
            $("#since", dialog).value = b.dataset.since;
            $("#until", dialog).value = b.dataset.until;
            $("form", dialog).requestSubmit();
          });
        }
      },
      save: async (values) => {
        const [since, until] = [values.since.trim(), values.until.trim()];
        for (const [name, text] of [["From", since], ["Until", until]]) {
          if (text && !isDay(text)) throw new Error(`${name}: give a day as YYYY-MM-DD, such as ${now}.`);
        }
        if (since && until && since > until) throw new Error("The first day comes after the last.");
        await this.setFilters({ since: since || null, until: until || null });
        return true;
      },
    });
  },

  /** The actions for the selected row, as a list to pick from. */
  async actions() {
    const row = this.table.selected();
    if (!row) return;
    const offer = [
      ["transactions.categorize", "Change the category…"],
      ["transactions.link", "Link to the charge that paid for it…"],
      ["transactions.unlink", row.covers > 0 ? "Unlink its purchases" : "Unlink"],
      ["transactions.show-linked", "Show what it is linked with"],
    ].filter(([id]) => this.can(id));
    const id = await choose({
      title: titleOf(row.transaction),
      items: offer.map(([value, label]) => ({ value, label, detail: this.app.keyHint(value).replace(/[()]/g, "").trim() })),
    });
    if (id) this.commands[id](this);
  },

  async categorize() {
    const row = this.table.selected();
    if (!row) return;
    const t = row.transaction;
    const parents = new Map(this.categories.map((c) => [c.id, c.name]));
    const categoryId = await choose({
      title: `Category for ${titleOf(t)} (${money(t.amount)}, ${fullDate(t.date)})`,
      placeholder: "Type a category…",
      items: this.txnCategories.map((c) => ({
        value: c.id, label: c.name, group: parents.get(c.budget_category_id) ?? "", keywords: c.description ?? "",
        detail: c.description ?? "",
      })).sort((a, b) => a.group.localeCompare(b.group) || a.label.localeCompare(b.label)),
      current: row.category?.id,
    });
    if (categoryId === null) return;
    let rule = null;
    try {
      const options = await api("GET", `/transactions/${segment(idOf(row))}/rule-options?category_id=${categoryId}`);
      if (options.length > 1) {
        const picked = await choose({
          title: "Also add a rule for transactions like this one?",
          items: options.map((o, i) => ({ value: i, label: o.label, detail: i === 0 ? "only this transaction" : "" })),
        });
        if (picked === null) return; // closed: change nothing
        rule = options[picked].rule;
      }
      const answer = await api("PUT", `/transactions/${segment(idOf(row))}/category`, {
        category_id: categoryId,
        ...(rule ? { rule: { field: rule.field, match_kind: rule.match_kind, pattern: rule.pattern } } : {}),
      });
      const lines = [];
      if (answer.rule) lines.push(`Rule added${answer.also_classified ? `; it categorized ${answer.also_classified} more` : ""}.`);
      const sent = answer.alerts?.subjects?.length ?? 0;
      if (sent) lines.push(`${sent} budget ${sent === 1 ? "alert" : "alerts"} sent.`);
      toast("success", `${titleOf(t)}: ${answer.category.name}`, lines.join("\n"));
      await this.refresh();
      this.table.focus();
    } catch (e) {
      toast("error", "The category was not changed", messageOf(e));
    }
  },

  async link() {
    const row = this.table.selected();
    if (!row?.is_detail) return;
    const t = row.transaction;
    try {
      const candidates = await api("GET", `/transactions/${segment(idOf(row))}/link-candidates`);
      if (!candidates.length) {
        toast("info", "No charge to link to", "No charge within 10 days of it.");
        return;
      }
      const settlement = await choose({
        title: `The charge that paid for ${titleOf(t)} (${money(t.amount)}, ${fullDate(t.date)})`,
        placeholder: "Type to filter charges…",
        items: candidates.map((c) => ({
          value: c.transaction.transaction_id,
          label: `${describe(c.transaction)} · ${money(c.transaction.amount)}`,
          detail: `${day(c.transaction.date)} · ${c.account_name}`,
          group: c.transaction.amount.amount === t.amount.amount ? "Same amount" : "Other charges nearby",
        })),
        current: row.linked_to ?? undefined,
      });
      if (settlement === null) return;
      await api("PUT", `/transactions/${segment(idOf(row))}/link`, { settlement_id: settlement });
      toast("success", `${titleOf(t)} is linked`, "Its charge's spending now follows the purchase.");
      await this.refresh();
      this.table.focus();
    } catch (e) {
      toast("error", "Not linked", messageOf(e));
    }
  },

  async unlink() {
    const row = this.table.selected();
    if (!row || !(row.linked_to || row.covers > 0)) return;
    try {
      const { removed } = await api("DELETE", `/transactions/${segment(idOf(row))}/link`);
      toast("success", `Unlinked ${removed} ${removed === 1 ? "link" : "links"}`,
        "Links made automatically stay undone when goldman reconciles again.");
      await this.refresh();
      this.table.focus();
    } catch (e) {
      toast("error", "Not unlinked", messageOf(e));
    }
  },

  async showLinked() {
    const row = this.table.selected();
    if (!row || !(row.linked_to || row.covers > 0)) return;
    try {
      const ids = await api("GET", `/transactions/${segment(idOf(row))}/linked`);
      await this.setFilters({
        ...EMPTY_FILTERS, only_ids: ids, only_label: `Linked with ${titleOf(row.transaction)}`,
      });
    } catch (e) {
      toast("error", "Could not show the links", messageOf(e));
    }
  },
};
