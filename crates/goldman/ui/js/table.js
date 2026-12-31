// A table of rows to sort and walk through: a header click sorts on a column, again
// to flip it, and a third time to go back to the default order (the server's). One
// heading is a Tab stop, Left and Right walk the others, and Enter clicks, so the
// keyboard sorts the same way. Empty values sort last either way.
// One row is selected: the arrow keys, Home, End, Page Up, and Page Down move it,
// a click selects, and Enter or a double click runs the row's main action. Where a row
// has a chevron for text that is cut off (data-expand), Right shows it in full and Left
// cuts it again.
//
// The table is a grid to a screen reader, which then leaves the arrow keys to the page.
// Each row's name says it whole: every column's heading and what its cell says, the tip
// of the cell marked data-row-tip included (tooltip.js shows that one while the row has
// the keyboard focus).
//
// A `multiSelect` table also checks rows, for an action on many: a checkbox leads each
// row, Space checks the selected row, Ctrl+click checks one more, Shift+click and the
// moving keys with Shift check a range from where the last one started, Ctrl+A checks
// every row, and Escape clears. The checks are separate from the selected row (that is
// where the keys are), and stay through new rows and sorting, for the rows still there.
//
// A long table has in the page only the rows on screen and a few on either side, and swaps
// them as it scrolls (row-window.js): what is on the page costs time whenever anything on it
// changes, wherever that is. All the rows stay loaded, and everything here (sorting, the
// checks, a range, the moving keys) works on `order`, not on the rows in the page.
//
// A `reorderable` table also lets the user arrange its columns: drag a heading, press
// Alt+Left or Alt+Right on one, or use pickColumns(), which also shows and hides them. A
// column marked `hiddenByDefault` is hidden until shown. The arrangement is saved under
// `storageKey` (prefs.js). Dragging uses pointer events, not HTML5 drag and drop, which
// Tauri's own file-drop handler swallows on Windows.

import { $, $$, announce, focusAwaited, fragment, html, raw, render } from "./dom.js";
import { icon } from "./icons.js";
import { checklist } from "./picker.js";
import { getPref, setPref } from "./prefs.js";
import { RowWindow } from "./row-window.js";

/** How far the pointer moves (px) before a press on a heading is a drag. */
const DRAG_START = 5;

/** The elements whose text is read apart from what is around it. */
const BLOCKS = new Set(["DIV", "LI", "P", "TR"]);

/**
 * What a cell says, for its row's name: its text, a control's own label in place of what
 * is in it, a comma between blocks. What is hidden, and a row's chevron, say nothing.
 */
export function spokenText(cell) {
  const parts = [""];
  const add = (text) => { parts[parts.length - 1] += text; };
  const walk = (node) => {
    if (node.nodeType === 3) add(node.textContent);
    if (node.nodeType !== 1 || node.hidden || node.getAttribute("aria-hidden") === "true"
      || node.hasAttribute("data-expand") || node.tagName === "WBR") return;
    if (node.tagName === "INPUT") {
      if (node.getAttribute("type") === "checkbox") add(node.hasAttribute("checked") ? " yes " : " no ");
      return;
    }
    const label = node.getAttribute("aria-label");
    if (label) {
      add(` ${label} `);
      return;
    }
    const apart = () => (BLOCKS.has(node.tagName) ? parts.push("") : add(" "));
    apart();
    for (const child of node.childNodes) walk(child);
    apart();
  };
  walk(cell);
  return parts.map((part) => part.replace(/\s+/g, " ").trim()).filter(Boolean).join(", ");
}

/**
 * A row's name: `cells` is [{label, text, tip?}] in column order. A tip that repeats the
 * text stands for it; another follows it.
 */
export function rowName(cells) {
  return cells.map(({ label, text, tip }) => {
    let value = text === "—" ? "none" : text;
    if (tip && !value.includes(tip)) value = tip.includes(value) ? tip : `${value}. ${tip}`;
    if (!value) return "";
    return value.startsWith(label) ? value : `${label}: ${value}`;
  }).filter(Boolean).join("; ");
}

