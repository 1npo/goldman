// Institutions: the Items linked through Plaid in the server's environment, each with its
// accounts and its state at Plaid (GET /link/items, GET /link/status); linking one,
// fixing a login, and removing one. Linking and fixing open the Link window
// (`open_link`, src/ui/link.rs); main.js hears how it went (`link-finished`).

import { api, invoke } from "../tauri.js";
import { $, $$, html, raw, render, messageOf, toast } from "../dom.js";
import { icon } from "../icons.js";
import { Table } from "../table.js";
import { form } from "../form.js";
import { alertBox } from "../alert.js";
import { fullDate } from "../format.js";
import { resultTable } from "../results.js";

// Plaid's Item error codes (and the lookup's own) by what the user can do about them.
const NEEDS_LOGIN = new Set(["ITEM_LOGIN_REQUIRED", "INVALID_CREDENTIALS", "INSUFFICIENT_CREDENTIALS",
  "INVALID_MFA", "INVALID_UPDATED_USERNAME", "ITEM_LOCKED", "USER_SETUP_REQUIRED",
  "USER_INPUT_TIMEOUT", "ACCESS_NOT_GRANTED", "PENDING_EXPIRATION"]);
const TRY_LATER = new Set(["INSTITUTION_DOWN", "INSTITUTION_NOT_RESPONDING",
  "INSTITUTION_NOT_AVAILABLE", "PRODUCT_NOT_READY", "RATE_LIMIT_EXCEEDED",
  "INTERNAL_SERVER_ERROR", "PLANNED_MAINTENANCE"]);

/**
 * [rank, badge variant, label, hint] for a status from /link/status: undefined is
 * still checking, null is that Plaid could not be asked.
 */
function describe(status) {
  if (status === undefined) return [0, "outline", "Checking…", ""];
  if (status === null) return [0, "outline", "Unknown", "Plaid could not be asked about this institution; see the message."];
  if (status === "ok") return [1, "outline", "Connected", ""];
  if (NEEDS_LOGIN.has(status)) return [4, "destructive", "Needs your login", "The institution wants you to sign in again: Fix login."];
  if (TRY_LATER.has(status)) return [2, "secondary", "Institution unavailable", "The institution or Plaid is not answering; goldman keeps trying."];
  if (status === "ITEM_NOT_FOUND" || status === "INVALID_ACCESS_TOKEN") {
    return [3, "destructive", "Not at Plaid", "Plaid no longer knows this link: remove it and link the institution again."];
  }
  return [3, "destructive", "Problem", `Plaid reported ${status ?? "an unknown error"}. Try Fix login; if that fails, remove it and link again.`];
}

const nameOf = (item) => item.institution_name || "Unknown institution";

/** The accounts of an Item as a small table. */
function accountsTable(item) {
  return resultTable({
    caption: `Accounts at ${nameOf(item)}`,
    className: "account-table",
    header: false,
    columns: [
      { label: "Account", cell: (a) => html`<span title="${[a.name || a.official_name || a.account_id, a.subtype || a.type].filter(Boolean).join(" · ")}">${a.name || a.official_name || a.account_id}</span>` },
      { label: "Type", cell: (a) => html`<span class="muted">${a.subtype || a.type || ""}</span>` },
      { label: "Mask", cell: (a) => (a.mask ? html`<span class="muted mono">··${a.mask}</span>` : "") },
    ],
    rows: item.accounts,
  });
}

