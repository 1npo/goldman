// Transactions: every one, newest first, with one search and one filter
// panel (transaction-filters.js) in a bar that stays in view, as the headings do. Change
// a category (and add a rule, as `goldman review` offers), link a detail (an Amazon or
// PayPal purchase) to the charge that paid for it, or a refund to its purchase, unlink, and show what a row is linked
// with. The columns can be rearranged (table.js). Rows can be checked (table.js's
// multiSelect): what can be done with them is in the Actions menu (actions-menu.js), and the keys
// act on the one checked row, or on the highlighted row when none is checked. A category
// set on several rows has an undo, and a rule can be made from rows that share a
// merchant or description (rules.js). Import brings in purchases from a file
// (amazon-import.js).

import { recategorize } from "../recategorize.js";
import { api } from "../tauri.js";
import { $, $$, announce, html, messageOf, raw, render, toast } from "../dom.js";
import { icon } from "../icons.js";
import { choose } from "../picker.js";
import { form } from "../form.js";
import { compactTable, resultTable } from "../results.js";
import { alertBox } from "../alert.js";
import { Table } from "../table.js";
import { hideTooltip, tooltips } from "../tooltip.js";
import { amountOf, day, fullDate, money, yearAndDay } from "../format.js";
import { FilterPanel } from "./transaction-filters.js";
import { ActionsMenu } from "./actions-menu.js";
import { amazonImport } from "../amazon-import.js";
import { waiting } from "../spinner.js";
import { offerApply, previewText } from "../rules.js";
import { ruleDialog } from "../rule-dialog.js";

/** How many of the newest load first, so that the page opens at once (a screen has about 30);
    the rest follow. */
const FIRST = 100;
/** More than anyone has: the server answers its newest 500 when it is given no limit. */
const ALL = 1_000_000_000;

const SOURCES = {
  rule: "Set by a rule",
  jev: "Set by the decision model",
  manual: "Chosen by hand",
  inherited: "Kept from the pending transaction",
};

/** The "Transaction Category From" column: who chose a category. */
const SOURCE_NAMES = { rule: "Rule", jev: "Decision model", manual: "By hand", inherited: "Inherited" };

const EMPTY_FILTERS = {
  text: "", category_id: null, txn_category_id: null, account_id: null, linked: null, since: null, until: null, review_only: false,
  only_ids: null, only_label: null,
};

/** The category picker's last line: not a category, but the way to change them. */
const MANAGE = "manage";

const idOf = (row) => row.transaction.transaction_id;

/** A transaction id as a path segment. Amazon ids hold colons, which paths allow. */
const segment = (id) => encodeURIComponent(id).replace(/%3A/gi, ":");
const describe = (t) => t.merchant_name || t.name;

/** The bank's own text, when it says more than the merchant's name. */
const subline = (t) => (t.merchant_name && t.name.toLowerCase() !== t.merchant_name.toLowerCase() ? t.name : "");

/** A transaction in a title: "Amazon: Book", "Nopa". */
const titleOf = (t) => (subline(t) ? `${t.merchant_name}: ${t.name}` : describe(t));

const purchases = (n) => `${n} ${n === 1 ? "purchase" : "purchases"}`;
const transactions = (n) => `${n} ${n === 1 ? "transaction" : "transactions"}`;

/** Whether a row is linked with others: a charge and its purchases, or a refund and its purchase. */
const isLinked = (r) => Boolean(r && (r.linked_to || r.covers > 0 || r.refund_of || r.refunds?.length));

/** The groups of a refund's possible purchases, as the server ranks them. */
const LIKENESS = {
  same_order: "Same order",
  same_merchant_and_amount: "Same merchant and amount",
  same_merchant: "Same merchant",
  same_amount: "Same amount",
  other: "Other purchases",
};

/** Whether a row can be linked to the purchase it refunds. */
const canRefund = (r) => Boolean(r && !r.covers && !r.transaction.pending && amountOf(r.transaction.amount) > 0);

const NONE = html`<span class="muted">—</span>`;

/**
 * A name in a category column: whole, wrapped only when the window is narrow. With
 * `rowTip`, its tip also shows while its row has the keyboard focus (tooltip.js).
 */
const named = (name, tip = name, kind = "", rowTip = false) =>
  html`<span class="category-name ${kind}" title="${tip}" ${rowTip ? "data-row-tip" : ""}>${name}</span>`;

/** Plaid's detailed code for a transaction, else its primary one, else none. */
const plaidOf = (t) => t.pfc_detailed || t.pfc_primary || null;

/** A Plaid code, which may wrap after an underscore. */
const plaidNamed = (code) => named(html`${code.split("_").map((part, i) => (i ? html`_<wbr>${part}` : part))}`, code, "plaid-code");

/** An amount in red when money leaves the account, in green when it comes in. */
function amountCell(value) {
  const n = amountOf(value);
  const tone = n > 0 ? " inflow" : n < 0 ? " outflow" : "";
  return html`<span class="amount${tone}">${n > 0 ? "+" : ""}${money(value)}</span>`;
}

/**
 * The names a charge's purchases have, a line for each, so that the lines of one column go
 * with those of the next. `nameOf` gives a purchase's name, or null for none (`none` says
 * what to show then).
 */
