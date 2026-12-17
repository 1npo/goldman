// A table of rows to sort and walk through: a header click (or the view's sort
// commands) sorts on a column, again to flip it; empty values sort last either way.
// One row is selected: the arrow keys, Home, End, Page Up, and Page Down move it,
// a click selects, and Enter or a double click runs the row's main action.

import { $, $$, html, raw, render } from "./dom.js";
import { icon } from "./icons.js";
import { choose } from "./picker.js";

const PAGE = 10;

export class Table {
  /**
   * columns: [{key, label, cell(row) → markup, sort?(row) → number|string|null,
   * align?: "end", className?}]; key(row) names a row; activate(row) is the main
   * action; select(row) hears the selection move.
   */
  constructor({ label, columns, key, activate = () => {}, select = () => {}, rowClass = () => "" }) {
    this.label = label;
    this.columns = columns;
    this.key = key;
    this.activate = activate;
    this.onSelect = select;
    this.rowClass = rowClass;
    this.rows = [];
    this.order = [];
    this.sort = null; // {key, descending}
    this.selectedKey = null;
    this.root = null;
  }

  /** New rows; the sort and the selected row stay when it is still there. */
  setRows(rows) {
    this.rows = rows;
    this.arrange();
    if (!this.order.some((r) => this.key(r) === this.selectedKey)) {
      this.selectedKey = this.order.length ? this.key(this.order[0]) : null;
    }
  }

  arrange() {
    const column = this.columns.find((c) => c.key === this.sort?.key);
    if (!column?.sort) {
      this.order = [...this.rows];
      return;
    }
    const sign = this.sort.descending ? -1 : 1;
    const empty = (v) => v === null || v === undefined || v === "" || Number.isNaN(v);
    this.order = this.rows
      .map((row, i) => ({ row, i, value: column.sort(row) }))
      .sort((a, b) => {
        const ea = empty(a.value);
        const eb = empty(b.value);
        if (ea || eb) return ea === eb ? a.i - b.i : ea ? 1 : -1;
        const c = typeof a.value === "string"
          ? a.value.localeCompare(b.value, undefined, { sensitivity: "base", numeric: true })
          : a.value - b.value;
        return c ? sign * c : a.i - b.i;
      })
      .map((e) => e.row);
  }

  /** Sorts on column `key` (again to flip it); null for the server's order. */
  sortBy(key) {
    if (key === null) this.sort = null;
    else if (this.sort?.key === key) this.sort = { key, descending: !this.sort.descending };
    else this.sort = { key, descending: false };
    this.arrange();
    this.draw();
  }

  reverse() {
    if (!this.sort) {
      // The server's order is newest first or by name; reversing it needs a key.
      this.order.reverse();
      this.rows = [...this.order];
      this.draw();
      return;
    }
    this.sort = { ...this.sort, descending: !this.sort.descending };
    this.arrange();
    this.draw();
  }

  /** Asks which column to sort on. */
  async pickSort() {
    const items = [
      { value: "", label: "Default order" },
      ...this.columns.filter((c) => c.sort).map((c) => ({
        value: c.key,
        label: c.label,
        detail: this.sort?.key === c.key ? (this.sort.descending ? "descending; again for ascending" : "ascending; again for descending") : "",
      })),
    ];
    const key = await choose({ title: "Sort by", items, current: this.sort?.key ?? "" });
    if (key !== null) this.sortBy(key || null);
  }

  selected() {
    return this.order.find((r) => this.key(r) === this.selectedKey) ?? null;
  }

  /** Draws the table into `root` (the first time, or again after a change). */
  draw(root = this.root) {
    this.root = root;
    if (!root) return;
    const sortIcon = (c) => {
      if (this.sort?.key !== c.key) return "";
      return raw(icon(this.sort.descending ? "arrow-down" : "arrow-up", "sort-icon"));
    };
    const ariaSort = (c) => (this.sort?.key === c.key ? (this.sort.descending ? "descending" : "ascending") : "none");
    render(root, html`<div class="table-container"><table class="table data-table" aria-label="${this.label}">
      <thead><tr>${this.columns.map((c) => html`<th scope="col" class="${c.align === "end" ? "num" : ""} ${c.className ?? ""}"
          ${c.sort ? raw(`aria-sort="${ariaSort(c)}"`) : ""}>
        ${c.sort ? html`<button type="button" class="th-sort" data-sort="${c.key}" tabindex="-1">${c.label}${sortIcon(c)}</button>` : c.label}
      </th>`)}</tr></thead>
      <tbody>${this.order.map((row) => {
        const k = this.key(row);
        const selected = k === this.selectedKey;
        return html`<tr data-key="${k}" tabindex="${selected ? "0" : "-1"}" aria-selected="${String(selected)}" class="${this.rowClass(row)}">
          ${this.columns.map((c) => html`<td class="${c.align === "end" ? "num" : ""} ${c.className ?? ""}">${c.cell(row)}</td>`)}
        </tr>`;
      })}</tbody>
    </table></div>`);
    for (const button of $$("[data-sort]", root)) {
      button.addEventListener("click", () => this.sortBy(button.dataset.sort));
    }
    const body = $("tbody", root);
    body.addEventListener("click", (e) => {
      const tr = e.target.closest("tr[data-key]");
      if (tr && !e.target.closest("button, a, input")) this.selectKey(tr.dataset.key, true);
    });
    body.addEventListener("dblclick", (e) => {
      const tr = e.target.closest("tr[data-key]");
      if (tr && !e.target.closest("button, a, input")) this.activate(this.selected());
    });
    body.addEventListener("keydown", (e) => this.keydown(e));
    // A redraw drops the focus (the old rows are gone): give it back to the table.
    const active = document.activeElement;
    if (!active || active === document.body || !active.isConnected) this.focus();
  }

  keydown(event) {
    if (event.ctrlKey || event.altKey || event.metaKey || event.defaultPrevented) return;
    const at = this.order.findIndex((r) => this.key(r) === this.selectedKey);
    const last = this.order.length - 1;
    const to = {
      ArrowDown: Math.min(at + 1, last),
      ArrowUp: Math.max(at - 1, 0),
      Home: 0,
      End: last,
      PageDown: Math.min(at + PAGE, last),
      PageUp: Math.max(at - PAGE, 0),
    }[event.key];
    if (event.key === "Enter" && at >= 0) {
      event.preventDefault();
      this.activate(this.order[at]);
      return;
    }
    if (to === undefined || last < 0) return;
    event.preventDefault();
    this.selectKey(this.key(this.order[to]), true);
  }

  /** Selects the row named `k`; `focus` also moves the keyboard focus to it. */
  selectKey(k, focus = false) {
    this.selectedKey = k;
    if (!this.root) return;
    for (const tr of $$("tbody tr", this.root)) {
      const on = tr.dataset.key === k;
      tr.setAttribute("aria-selected", String(on));
      tr.tabIndex = on ? 0 : -1;
      if (on && focus) {
        tr.focus({ preventScroll: true });
        tr.scrollIntoView({ block: "nearest" });
      }
    }
    this.onSelect(this.selected());
  }

  /** Puts the keyboard focus on the selected row. */
  focus() {
    const tr = this.root && $(`tbody tr[tabindex="0"]`, this.root);
    tr?.focus({ preventScroll: true });
  }
}