export default {
  id: "institutions",
  title: "Institutions",
  icon: "link",
  needsServer: true,
  /** Item id → status, from /link/status. */
  statuses: new Map(),
  /** The ids of the Items whose names are shown in full. */
  expanded: new Set(),

  commands: {
    "institutions.link": (v) => v.link(null),
    "institutions.fix": (v) => v.link(v.table.selected()),
    "institutions.remove": (v) => v.remove(v.table.selected()),
    "institutions.sort.reverse": (v) => v.table.reverse(),
  },

  can(id) {
    return id === "institutions.link" || Boolean(this.table?.selected());
  },

  focus() {
    this.table?.focus();
  },

  mount(root, app) {
    this.root = root;
    this.app = app;
    this.table = new Table({
      label: "Institutions",
      className: "institutions-table",
      key: (i) => i.item_id,
      activate: (i) => this.link(i),
      rowClass: (i) => (this.expanded.has(i.item_id) ? "expanded" : ""),
      drawn: () => this.markCutNames(),
      columns: [
        { key: "institution", label: "Institution", className: "institution-name", sort: nameOf, cell: (i) => this.nameCell(i) },
        {
          key: "accounts", label: "Accounts", className: "accounts-cell", sort: (i) => i.accounts.length,
          cell: (i) => (i.accounts.length ? accountsTable(i) : html`<span class="muted">None recorded</span>`),
        },
        { key: "linked", label: "Linked", sort: (i) => i.linked ?? "", cell: (i) => (i.linked ? html`<span class="nowrap">${fullDate(i.linked)}</span>` : html`<span class="muted">unknown</span>`) },
        {
          key: "status", label: "Status", sort: (i) => describe(this.statuses.get(i.item_id))[0],
          cell: (i) => {
            const [, variant, label, hint] = describe(this.statuses.get(i.item_id));
            return html`<span class="badge" data-variant="${variant}" title="${hint}" data-row-tip>${label}</span>`;
          },
        },
        {
          key: "actions", fixed: true, className: "row-actions",
          label: html`<span class="sr-only">Actions</span>`,
          cell: () => html`<div class="row-buttons">
            <button type="button" class="btn" data-variant="outline" data-size="sm" data-row-action="fix" data-row-stop tabindex="-1" aria-label="Fix login"
              title="Fix login: sign in again${app.keyHint("institutions.fix")}">${raw(icon("refresh-cw"))}<span class="button-word">Fix login</span></button>
            <button type="button" class="btn" data-variant="destructive" data-size="sm" data-row-action="remove" data-row-stop tabindex="-1" aria-label="Remove"
              title="Remove${app.keyHint("institutions.remove")}">${raw(icon("unlink"))}<span class="button-word">Remove</span></button></div>`,
        },
      ],
    });
    return this.refresh();
  },

  unmount() {
    this.sized?.disconnect();
  },

  nameCell(item) {
    const name = nameOf(item);
    return html`<div class="cut-line"><div class="cut-text"><span class="strong" title="${name}">${name}</span></div>
      <button type="button" class="btn row-expand" data-variant="ghost" data-size="icon-xs" data-expand data-row-stop tabindex="-1"
        aria-expanded="${String(this.expanded.has(item.item_id))}" aria-label="Show ${name} in full" hidden>${raw(icon("chevron-right"))}</button></div>`;
  },

  /** A chevron for each name that is cut off, or shown in full by one. */
  markCutNames() {
    const lines = $$(".cut-line", this.root);
    // Measured with every chevron away: one takes room from its name.
    for (const line of lines) $("[data-expand]", line).hidden = true;
    const cut = lines.filter((line) => {
      const name = $(".cut-text > span", line);
      return line.closest("tr").classList.contains("expanded") || name.scrollWidth > name.clientWidth;
    });
    for (const line of cut) $("[data-expand]", line).hidden = false;
  },

  toggleName(button) {
    const tr = button.closest("tr[data-key]");
    const open = !this.expanded.has(tr.dataset.key);
    if (open) this.expanded.add(tr.dataset.key);
    else this.expanded.delete(tr.dataset.key);
    tr.classList.toggle("expanded", open);
    button.setAttribute("aria-expanded", String(open));
    this.markCutNames();
  },

  async refresh() {
    const linked = await api("GET", "/link/items");
    this.environment = linked.environment;
    this.table.setRows(linked.items);
    render(this.root, html`<div class="page">
      <div class="row-between view-head">
        <span class="spacer"></span>
        <button type="button" class="btn" id="link-new" title="Link an account${this.app.keyHint("institutions.link")}">${raw(icon("plus"))} Link an account</button>
      </div>
      ${linked.items.length
        ? html`<section class="card table-card"><div id="institutions"></div></section>`
        : html`<div class="empty-state">
          ${raw(icon("landmark"))}
          <h2>No ${linked.environment} institutions are linked</h2>
          <p>Link an institution first.</p>
        </div>`}
    </div>`);
    $("#link-new", this.root).addEventListener("click", () => this.link(null));
    if (!linked.items.length) return;
    const container = $("#institutions", this.root);
    this.table.onRowAction(container, (action, item) => (action === "fix" ? this.link(item) : this.remove(item)));
    container.addEventListener("click", (e) => {
      const button = e.target.closest("[data-expand]");
      if (button) this.toggleName(button);
    });
    this.table.draw(container);
    // A wider or narrower window cuts other names.
    this.sized?.disconnect();
    this.sized = new ResizeObserver(() => this.markCutNames());
    this.sized.observe(container);
    this.loadStatus(linked.items);
  },

  /** Asks Plaid about each Item (slow: one call each), then redraws the badges. */
  async loadStatus(items) {
    try {
      const { items: states } = await api("GET", "/link/status");
      this.statuses = new Map(states.map((s) => [s.item_id, s.status]));
    } catch (e) {
      this.statuses = new Map(items.map((i) => [i.item_id, null]));
      toast("warning", "Could not ask Plaid about the institutions", messageOf(e));
    }
    if (this.app.view !== this) return;
    this.table.draw();
  },

  /** Opens the Link window: a new link, or fixing `item`'s login. */
  async link(item) {
    await invoke("open_link", { itemId: item?.item_id ?? null });
  },

  async remove(item) {
    if (!item) return;
    const removed = await form({
      title: `Remove ${nameOf(item)}?`,
      fields: alertBox("warning", html`The Link will be deleted in Plaid and <strong>goldman</strong> will stop syncing its data until you re-add the institution. Existing transactions will remain.`, { title: "Warning" }),
      submit: "Remove",
      errorFirst: true,
      danger: true,
      save: () => api("DELETE", `/link/items/${encodeURIComponent(item.item_id)}`),
    });
    if (!removed) return;
    toast("success", `Removed ${nameOf(item)}`);
    await this.refresh();
  },
};