function stacked(rows, nameOf, more, none) {
  return html`<div class="stacked">${rows.map((r) => html`<div title="${nameOf(r) ?? ""}">${nameOf(r) ?? none}</div>`)}${
    more ? html`<div class="muted small">and ${more} more</div>` : ""}</div>`;
}

const NEEDS_CATEGORY = html`<span class="needs-category" title="Needs a category">${raw(icon("circle-alert"))}<span>Needs a category</span></span>`;

export default {
  id: "transactions",
  title: "Transactions",
  icon: "receipt-text",
  needsServer: true,

  filters: { ...EMPTY_FILTERS },
  /** The ids of the rows shown in full: kept through sorts, refreshes, and visits. */
  expanded: new Set(),

  commands: {
    "transactions.search": (v) => $("#search", v.root)?.focus(),
    "transactions.filter.open": (v) => v.panel.open(),
    "transactions.filter.category": (v) => v.panel.open("filter-category"),
    "transactions.filter.transaction-category": (v) => v.panel.open("filter-txn-category"),
    "transactions.filter.account": (v) => v.panel.open("filter-account"),
    "transactions.filter.dates": (v) => v.panel.open("filter-since"),
    "transactions.filter.review": (v) => v.setFilters({ review_only: !v.filters.review_only }),
    "transactions.filter.clear": (v) => v.clearFilters(),
    "transactions.categorize": (v) => v.categorize(),
    "transactions.bulk-category": (v) => v.bulkCategorize(),
    "transactions.bulk-recategorize": (v) => v.bulkRecategorize(),
    "transactions.make-rule": (v) => v.makeRule(),
    "transactions.link": (v) => v.onOneRow((row) => v.link(row)),
    "transactions.link-refund": (v) => v.onOneRow((row) => v.linkRefund(row)),
    "transactions.unlink": (v) => v.onOneRow((row) => v.unlink(row)),
    "transactions.show-linked": (v) => v.onOneRow((row) => v.showLinked(row)),
    "transactions.sort.reverse": (v) => v.table.reverse(),
    "transactions.columns": (v) => v.table.pickColumns(),
    "transactions.import": (v) => v.importAmazon(),
  },

  /** With several rows checked, the commands for one row stay, to say to check one. */
  can(id) {
    const row = this.target();
    const several = this.several();
    switch (id) {
      case "transactions.categorize":
        return several || Boolean(row);
      case "transactions.sort.reverse":
        return Boolean(this.table?.selected());
      case "transactions.link":
        return several || Boolean(row?.is_detail);
      case "transactions.link-refund":
        return several || canRefund(row);
      case "transactions.bulk-category":
      case "transactions.bulk-recategorize":
        return Boolean(this.table?.checked.size);
      case "transactions.make-rule":
        return Boolean(this.ruleSource());
      case "transactions.unlink":
      case "transactions.show-linked":
        return several || isLinked(row);
      default:
        return Boolean(this.rows);
    }
  },

  several() {
    return (this.table?.checked.size ?? 0) > 1;
  },

  /** The one row a command acts on: the checked one, else the highlighted one; none with
      several checked. */
  target() {
    if (this.several()) return null;
    return this.table?.checkedRows()[0] ?? this.table?.selected() ?? null;
  },

  /** Runs `run` on the target row, or says to check only one. */
  onOneRow(run) {
    if (this.several()) {
      toast("info", "Check one transaction");
      return;
    }
    const row = this.target();
    if (row) return run(row);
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
    this.panel = null;
    this.actions = null;
    this.importMenu = null;
    this.mounted?.abort();
    this.mounted = new AbortController();
    this.whole = null; // the filters whose transactions are all here
    const { signal } = this.mounted;
    tooltips(root, "[data-link]", (pill) => this.linkTip(pill.dataset.link), { signal });
    root.addEventListener("click", (e) => this.tableClick(e), { signal });
    root.addEventListener("scroll", () => this.markStuck(), { signal });
    if (options.filters) this.filters = { ...EMPTY_FILTERS, ...options.filters };
    this.table = new Table({
      label: "Transactions",
      key: idOf,
      reorderable: true,
      storageKey: "transactions.v2", // a new default order, over arrangements saved before it
      stickyHeader: true,
      // A double click means its own row; Enter, like E, the checked ones first.
      activate: (row, { pointed = false } = {}) => this.categorize(pointed ? row : undefined),
      multiSelect: true,
      check: () => this.drawActions(),
      rowLabel: (r) => titleOf(r.transaction),
      rowClass: (r) => [r.covers > 0 ? "superseded" : "", r.transaction.pending ? "pending" : "",
        this.expanded.has(idOf(r)) ? "expanded" : ""].join(" "),
      columns: [
        {
          key: "date", label: "Date", className: "date-cell", sort: (r) => r.transaction.date,
          cell: (r) => {
            const [year, monthDay] = yearAndDay(r.transaction.date);
            return html`<span class="date-year">${year}</span><span>${monthDay}</span>`;
          },
        },
        {
          key: "account", label: "Account", sort: (r) => r.account_name, className: "name-cell",
          cell: (r) => html`<span class="muted" title="${r.account_name}">${r.account_name}</span>`,
        },
        {
          // Purchases first, then charges by how many purchases they cover.
          key: "link", label: "Link", className: "link-cell", sort: (r) => (r.covers > 0 ? 1 + r.covers : isLinked(r) ? 1 : null),
          cell: (r) => this.linkCell(r),
        },
        {
          key: "description", label: "Description", sort: (r) => describe(r.transaction).toLowerCase(), className: "wide-cell txn-cell",
          cell: (r) => this.descriptionCell(r),
        },
        {
          key: "amount", label: "Amount", align: "end", sort: (r) => amountOf(r.transaction.amount),
          cell: (r) => amountCell(r.transaction.amount),
        },
        {
          key: "plaid", label: "Plaid Category", className: "category-cell", hiddenByDefault: true,
          sort: (r) => plaidOf(r.transaction),
          cell: (r) => (plaidOf(r.transaction) ? plaidNamed(plaidOf(r.transaction)) : ""),
        },
        {
          key: "category", label: "Transaction Category", className: "category-cell",
          sort: (r) => (r.covered?.length ? r.covered[0].category?.name : r.category?.name) ?? null,
          cell: (r) => this.categoryCell(r),
        },
        {
          key: "source", label: "Transaction Category From", className: "source-cell", hiddenByDefault: true,
          sort: (r) => SOURCE_NAMES[r.covered?.length ? r.covered[0].source : r.category && r.source] ?? null,
          cell: (r) => this.sourceCell(r),
        },
        {
          key: "budget_category", label: "Budget Category", className: "category-cell",
          sort: (r) => (r.covered?.length ? r.covered[0].budget_category?.name : r.budget_category?.name) ?? null,
          cell: (r) => (r.covered?.length
            ? stacked(r.covered, (c) => c.budget_category?.name ?? null, r.covered_more, NONE)
            : r.budget_category ? named(r.budget_category.name) : NONE),
        },
      ],
    });
    return this.refresh();
  },

  unmount() {
    this.panel?.close(false);
    this.actions?.close(false);
    this.importMenu?.close(false);
    this.mounted.abort();
    this.sized?.disconnect();
  },

  descriptionCell(r) {
    const t = r.transaction;
    const sub = subline(t);
    const open = this.expanded.has(idOf(r));
    return html`<div class="txn-line"><div class="txn-text">
        <div class="txn-desc"><span class="strong" title="${describe(t)}">${describe(t)}</span>${
          t.pending ? html`<span class="badge" data-variant="outline">pending</span>` : ""}</div>
        ${sub ? html`<div class="muted small txn-sub" title="${sub}">${sub}</div>` : ""}</div>
      <button type="button" class="btn row-expand" data-variant="ghost" data-size="icon-xs" data-expand data-row-stop tabindex="-1"
        aria-expanded="${String(open)}" aria-label="Show ${describe(t)} in full">${raw(icon("chevron-right"))}</button></div>`;
  },

  /** A pill for a link; its tooltip (linkTip) says what is at the other end. */
  linkCell(r) {
    const [kind, glyph, text] = r.covers > 0 ? ["covers", "receipt-text", `Covers ${r.covers}`]
      : r.refunds?.length ? ["refund", "undo-2", "Refunded"]
      : r.refund_of ? ["refund", "undo-2", "Refund"]
      : r.linked_to ? ["detail", "link", "Linked"] : [];
    if (!kind) return "";
    const label = r.covers > 0 ? `Covers ${purchases(r.covers)}`
      : r.refunds?.length ? "Refunded"
      : r.refund_of ? "Linked to the purchase it refunds" : "Linked to the charge that paid for it";
    return html`<button type="button" class="link-pill" data-kind="${kind}" data-link="${idOf(r)}" data-row-stop tabindex="-1"
      aria-label="${label}; show them together">${raw(icon(glyph))}<span class="link-word">${text}</span>${
      r.covers > 0 ? html`<span class="link-count">${r.covers}</span>` : ""}</button>`;
  },

  linkTip(id) {
    const r = this.rows?.find((row) => idOf(row) === id);
    if (!r) return null;
    if (r.covers > 0) {
      if (!r.covered?.length) return null;
      return html`<h3>Covers ${purchases(r.covers)}</h3>
        ${resultTable({
          caption: "The purchases this charge paid for",
          columns: [
            { label: "Purchase", className: "tip-name", cell: titleOf },
            { label: "Amount", num: true, cell: (c) => money(c.amount) },
            { label: "Category", cell: (c) => c.category?.name ?? "Needs a category" },
          ],
          rows: r.covered,
        })}
        ${r.covered_more ? html`<p class="muted small">and ${r.covered_more} more</p>` : ""}`;
    }
    const ends = [
      ...(r.refunds ?? []).map((t) => ["Refunded by", t]),
      ...(r.refund_of ? [["Refund of", r.refund_of]] : []),
      ...(r.linked ? [["Paid for by", r.linked]] : []),
    ];
    if (!ends.length) return null;
    return html`${ends.map(([title, t]) => html`<h3>${title}</h3>
      <p class="tip-charge"><strong>${titleOf(t)}</strong><span class="amount">${money(t.amount)}</span></p>
      <p class="muted small">${fullDate(t.date)} · ${t.account_name}</p>`)}`;
  },

  categoryCell(r) {
    if (r.covered?.length) return stacked(r.covered, (c) => c.category?.name ?? null, r.covered_more, NEEDS_CATEGORY);
    if (!r.category) return NEEDS_CATEGORY;
    return named(r.category.name, [r.category.name, SOURCES[r.source]].filter(Boolean).join(" · "), "", true);
  },

  /** Who chose the row's category; a charge with purchases has a line for each. */
  sourceCell(r) {
    const of = (source) => SOURCE_NAMES[source] ?? NONE;
    if (!r.covered?.length) return r.category ? of(r.source) : NONE;
    return html`<div class="stacked">${r.covered.map((c) => html`<div title="${titleOf(c)}">${of(c.source)}</div>`)}${
      r.covered_more ? html`<div class="muted small">and ${r.covered_more} more</div>` : ""}</div>`;
  },

  async refresh() {
    const f = this.filters;
    const { signal } = this.mounted;
    const query = new URLSearchParams();
    if (f.text.trim()) query.set("text", f.text.trim());
    if (f.category_id !== null) query.set("category_id", f.category_id);
    if (f.txn_category_id !== null) query.set("txn_category_id", f.txn_category_id);
    if (f.linked !== null) query.set("linked", f.linked);
    if (f.account_id) query.set("account_id", f.account_id);
    if (f.since) query.set("since", f.since);
    if (f.until) query.set("until", f.until);
    if (f.review_only) query.set("review_only", "true");
    if (f.only_ids) query.set("only_ids", f.only_ids.join(","));
    const get = (limit) => api("GET", `/transactions?${query}${query.size ? "&" : ""}limit=${limit}`);
    // Once all are here, a refresh brings all: the list never gets shorter in between.
    const first = this.whole === f ? ALL : FIRST;
    const load = this.loading = Symbol("load");
    const [rows, categories, txnCategories, accounts] = await Promise.all([
      get(first),
      api("GET", "/categories"),
      api("GET", "/transaction-categories"),
      api("GET", "/accounts"),
    ]);
    // The filters changed, or another view was opened, while this was loading.
    if (f !== this.filters || signal.aborted || load !== this.loading) return;
    this.whole = first === ALL || rows.length < FIRST ? f : null;
    this.rows = rows;
    this.categories = categories;
    this.txnCategories = txnCategories;
    this.accounts = accounts;
    this.table.setRows(rows);
    this.draw();
    if (this.whole === f) return;
    announce("Loading older transactions");
    this.loadRest(() => get(ALL), f, load, signal);
  },

  /** The older transactions, after the first are on screen: these stay where they are. */
  async loadRest(get, f, load, signal) {
    let rows = null;
    let failure = null;
    try {
      rows = await get();
    } catch (e) {
      failure = messageOf(e);
    }
    if (f !== this.filters || signal.aborted || load !== this.loading) return;
    if (failure) {
      const end = $("#more", this.root);
      render(end, html`<span class="negative">The older transactions did not load: ${failure}</span>
        <button type="button" class="btn" data-variant="link" data-size="sm" data-focus="retry-older">Try again</button>`);
      $("button", end).addEventListener("click", () => {
        render(end, waiting("Loading older transactions…"));
        announce("Loading older transactions");
        this.loadRest(get, f, load, signal);
      });
      return;
    }
    this.whole = f;
    this.rows = rows;
    this.table.setRows(rows);
    this.draw();
  },

  /** Changes some filters and reloads; the search keeps its focus. Clears the checks. */
  async setFilters(changes) {
    this.filters = { ...this.filters, ...changes };
    this.table.clearChecked();
    try {
      await this.refresh();
      this.root.scrollTop = 0; // other rows: start with the first
    } catch (e) {
      toast("error", "The transactions did not load", messageOf(e));
    }
  },

  clearFilters() {
    const search = $("#search", this.root);
    if (search) search.value = "";
    return this.setFilters({ ...EMPTY_FILTERS });
  },

  /** The active filters as removable chips. */
  chips() {
    const f = this.filters;
    const chips = [];
    const name = (list, id, key = "id") => list?.find((x) => x[key] === id)?.name ?? id;
    if (f.only_ids) chips.push(["only_ids", "link", f.only_label ?? "Linked transactions"]);
    if (f.review_only) chips.push(["review_only", "circle-alert", "Needs a category"]);
    if (f.category_id !== null) chips.push(["category_id", "wallet", `Budget category: ${name(this.categories, f.category_id)}`]);
    if (f.txn_category_id !== null) {
      chips.push(["txn_category_id", "tag", `Transaction category: ${name(this.txnCategories, f.txn_category_id)}`]);
    }
    if (f.linked !== null) chips.push(["linked", f.linked ? "link" : "unlink", f.linked ? "Linked" : "Not linked"]);
    if (f.account_id) chips.push(["account_id", "credit-card", `Account: ${name(this.accounts, f.account_id, "account_id")}`]);
    if (f.since || f.until) {
      const text = f.since && f.until
        ? (f.since === f.until ? fullDate(f.since) : `${fullDate(f.since)} – ${fullDate(f.until)}`)
        : f.since ? `From ${fullDate(f.since)}` : `Until ${fullDate(f.until)}`;
      chips.push(["dates", "calendar", text]);
    }
    return chips;
  },

  /** The parts that stay while the rows change: the bar with the search and the filters. */
  drawShell() {
    const hint = (id) => this.app.keyHint(id);
    render(this.root, html`<div class="page transactions-page">
      <div class="sticky-bar">
        <div class="toolbar" role="toolbar" aria-label="Search and filter">
          <div class="search">
            ${raw(icon("search"))}
            <input class="input" type="search" id="search" placeholder="Search merchant, description, or category"
              aria-label="Search${hint("transactions.search")}" value="${this.filters.text}" autocomplete="off" spellcheck="false">
          </div>
          <div class="filter-anchor">
            <button type="button" class="btn" data-variant="outline" id="filter" aria-haspopup="dialog" aria-expanded="false"
              aria-controls="filter-panel" title="Filter${hint("transactions.filter.open")}">${raw(icon("funnel"))} Filter
              <span class="badge filter-count" id="filter-count" hidden></span></button>
            <div class="filter-panel" id="filter-panel" role="dialog" aria-label="Filters" hidden></div>
          </div>
          <button type="button" class="btn" data-variant="outline" id="columns"
            title="Show, hide, and reorder columns${hint("transactions.columns")}">${raw(icon("columns-3"))} Columns</button>
          <div class="actions-anchor">
            <button type="button" class="btn" data-variant="outline" id="actions" aria-haspopup="menu" aria-expanded="false"
              aria-controls="actions-menu">${raw(icon("ellipsis"))} Actions
              <span class="actions-count"><span class="badge filter-count" id="actions-count"></span></span></button>
            <div class="actions-menu" id="actions-menu" role="menu" aria-label="Actions" hidden></div>
          </div>
          <div class="actions-anchor">
            <button type="button" class="btn" data-variant="outline" id="import" aria-haspopup="menu" aria-expanded="false"
              aria-controls="import-menu">${raw(icon("import"))} Import</button>
            <div class="actions-menu" id="import-menu" role="menu" aria-label="Import" hidden></div>
          </div>
        </div>
        <div class="chips" id="chips" aria-label="Active filters" hidden></div>
      </div>
      <div id="txn-results"></div>
    </div>`);

    this.panel = new FilterPanel({
      panel: $("#filter-panel", this.root),
      button: $("#filter", this.root),
      filters: () => this.filters,
      set: (changes) => this.setFilters(changes),
      clear: () => this.clearFilters(),
      lists: () => ({ categories: this.categories, txnCategories: this.txnCategories, accounts: this.accounts }),
      restore: () => this.table.focus(),
    });

    $("#columns", this.root).addEventListener("click", () => this.table.pickColumns());
    this.actions = new ActionsMenu({
      menu: $("#actions-menu", this.root),
      button: $("#actions", this.root),
      items: () => this.actionItems(),
      checked: () => this.table.checked.size > 0,
      restore: () => this.table.focus(),
    });
    this.importMenu = new ActionsMenu({
      menu: $("#import-menu", this.root),
      button: $("#import", this.root),
      items: () => [{
        id: "transactions.import", icon: "package", label: "Amazon orders",
        key: this.app.bindings.commands.find((c) => c.id === "transactions.import")?.keys[0],
        run: () => this.app.run("transactions.import"),
      }],
      checked: () => this.table.checked.size > 0,
      restore: () => this.table.focus(),
    });
    const search = $("#search", this.root);
    let timer = null;
    search.addEventListener("input", () => {
      clearTimeout(timer);
      timer = setTimeout(() => this.setFilters({ text: search.value }), 200);
    });
    search.addEventListener("keydown", (e) => {
      if (e.key === "Enter" || e.key === "Escape" || e.key === "ArrowDown") {
        e.preventDefault();
        if (e.key === "Escape" && search.value) {
          clearTimeout(timer);
          search.value = "";
          this.setFilters({ text: "" });
        }
        this.table.focus();
      }
    });

    // The headings stick beneath the bar, whose height follows its chips. The bar is as
    // wide as the view even when the table is wider and scrolls sideways.
    const bar = $(".sticky-bar", this.root);
    const page = $(".transactions-page", this.root);
    this.sized?.disconnect();
    let top = null;
    // --view-width goes on the bar alone, and --table-top is set only when it changes: each
    // restyles all that inherits it, and as the sidebar slides this runs at every frame.
    const size = () => {
      const { paddingLeft, paddingRight } = getComputedStyle(this.root);
      bar.style.setProperty("--view-width", `${this.root.clientWidth - parseFloat(paddingLeft) - parseFloat(paddingRight)}px`);
      if (top === bar.offsetHeight) return;
      top = bar.offsetHeight;
      page.style.setProperty("--table-top", `${top}px`);
    };
    size(); // now, before there are rows to restyle
    this.sized = new ResizeObserver(size);
    this.sized.observe(bar);
    this.sized.observe(this.root);
    this.markStuck();
  },

  /** The Amazon import dialog; the list behind it reloads once an import is in. */
  async importAmazon() {
    await amazonImport({
      imported: () => this.refresh().catch((e) => toast("error", "The transactions did not load", messageOf(e))),
    });
  },

  /** The number of rows checked, on Actions, and what its menu holds, after either changes. */
  drawActions() {
    const count = $("#actions-count", this.root);
    if (!count) return;
    const n = this.table.checked.size;
    // Hidden, not removed, in a slot of fixed width: checking moves nothing.
    count.style.visibility = n ? "visible" : "hidden";
    count.textContent = n || "";
    this.actions.sync();
  },

  /** What the Actions menu holds: what can be done with the checked rows, and Re-categorize. */
  actionItems() {
    const item = (id, glyph, label, separate = false) => ({
      id, icon: glyph, label, separate, key: this.app.bindings.commands.find((c) => c.id === id)?.keys[0],
      run: () => this.app.run(id),
    });
    const rows = this.table.checkedRows();
    if (!rows.length) return [item("classify.reclassify", "refresh-cw", "Re-categorize…")];
    const one = rows.length === 1 ? rows[0] : null;
    return [
      item("transactions.bulk-category", "tag", "Set category…"),
      this.ruleSource() && item("transactions.make-rule", "list-checks", "Create rule…"),
      one?.is_detail && item("transactions.link", "link", "Link to charge…"),
      canRefund(one) && item("transactions.link-refund", "undo-2", "Link to refunded purchase…"),
      isLinked(one) && item("transactions.unlink", "unlink", one.covers > 0 ? "Unlink its purchases" : "Unlink"),
      isLinked(one) && item("transactions.show-linked", "receipt-text", "Show linked"),
      item("transactions.bulk-recategorize", "refresh-cw", "Re-categorize…", true),
      {
        id: "clear", icon: "x", label: "Clear selection", key: "Escape",
        run: () => {
          this.table.clearChecked();
          this.table.focus();
        },
      },
    ].filter(Boolean);
  },

  /** A shadow under the bar and the headings once rows pass beneath them. */
  markStuck() {
    const page = $(".transactions-page", this.root);
    page?.toggleAttribute("data-stuck", this.root.scrollTop > 12);
  },

  draw() {
    hideTooltip();
    if (!$("#txn-results", this.root)) this.drawShell();
    const root = this.root;
    const f = this.filters;
    const chips = this.chips();
    const filtered = chips.length || f.text.trim();
    const count = this.rows.length;

    const badge = $("#filter-count", root);
    badge.hidden = !chips.length;
    badge.textContent = chips.length;
    const row = $("#chips", root);
    row.hidden = !chips.length;
    render(row, html`${chips.map(([key, glyph, text]) => html`<span class="chip">${raw(icon(glyph))}${text}
        <button type="button" class="chip-remove" data-clear="${key}" data-focus="clear:${key}" aria-label="Remove the filter ${text}">${raw(icon("x"))}</button></span>`)}
      <button type="button" class="btn" data-variant="link" data-size="sm" id="clear" title="Clear the filters${this.app.keyHint("transactions.filter.clear")}">Clear all</button>`);
    this.panel.sync();

    const results = $("#txn-results", root);
    if (count) {
      // Kept while there are rows, so a redraw doesn't lose the scroll position.
      if (!$("#txn-table", results)) {
        render(results, html`<section class="card table-card"><div id="txn-table"></div></section>
          <p class="muted small table-end" id="more"></p>`);
      }
      this.table.draw($("#txn-table", results));
      render($("#more", results), this.whole === f
        ? html`${count.toLocaleString()} ${count === 1 ? "transaction" : "transactions"}`
        : waiting("Loading older transactions…"));
    } else {
      const done = f.review_only && chips.length === 1 && !f.text.trim();
      this.table.root = null;
      render(results, html`<div class="empty-state">
        ${raw(icon(done ? "circle-check" : "receipt-text"))}
        <h2>${done ? "Everything has a category" : filtered ? "No transaction matches" : "No transactions yet"}</h2>
        ${filtered ? html`<button type="button" class="btn" data-variant="outline" id="clear-empty">Clear the filters</button>` : ""}
      </div>`);
    }
    this.sayMatches(f);
    this.wire();
    // What can be done with a checked row follows what it is now.
    this.drawActions();
  },

  /** Says how many match, once for new filters, when all of their rows are here. */
  sayMatches(f) {
    if (this.whole !== f || this.counted === f) return;
    const count = this.rows.length;
    // The first load is the page opening, not an answer to anything.
    if (this.counted) {
      announce(count ? `${count.toLocaleString()} ${count === 1 ? "transaction" : "transactions"}` : "No transaction matches");
    }
    this.counted = f;
  },

  /** The controls drawn again with the rows. */
  wire() {
    const root = this.root;
    for (const id of ["#clear", "#clear-empty"]) {
      $(id, root)?.addEventListener("click", () => this.clearFilters());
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
  },

  /** Clicks in the table, which redraws itself (a sort, a moved column). */
  tableClick(event) {
    const button = event.target.closest("[data-link], [data-expand]");
    if (!button) return;
    if ("expand" in button.dataset) {
      this.toggleRow(button);
      return;
    }
    const id = button.dataset.link;
    this.table.selectKey(id);
    const row = this.rows.find((r) => idOf(r) === id);
    if (row) this.showLinked(row);
  },

  /** Shows a row's cut text in full, or cuts it again. Changed in place, so the button keeps the focus. */
  toggleRow(button) {
    const tr = button.closest("tr[data-key]");
    const id = tr.dataset.key;
    this.table.selectKey(id);
    const open = !this.expanded.has(id);
    if (open) this.expanded.add(id);
    else this.expanded.delete(id);
    tr.classList.toggle("expanded", open);
    button.setAttribute("aria-expanded", String(open));
  },

  /**
   * Asks for a transaction category, grouped by budget category and found by name or
   * description. Null when closed, or when the user went to manage the categories.
   */
  async pickCategory(title, current) {
    const parents = new Map(this.categories.map((c) => [c.id, c.name]));
    const categoryId = await choose({
      title,
      placeholder: "Type a category…",
      items: [...this.txnCategories.map((c) => ({
        value: c.id, label: c.name, group: parents.get(c.budget_category_id) ?? "", keywords: c.description ?? "",
        detail: c.description ?? "",
      })).sort((a, b) => a.group.localeCompare(b.group) || a.label.localeCompare(b.label)),
      { value: MANAGE, label: "Manage categories…" }],
      current,
    });
    if (categoryId === MANAGE) {
      this.app.go("categories");
      return null;
    }
    return categoryId;
  },

  /** Sets the category of `row`; with none named, of the checked rows, else the highlighted
      one. One row's change offers to add a rule too. */
  async categorize(row) {
    if (!row && this.several()) return this.bulkCategorize();
    row ??= this.target();
    if (!row) return;
    const t = row.transaction;
    const categoryId = await this.pickCategory(`Category for ${titleOf(t)} (${money(t.amount)}, ${fullDate(t.date)})`, row.category?.id);
    if (categoryId === null) return;
    let rule = null;
    try {
      const options = await api("GET", `/transactions/${segment(idOf(row))}/rule-options?category_id=${categoryId}`);
      if (options.length > 1) {
        const picked = await choose({
          title: "Also add a rule for transactions like this one?",
          items: options.map((o, i) => ({ value: i, label: o.label })),
        });
        if (picked === null) return; // closed: change nothing
        rule = options[picked].rule;
      }
      const answer = await api("PUT", `/transactions/${segment(idOf(row))}/category`, {
        category_id: categoryId,
        ...(rule ? { rule } : {}),
      });
      const lines = [];
      if (answer.rule) lines.push(`Rule added${answer.also_classified ? `; it categorized ${answer.also_classified} more` : ""}.`);
      const sent = answer.alerts?.subjects?.length ?? 0;
      if (sent) lines.push(`${sent} budget ${sent === 1 ? "alert" : "alerts"} sent.`);
      toast("success", `${titleOf(t)}: ${answer.category.name}`, lines.join("\n"));
      if (this.table.checked.has(idOf(row))) this.table.clearChecked();
      await this.refresh();
      this.table.focus();
    } catch (e) {
      toast("error", "The category was not changed", messageOf(e));
    }
  },

  /**
   * What a rule made now would start from: the checked rows (when they share a
   * merchant or a description) or else the selected row. As `rule-options` suggests,
   * an exact merchant, or the exact description when there is no merchant; the
   * category they share, if any. Null when there is nothing to start from.
   */
  ruleSource() {
    const rows = this.table?.checked.size ? this.table.checkedRows() : [this.table?.selected()].filter(Boolean);
    if (!rows.length) return null;
    const same = (get) => {
      const first = get(rows[0])?.trim();
      return first && rows.every((r) => get(r)?.trim().toLowerCase() === first.toLowerCase()) ? first : null;
    };
    const merchant = same((r) => r.transaction.merchant_name);
    const name = same((r) => r.transaction.name);
    if (!merchant && !name) return null;
    const categoryIds = new Set(rows.map((r) => r.category?.id ?? null));
    return {
      count: rows.length,
      when: { any: [{ all: [{ field: merchant ? "merchant" : "name", op: "exact", value: merchant ?? name }] }] },
      transaction_category_id: categoryIds.size === 1 ? [...categoryIds][0] : null,
    };
  },

  /** Opens the rule dialog filled in from the row(s); after saving, offers to apply it. */
  async makeRule() {
    const source = this.ruleSource();
    if (!source) {
      toast("info", "No rule to suggest", "The selected transactions don't share a merchant or a description.");
      return;
    }
    const { count, ...prefill } = source;
    // Archived ones too, to name what a matched transaction is in now.
    let txnCategories;
    try {
      txnCategories = await api("GET", "/transaction-categories?include_archived=true");
    } catch (e) {
      toast("error", "The rule dialog did not open", messageOf(e));
      return;
    }
    const done = await ruleDialog({ prefill, categories: this.categories, txnCategories });
    if (!done) {
      this.table.focus();
      return;
    }
    toast("success", `Rule ${done.rule.id} added`, previewText(done.preview ?? { matches: 0 }));
    const moved = await offerApply(done.rule, done.preview, this.txnCategories);
    if (moved) {
      this.table.clearChecked();
      await this.refresh();
    }
    this.table.focus();
  },

  /** Rules and the decision model again, over the checked rows only. */
  async bulkRecategorize() {
    await recategorize({ ids: this.table.checkedRows().map((r) => r.transaction.transaction_id) });
  },

  /** Sets one category on every checked row, after a confirm, with Undo in the toast. */
  async bulkCategorize() {
    const rows = this.table.checkedRows();
    if (rows.length === 1) return this.categorize(rows[0]);
    if (!rows.length) return;
    const shared = new Set(rows.map((r) => r.category?.id ?? null));
    const categoryId = await this.pickCategory(
      `Category for ${transactions(rows.length)}`,
      shared.size === 1 ? [...shared][0] ?? undefined : undefined,
    );
    if (categoryId === null) {
      this.table.focus();
      return;
    }
    const target = this.txnCategories.find((c) => c.id === categoryId);
    const counts = new Map();
    for (const r of rows) {
      const name = r.category?.name ?? "Needs a category";
      counts.set(name, (counts.get(name) ?? 0) + 1);
    }
    const answer = await form({
      title: `Change ${transactions(rows.length)} to ${target?.name ?? "this category"}?`,
      fields: html`${alertBox("warning", "Rules and the decision model won't change these transactions afterwards.", { title: "Warning" })}
        ${compactTable({
          caption: "Their categories now",
          columns: [
            { label: "Current category", cell: ([name]) => name },
            { label: "Transactions", num: true, cell: ([, n]) => n.toLocaleString() },
          ],
          rows: [...counts].sort((a, b) => b[1] - a[1]),
        })}`,
      submit: `Change ${rows.length}`,
      errorFirst: true,
      save: () => api("PUT", "/transactions/category", { ids: rows.map(idOf), category_id: categoryId }),
    });
    if (!answer) {
      this.table.focus();
      return;
    }
    const changed = answer.changed.length;
    const lines = [];
    if (answer.skipped.length) lines.push(`${transactions(answer.skipped.length)} already had it.`);
    const sent = answer.alerts?.subjects?.length ?? 0;
    if (sent) lines.push(`${sent} budget ${sent === 1 ? "alert" : "alerts"} sent.`);
    const title = `${transactions(changed)}: ${answer.category.name}`;
    toast("success", title, lines.join("\n"), undefined,
      changed ? { label: "Undo", run: () => this.undoBulk(answer.changed) } : undefined);
    this.table.clearChecked();
    await this.refresh();
    this.table.focus();
  },

  /** Puts back what a bulk change replaced, except where it was changed again since. */
  async undoBulk(changes) {
    try {
      const { restored, skipped } = await api("POST", "/transactions/category/undo", { changes });
      toast("success", `Undone for ${transactions(restored)}`,
        skipped.length ? `${transactions(skipped.length)} changed again since, so kept as they are.` : "");
      await this.refresh();
      this.table.focus();
    } catch (e) {
      toast("error", "Not undone", messageOf(e));
    }
  },

  async link(row) {
    if (!row.is_detail) return;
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

  async linkRefund(row) {
    if (!canRefund(row)) return;
    const t = row.transaction;
    try {
      const candidates = await api("GET", `/transactions/${segment(idOf(row))}/refund-candidates`);
      if (!candidates.length) {
        toast("info", "No purchase to link to", "No purchase in the year before it.");
        return;
      }
      const purchase = await choose({
        title: `The purchase refunded by ${titleOf(t)} (${money(t.amount)}, ${fullDate(t.date)})`,
        placeholder: "Type to filter purchases…",
        items: candidates.map((c) => ({
          value: c.transaction.transaction_id,
          label: `${describe(c.transaction)} · ${money(c.transaction.amount)}`,
          detail: `${day(c.transaction.date)} · ${c.account_name}`,
          group: LIKENESS[c.likeness],
        })),
        current: row.refund_of?.transaction_id,
      });
      if (purchase === null) return;
      await api("PUT", `/transactions/${segment(idOf(row))}/refund`, { purchase_id: purchase });
      toast("success", `${titleOf(t)} is linked`, "It now lowers what the purchase added to its budget.");
      await this.refresh();
      this.table.focus();
    } catch (e) {
      toast("error", "Not linked", messageOf(e));
    }
  },

  async unlink(row) {
    if (!isLinked(row)) return;
    try {
      let removed = 0;
      if (row.linked_to || row.covers > 0) {
        removed += (await api("DELETE", `/transactions/${segment(idOf(row))}/link`)).removed;
      }
      if (row.refund_of || row.refunds?.length) {
        removed += (await api("DELETE", `/transactions/${segment(idOf(row))}/refund`)).removed;
      }
      toast("success", `Unlinked ${removed} ${removed === 1 ? "link" : "links"}`,
        "Links made automatically stay undone.");
      await this.refresh();
      this.table.focus();
    } catch (e) {
      toast("error", "Not unlinked", messageOf(e));
    }
  },

  async showLinked(row) {
    if (!isLinked(row)) return;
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