export class Table {
  /**
   * columns: [{key, label, cell(row) → markup, sort?(row) → number|string|null,
   * align?: "end", className?, hiddenByDefault?: true, fixed?: true}]; key(row) names a row; activate(row) is
   * the main action (with `{pointed: true}` when a double click named the row); controls marked data-row-stop in a cell are tab stops while their
   * row is selected; select(row) hears the selection move. A `fixed` column stays last
   * and can't be moved or hidden. `className` is added to the <table>. `stickyHeader` keeps the headings in view while the
   * page scrolls, beneath `--table-top`. `multiSelect` adds the checks; check(rows) hears
   * them change, and rowLabel(row) names a row for its checkbox. drawn() runs after each
   * draw of the table.
   */
  constructor({
    label, columns, key, activate = () => {}, select = () => {}, rowClass = () => "",
    reorderable = false, storageKey = null, stickyHeader = false, className = "",
    multiSelect = false, check = () => {}, rowLabel = key, drawn = () => {},
  }) {
    this.drawn = drawn;
    this.multiSelect = multiSelect;
    this.onCheck = check;
    this.rowLabel = rowLabel;
    this.checked = new Set(); // keys of the checked rows
    this.anchorKey = null; // where a range starts
    this.className = className;
    this.label = label;
    this.allColumns = columns;
    this.reorderable = reorderable;
    this.storageKey = storageKey;
    this.stickyHeader = stickyHeader;
    this.headingKey = null; // the heading Tab stops at
    const saved = (reorderable && storageKey && getPref(`table.${storageKey}`, null)) || {};
    this.layOut(saved.order, saved.hidden);
    this.key = key;
    this.activate = activate;
    this.onSelect = select;
    this.rowClass = rowClass;
    this.rows = [];
    this.order = [];
    this.sort = null; // {key, descending}
    this.reversed = false; // the default order, backwards
    this.selectedKey = null;
    this.root = null;
    this.window = new RowWindow(this);
  }

  /**
   * Arranges the columns: `order` and `hidden` are keys. Keys that no longer exist are
   * dropped, and columns `order` doesn't name follow the ones it does, those
   * `hiddenByDefault` among them hidden.
   */
  layOut(order, hidden) {
    const movable = this.allColumns.filter((c) => !c.fixed);
    const known = (keys) => (Array.isArray(keys) ? keys : []).filter((k) => movable.some((c) => c.key === k));
    const named = [...new Set(known(order))];
    const unnamed = movable.filter((c) => !named.includes(c.key));
    this.columnOrder = [...named, ...unnamed.map((c) => c.key)];
    this.hidden = new Set([...known(hidden), ...unnamed.filter((c) => c.hiddenByDefault).map((c) => c.key)]);
    if (this.hidden.size >= movable.length) this.hidden.clear();
    this.columns = [
      ...this.columnOrder.filter((k) => !this.hidden.has(k)).map((k) => movable.find((c) => c.key === k)),
      ...this.allColumns.filter((c) => c.fixed),
    ];
  }

  /** Lays the columns out anew, saves that, and redraws. */
  rearrange(order, hidden) {
    this.layOut(order, hidden);
    if (this.storageKey) setPref(`table.${this.storageKey}`, { order: this.columnOrder, hidden: [...this.hidden] });
    this.draw();
  }

  /** The keys of the columns on screen that can move, in order. */
  movable() {
    return this.columns.filter((c) => !c.fixed).map((c) => c.key);
  }

  /** Puts column `key` before column `before` (null: last). */
  moveColumn(key, before) {
    if (key === before) return;
    const order = this.columnOrder.filter((k) => k !== key);
    order.splice(before === null ? order.length : order.indexOf(before), 0, key);
    this.rearrange(order, [...this.hidden]);
    const shown = this.movable();
    if (shown.includes(key)) announce(`${this.labelOf(key)} is now column ${shown.indexOf(key) + 1} of ${shown.length}`);
  }

  /** Moves column `key` one place left (-1) or right (1) among those on screen. */
  shiftColumn(key, by) {
    const shown = this.movable();
    const to = shown.indexOf(key) + by;
    if (to < 0 || to >= shown.length) return;
    this.moveColumn(key, by < 0 ? shown[to] : shown[to + 1] ?? null);
  }

  labelOf(key) {
    return this.allColumns.find((c) => c.key === key).label;
  }

  /**
   * The list of every column, checked while shown: picking one shows or hides it, Shift
   * with an arrow moves it, and the last one shown stays. It stays open until closed.
   */
  async pickColumns() {
    const RESET = "";
    await checklist({
      title: "Columns",
      placeholder: "Type a column…",
      items: () => [
        ...this.columnOrder.map((k) => ({
          value: k, label: this.labelOf(k), checked: !this.hidden.has(k),
          locked: !this.hidden.has(k) && this.movable().length === 1,
        })),
        { value: RESET, label: "Reset to the default columns", separate: true },
      ],
      toggle: (key) => {
        if (key === RESET) this.rearrange([], []);
        else if (this.hidden.has(key)) this.rearrange(this.columnOrder, [...this.hidden].filter((k) => k !== key));
        else if (this.movable().length > 1) this.rearrange(this.columnOrder, [...this.hidden, key]);
      },
      move: (key, past, by) => {
        if (key === RESET || past === RESET) return;
        this.moveColumn(key, by < 0 ? past : this.columnOrder[this.columnOrder.indexOf(past) + 1] ?? null);
      },
    });
    this.focus();
  }

  /** New rows; the sort and the selected row stay when it is still there. */
  setRows(rows) {
    this.rows = rows;
    this.arrange();
    if (!this.order.some((r) => this.key(r) === this.selectedKey)) {
      this.selectedKey = this.order.length ? this.key(this.order[0]) : null;
    }
    const there = new Set(rows.map(this.key));
    const before = this.checked.size;
    for (const k of this.checked) if (!there.has(k)) this.checked.delete(k);
    if (this.checked.size !== before) this.onCheck(this.checkedRows());
  }

  /** The checked rows, in the order shown. */
  checkedRows() {
    return this.order.filter((r) => this.checked.has(this.key(r)));
  }

  /** Checks (or, with `on` false, unchecks) the rows named, and says so. */
  setChecked(keys, on) {
    for (const k of keys) {
      if (on) this.checked.add(k);
      else this.checked.delete(k);
    }
    this.syncChecks();
  }

  toggleChecked(k) {
    this.anchorKey = k;
    this.setChecked([k], !this.checked.has(k));
  }

  /** Checks every row from the anchor (or the selected row) to `k`. */
  checkRange(k) {
    const keys = this.order.map(this.key);
    const from = keys.indexOf(this.anchorKey ?? this.selectedKey);
    const to = keys.indexOf(k);
    if (to < 0) return;
    const [a, b] = from < 0 ? [to, to] : [Math.min(from, to), Math.max(from, to)];
    this.setChecked(keys.slice(a, b + 1), true);
  }

  checkAll() {
    this.setChecked(this.order.map(this.key), true);
    announce(`All ${this.order.length} loaded rows selected`);
  }

  clearChecked() {
    this.anchorKey = null;
    if (this.checked.size) this.setChecked([...this.checked], false);
  }

  /** The checkboxes and the rows as the checks are now; tells the listener. */
  syncChecks() {
    if (this.root) {
      for (const tr of $$("tbody tr[data-key]", this.root)) {
        const on = this.checked.has(tr.dataset.key);
        tr.toggleAttribute("data-checked", on);
        const box = $("[data-check]", tr);
        if (box) box.checked = on;
        this.describe(tr);
      }
      const all = $("[data-check-all]", this.root);
      if (all) {
        const n = this.checked.size;
        all.checked = n > 0 && n === this.order.length;
        all.indeterminate = n > 0 && n < this.order.length;
      }
    }
    const n = this.checked.size;
    announce(n ? `${n} selected` : "None selected");
    this.onCheck(this.checkedRows());
  }

  arrange() {
    const column = this.allColumns.find((c) => c.key === this.sort?.key);
    if (!column?.sort) {
      this.order = this.reversed ? [...this.rows].reverse() : [...this.rows];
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

  /**
   * A click on column `key`'s heading: ascending, then descending, then back to the
   * default order.
   */
  sortBy(key) {
    if (this.sort?.key !== key) this.sortTo(key);
    else if (!this.sort.descending) this.sortTo(key, true);
    else this.sortTo(null);
  }

  /** Sorts on column `key` one way, or goes to the default order with null. */
  sortTo(key, descending = false) {
    this.sort = key === null ? null : { key, descending };
    this.reversed = false;
    this.arrange();
    this.draw();
    const label = this.sort ? `${this.labelOf(key)}, ${descending ? "descending" : "ascending"}` : "the default order";
    announce(`Sorted by ${label}`);
  }

  reverse() {
    if (this.sort) this.sort = { ...this.sort, descending: !this.sort.descending };
    else this.reversed = !this.reversed;
    this.arrange();
    this.draw();
  }

  selected() {
    return this.order.find((r) => this.key(r) === this.selectedKey) ?? null;
  }

  /** The cells of `row`, each with its column's classes. */
  cells(row, content = (c) => c.cell(row)) {
    return this.columns.map((c) => html`<td class="${c.align === "end" ? "num" : ""} ${c.className ?? ""}">${content(c)}</td>`);
  }

  /** Names the row that `element` is in, as it reads now; call it after a cell changes. */
  describe(element) {
    const tr = element.closest("tr[data-key]");
    if (!tr) return;
    const cells = $$(":scope > td:not(.check-cell)", tr);
    const name = rowName(this.columns.flatMap((c, i) => {
      if (c.fixed || !cells[i]) return []; // a fixed column holds the row's buttons
      const marked = $("[data-row-tip]", cells[i]);
      return { label: c.label, text: spokenText(cells[i]), tip: marked?.dataset.tip ?? marked?.title };
    }));
    tr.setAttribute("aria-label", this.checked.has(tr.dataset.key) ? `Checked; ${name}` : name);
  }

  /** The rows from `from` up to, not including, `to`, as elements to put in the page. */
  rowElements(from, to) {
    const rows = fragment(html`${this.order.slice(from, to).map((row, i) => {
      const k = this.key(row);
      const selected = k === this.selectedKey;
      const checked = this.checked.has(k);
      return html`<tr data-key="${k}" tabindex="${selected ? "0" : "-1"}" aria-selected="${String(selected)}" aria-rowindex="${from + i + 2}"
        class="${this.rowClass(row)}" ${checked ? "data-checked" : ""}>
        ${this.multiSelect ? html`<td class="check-cell"><input type="checkbox" class="input" data-check="${k}" tabindex="-1"
          aria-label="Select ${this.rowLabel(row)}" ${checked ? "checked" : ""}></td>` : ""}${this.cells(row)}
      </tr>`;
    })}`);
    for (const e of rows.querySelectorAll('tr[aria-selected="true"] [data-row-stop]')) e.tabIndex = 0;
    for (const tr of rows.querySelectorAll("tr[data-key]")) this.describe(tr);
    return rows;
  }

  /** Draws the table into `root` (the first time, or again after a change). */
  draw(root = this.root) {
    this.root = root;
    if (!root) {
      this.window.stop();
      return;
    }
    this.window.before(root);
    const view = root.closest("#view");
    const at = view?.scrollTop;
    const edge = view?.getBoundingClientRect().top;
    const topOf = (tr) => tr.getBoundingClientRect().top;
    const read = at > 0 && $$("tbody tr[data-key]", root).find((tr) => topOf(tr) >= edge);
    const [readKey, readAt] = read ? [read.dataset.key, topOf(read)] : [];
    const sortIcon = (c) => {
      if (this.sort?.key !== c.key) return "";
      return raw(icon(this.sort.descending ? "arrow-down" : "arrow-up", "sort-icon"));
    };
    const ariaSort = (c) => (this.sort?.key === c.key ? (this.sort.descending ? "descending" : "ascending") : "none");
    const movable = (c) => this.reorderable && !c.fixed;
    const sortable = this.sortable();
    if (!sortable.includes(this.headingKey)) this.headingKey = sortable[0];
    // Whether the focus that the redraw takes away showed, to give it back the same.
    const shown = root.contains(document.activeElement) ? document.activeElement.matches(":focus-visible") : undefined;
    const multi = this.multiSelect;
    const n = this.checked.size;
    render(root, html`<div class="table-container${this.stickyHeader ? " sticky-header" : ""}"><table class="table data-table ${this.className}${multi ? " multi-select" : ""}" role="grid" aria-label="${this.label}" aria-rowcount="${this.order.length + 1}">
      <thead><tr>${multi ? html`<th scope="col" class="check-cell"><input type="checkbox" class="input" data-check-all data-focus="check-all"
          aria-label="Select all ${this.order.length} loaded rows" ${n && n === this.order.length ? "checked" : ""}></th>` : ""}${this.columns.map((c) => html`<th scope="col" class="${c.align === "end" ? "num" : ""} ${c.className ?? ""}"
          ${movable(c) ? raw(`data-column="${c.key}"`) : ""} ${c.sort ? raw(`aria-sort="${ariaSort(c)}"`) : ""}>
        ${c.sort ? html`<button type="button" class="th-sort" data-sort="${c.key}" data-focus="sort:${c.key}"
          tabindex="${c.key === this.headingKey ? "0" : "-1"}">${c.label}${sortIcon(c)}</button>` : c.label}
      </th>`)}</tr></thead>
      <tbody data-rows></tbody>
    </table></div>`);
    // Named before the window starts: a windowed table has other bodies around this one.
    const body = $("tbody", root);
    const scroller = $(".table-container", root);
    this.window.start(scroller, body);
    // WebKit can leave a redrawn table without its scrollbar though it overflows: asking for
    // one once makes it look again.
    scroller.style.overflowX = "scroll";
    void scroller.offsetWidth;
    scroller.style.overflowX = "";
    // Without its rows the page was short for a moment, and may have scrolled up for it.
    if (view && view.scrollTop !== at) view.scrollTop = at;
    // The row at the top stays where it was, if it is still about there: the room above it
    // is partly a guess, and is guessed anew.
    const moved = read && $(`tbody tr[data-key="${CSS.escape(readKey)}"]`, root);
    const by = moved ? topOf(moved) - readAt : 0;
    if (by && Math.abs(by) < view.clientHeight) view.scrollTop += by;
    for (const button of $$("[data-sort]", root)) {
      // A click with the mouse leaves the keys with the rows. From the keyboard (no click
      // count) the heading keeps them.
      button.addEventListener("click", (e) => {
        if (e.detail) button.blur();
        this.sortBy(button.dataset.sort);
      });
    }
    $("thead", root).addEventListener("keydown", (e) => this.headingKeydown(e));
    if (this.reorderable) $("thead", root).addEventListener("pointerdown", (e) => this.headingPress(e));
    body.addEventListener("click", (e) => {
      const tr = e.target.closest("tr[data-key]");
      if (!tr || e.target.closest("button, a, input:not([data-check])")) return;
      const k = tr.dataset.key;
      if (multi && (e.shiftKey || e.ctrlKey || e.metaKey || e.target.closest(".check-cell"))) {
        // The box itself flips before this runs: set it from the model instead.
        if (e.shiftKey) this.checkRange(k);
        else this.toggleChecked(k);
        this.selectKey(k, true);
        return;
      }
      this.anchorKey = k;
      this.selectKey(k, true);
    });
    if (multi) {
      // The checks follow the boxes: a box ticked or cleared without the click above being
      // heard is taken as it shows. After a click that was, the two agree already.
      body.addEventListener("change", (e) => {
        const box = e.target.closest("[data-check]");
        if (box && this.checked.has(box.dataset.check) !== box.checked) this.toggleChecked(box.dataset.check);
      });
      // Shift+click checks a range; it must not select the text in between.
      body.addEventListener("mousedown", (e) => {
        if (e.shiftKey) e.preventDefault();
      });
      const all = $("[data-check-all]", root);
      all.indeterminate = n > 0 && n < this.order.length;
      all.addEventListener("change", () => {
        if (all.checked) this.checkAll();
        else this.clearChecked();
      });
    }
    body.addEventListener("dblclick", (e) => {
      const tr = e.target.closest("tr[data-key]");
      if (tr && !e.target.closest("button, a, input")) this.activate(this.selected(), { pointed: true });
    });
    // On the container, which has the focus while the selected row is not in the page.
    $(".table-container", root).addEventListener("keydown", (e) => {
      if (!e.target.closest("thead")) this.keydown(e);
    });
    // A redraw drops the focus of a row (the old rows are gone): the selected row takes it.
    // A heading keeps its own, and so does a control outside the table that the page's
    // redraw took away (render, in dom.js).
    const active = document.activeElement;
    if (!focusAwaited() && (!active || active === document.body || !active.isConnected)) this.focus(shown);
    this.drawn();
  }

  keydown(event) {
    if (this.multiSelect && this.checkKeydown(event)) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    if (event.ctrlKey || event.altKey || event.metaKey || event.defaultPrevented) return;
    if (event.key === "Enter" && event.target.closest("button, a")) return; // its own click
    if ((event.key === "ArrowRight" || event.key === "ArrowLeft") && !event.shiftKey) {
      // With nothing to show or cut, the key is left to scroll a wide table.
      if (this.expandSelected(event.key === "ArrowRight")) event.preventDefault();
      return;
    }
    const at = this.order.findIndex((r) => this.key(r) === this.selectedKey);
    const last = this.order.length - 1;
    const to = {
      ArrowDown: Math.min(at + 1, last),
      ArrowUp: Math.max(at - 1, 0),
      Home: 0,
      End: last,
    }[event.key];
    if (event.key === "Enter" && at >= 0) {
      event.preventDefault();
      this.activate(this.order[at]);
      return;
    }
    if (to === undefined || last < 0) return;
    event.preventDefault();
    const k = this.key(this.order[to]);
    if (this.multiSelect && event.shiftKey) this.checkRange(k);
    else this.anchorKey = k;
    this.selectKey(k, true);
  }

  /**
   * Shows the selected row's cut text in full (`open`), or cuts it again, by clicking
   * its chevron. Whether that changed anything.
   */
  expandSelected(open) {
    const row = this.root && $$("tbody tr[data-key]", this.root).find((tr) => tr.dataset.key === this.selectedKey);
    const button = row && $("[data-expand]", row);
    if (!button || button.hidden || (button.getAttribute("aria-expanded") === "true") === open) return false;
    button.click();
    announce(open ? "Expanded" : "Collapsed");
    return true;
  }

  /** Space, Ctrl+A, and Escape in a multiSelect table; true when it used the key. */
  checkKeydown(event) {
    if (event.defaultPrevented || event.altKey) return false;
    const mod = event.ctrlKey || event.metaKey;
    if (mod && !event.shiftKey && event.key.toLowerCase() === "a") {
      this.checkAll();
      return true;
    }
    if (mod || event.shiftKey) return false;
    if (event.key === " " && this.selectedKey !== null && !event.target.closest("button, a, input:not([data-check])")) {
      this.toggleChecked(this.selectedKey);
      return true;
    }
    if (event.key === "Escape" && this.checked.size) {
      this.clearChecked();
      return true;
    }
    return false;
  }

  /** The keys of the columns on screen that sort, in order. */
  sortable() {
    return this.columns.filter((c) => c.sort).map((c) => c.key);
  }

  /** Left and Right walk the headings; with Alt they move the column, in a table that lets them. */
  headingKeydown(event) {
    const key = event.target.closest("[data-sort]")?.dataset.sort;
    const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (!key || !by || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    if (event.altKey) {
      if (!this.reorderable) return;
      this.shiftColumn(key, by);
      this.focusHeading(key);
    } else {
      const sortable = this.sortable();
      const next = sortable[sortable.indexOf(key) + by];
      if (next) this.focusHeading(next);
    }
  }

  focusHeading(key) {
    this.headingKey = key;
    for (const b of $$("thead .th-sort", this.root)) {
      const on = b.dataset.sort === key;
      b.tabIndex = on ? 0 : -1;
      if (on) b.focus({ preventScroll: true });
    }
  }

  /** A press on a heading: a drag once it moves far enough, else a click to sort. */
  headingPress(event) {
    const key = event.target.closest("[data-column]")?.dataset.column;
    if (!key || event.button !== 0) return;
    const startX = event.clientX;
    const listening = new AbortController();
    const { signal } = listening;
    let dragging = false;
    let before; // the column it would go before; null for last, undefined for no change
    const headings = () => $$("[data-column]", this.root);
    const clear = () => {
      for (const th of headings()) {
        delete th.dataset.drop;
        th.classList.remove("dragging");
      }
      document.body.classList.remove("dragging-column");
    };
    const stop = () => {
      listening.abort();
      clear();
    };
    const move = (e) => {
      if (!dragging && Math.abs(e.clientX - startX) < DRAG_START) return;
      dragging = true;
      clear();
      document.body.classList.add("dragging-column");
      const all = headings();
      const from = all.findIndex((th) => th.dataset.column === key);
      all[from]?.classList.add("dragging");
      let to = all.findIndex((th) => {
        const box = th.getBoundingClientRect();
        return e.clientX < box.left + box.width / 2;
      });
      if (to < 0) to = all.length;
      before = to === from || to === from + 1 ? undefined : all[to]?.dataset.column ?? null;
      if (before === null) all.at(-1).dataset.drop = "after";
      else if (before) all[to].dataset.drop = "before";
    };
    const drop = () => {
      stop();
      if (!dragging) return;
      // The release also clicks the heading; that click must not sort.
      const swallow = (e) => {
        e.preventDefault();
        e.stopPropagation();
      };
      window.addEventListener("click", swallow, { capture: true, once: true });
      setTimeout(() => {
        window.removeEventListener("click", swallow, { capture: true });
        if (before !== undefined) this.moveColumn(key, before);
      });
    };
    window.addEventListener("pointermove", move, { signal });
    window.addEventListener("pointerup", drop, { signal });
    window.addEventListener("pointercancel", stop, { signal });
    window.addEventListener("keydown", (e) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      stop();
    }, { signal, capture: true });
  }

  /** Selects the row named `k`; `focus` also moves the keyboard focus to it. */
  selectKey(k, focus = false) {
    this.selectedKey = k;
    if (!this.root) return;
    if (focus) this.window.bring(this.order.findIndex((r) => this.key(r) === k));
    for (const tr of $$("tbody tr[data-key]", this.root)) {
      const on = tr.dataset.key === k;
      tr.setAttribute("aria-selected", String(on));
      tr.tabIndex = on ? 0 : -1;
      for (const e of $$("[data-row-stop]", tr)) e.tabIndex = tr.tabIndex;
      if (on && focus) {
        tr.focus({ preventScroll: true });
        // Up or down only: a row wider than the view would also scroll it sideways.
        const view = tr.closest("#view");
        const left = view?.scrollLeft;
        tr.scrollIntoView({ block: "nearest" });
        if (view) view.scrollLeft = left;
      }
    }
    this.window.focusable();
    this.onSelect(this.selected());
  }

  /**
   * Runs `run(action, row)` for a click in `container` on a button marked
   * data-row-action. A button acts on its own row, which is selected too, never on
   * the row that was selected before; nothing runs if that row is gone. One listener
   * on the container, so it survives the table's redraws.
   */
  onRowAction(container, run) {
    container.addEventListener("click", (e) => {
      const button = e.target.closest("[data-row-action]");
      const k = button?.closest("tr[data-key]")?.dataset.key;
      const row = this.order.find((r) => this.key(r) === k);
      if (!row) return;
      this.selectKey(k);
      run(button.dataset.rowAction, row);
    });
  }

  /** Puts the keyboard focus on the selected row, showing it or not as `focusVisible` says. */
  focus(focusVisible) {
    const row = this.root && ($('tbody tr[tabindex="0"]', this.root) ?? $(".table-container[tabindex]", this.root));
    row?.focus({ preventScroll: true, focusVisible });
  }
}
