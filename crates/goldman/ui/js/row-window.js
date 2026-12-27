// The rows of a long table that are in the page: those on screen and a few on either side,
// swapped as the page scrolls. Above and below them is room as tall as the rows left out, so
// the page scrolls as if all were there. When it scrolls faster than rows can be made, the
// room shows, with a spinner in it, until they are.
//
// Rows differ in height, so the room is worked out from the heights seen so far and an
// average for the rest. The rows in the page never jump: when a height turns out different,
// the room above gives or takes the difference.
//
// The columns must not change width with the rows that happen to be in the page. The rows
// with the longest texts, one set per column, stay in the table with no height
// (`.table-widths`), so the browser always sizes the columns from them.

import { fragment, html, textLength } from "./dom.js";
import { spinner } from "./spinner.js";

/** Tables up to this long are put in the page whole. */
const WHOLE = 60;
/** How many rows are made beyond the screen on either side, and how few may be left there. */
const BEYOND = 8;
const LEFT = 3;
/** A row's height (px) until one has been seen. */
const GUESS = 48;
/** How many of each column's longest texts size it. */
const LONGEST = 4;
/** How long after the last scroll the spinner stops (ms). */
const RESTED = 250;

const heightOf = (element) => element.getBoundingClientRect().height;

export class RowWindow {
  constructor(table) {
    this.table = table;
    this.heights = new Map(); // by row key, those seen at this width
    this.listening = null;
  }

  /** Whether some rows are left out of the page. */
  get on() {
    return Boolean(this.listening);
  }

  count() {
    return this.table.order.length;
  }

  keyAt(i) {
    return this.table.key(this.table.order[i]);
  }

  heightAt(i) {
    return this.heights.get(this.keyAt(i)) ?? this.average;
  }

  /** The height of the rows from `from` up to `to`. */
  span(from, to) {
    let sum = 0;
    for (let i = from; i < to; i++) sum += this.heightAt(i);
    return sum;
  }

  /** Notes the heights of the rows in the page. */
  measure() {
    if (!this.on || !this.body.isConnected) return;
    for (const tr of this.body.children) this.heights.set(tr.dataset.key, heightOf(tr));
    let sum = 0;
    for (const h of this.heights.values()) sum += h;
    this.average = this.heights.size ? sum / this.heights.size : GUESS;
  }

  /**
   * Before the table in `root` is drawn again: where the page is scrolled to in it. Asked
   * while the old rows are still there, as the page would scroll up without them.
   */
  before(root) {
    this.measure();
    const view = root.closest("#view");
    if (!view) return;
    const start = this.on && this.body.isConnected ? this.body.getBoundingClientRect().top - this.room : root.getBoundingClientRect().top;
    this.top = Math.max(0, view.getBoundingClientRect().top - start);
    this.tall = view.clientHeight;
  }

  stop() {
    this.listening?.abort();
    this.listening = null;
  }

  /** Fills `body`, the empty body of the table in `container`. */
  start(container, body) {
    this.stop();
    this.container = container;
    this.body = body;
    this.average ??= GUESS;
    const view = container.closest("#view");
    if (this.count() <= WHOLE || !view) {
      this.first = 0;
      this.end = this.count();
      body.append(this.table.rowElements(0, this.end));
      return;
    }
    this.view = view;
    const columns = this.table.columns.length + (this.table.multiSelect ? 1 : 0);
    const room = () => fragment(html`<tbody class="table-room" aria-hidden="true"><tr><td colspan="${columns}"><div>${spinner(true)}</div></td></tr></tbody>`).firstElementChild;
    this.above = room();
    this.below = room();
    body.before(this.above);
    body.after(this.below);
    this.below.after(this.widths());
    container.dataset.windowed = "";

    this.listening = new AbortController();
    const { signal } = this.listening;
    this.queued = false;
    view.addEventListener("scroll", () => this.scrolled(), { signal, passive: true });
    this.width = null;
    const resized = new ResizeObserver(() => {
      const width = container.clientWidth;
      if (this.width !== null && width !== this.width) this.heights.clear(); // text wraps elsewhere now
      this.width = width;
      this.tall = view.clientHeight;
      this.queue();
    });
    resized.observe(view);
    resized.observe(body);
    signal.addEventListener("abort", () => resized.disconnect());

    // Nothing here may have the page laid out before the rows and the room are in it.
    const { first, end } = this.around(0, this.top);
    this.first = first;
    this.end = end;
    this.room = this.span(0, first);
    body.append(this.table.rowElements(first, end));
    this.makeRoom();
    this.focusable();
    this.queue();
  }

  /** The longest texts of each column, side by side in rows without height. */
  widths() {
    const { columns, multiSelect, rows, order } = this.table;
    if (this.sized?.rows === rows && this.sized.columns === columns) return this.sized.body;
    const longest = columns.map((c) => order
      .map((row) => {
        const cell = c.cell(row);
        return { cell, length: textLength(cell) };
      })
      .sort((a, b) => b.length - a.length)
      .slice(0, LONGEST));
    const body = fragment(html`<tbody class="table-widths" aria-hidden="true">${Array.from({ length: LONGEST }, (_, i) => html`<tr>
      ${multiSelect ? html`<td class="check-cell"></td>` : ""}${this.table.cells(null, (c) => html`<div>${longest[columns.indexOf(c)][i].cell}</div>`)}</tr>`)}</tbody>`).firstElementChild;
    body.inert = true;
    this.sized = { rows, columns, body };
    return body;
  }

  /** The rows to have in the page when the one `offset` px below row `from`'s top is the first on screen. */
  around(from, offset) {
    const n = this.count();
    let i = Math.min(from, n - 1);
    let y = offset;
    while (y < 0 && i > 0) y += this.heightAt(--i);
    while (i < n - 1 && y >= this.heightAt(i)) y -= this.heightAt(i++);
    const seen = i;
    let left = this.tall + y;
    while (i < n && left > 0) left -= this.heightAt(i++);
    return { seen, unseen: i, first: Math.max(0, seen - BEYOND), end: Math.min(n, i + BEYOND) };
  }

  makeRoom() {
    const set = (room, height) => {
      room.hidden = height < 0.5;
      room.querySelector("div").style.height = `${height}px`;
    };
    set(this.above, this.room);
    set(this.below, this.span(this.end, this.count()));
  }

  scrolled() {
    if (!this.container.isConnected) {
      this.stop();
      return;
    }
    if (!("scrolling" in this.container.dataset)) this.container.dataset.scrolling = "";
    clearTimeout(this.resting);
    this.resting = setTimeout(() => delete this.container.dataset.scrolling, RESTED);
    this.queue();
  }

  queue() {
    if (this.queued) return;
    this.queued = true;
    requestAnimationFrame(() => {
      this.queued = false;
      if (this.on && this.container.isConnected) this.update();
    });
  }

  /** Swaps rows if too few are left beyond the screen. */
  update() {
    this.measure();
    const top = this.view.getBoundingClientRect().top - this.body.getBoundingClientRect().top;
    const { seen, unseen, first, end } = this.around(this.first, top);
    const enough = this.first <= Math.max(0, seen - LEFT) && this.end >= Math.min(this.count(), unseen + LEFT);
    if (!enough) this.show(first, end);
  }

  /** Puts the rows from `first` up to `end` in the page, and leaves those that stay in place. */
  show(first, end) {
    const { body, table } = this;
    const before = { first: this.first, end: this.end };
    const stay = Math.max(first, before.first) < Math.min(end, before.end);
    const removed = [];
    [...body.children].forEach((tr, i) => {
      if (before.first + i < first || before.first + i >= end) removed.push(tr);
    });
    // The focus would go to <body>, and the table's keys with it.
    const focused = removed.some((tr) => tr.contains(document.activeElement));
    if (focused) {
      this.container.tabIndex = -1;
      this.container.focus({ preventScroll: true });
    }
    for (const tr of removed) tr.remove();
    const added = [];
    const add = (from, to, put) => {
      const rows = table.rowElements(from, to);
      added.push(...rows.children);
      put(rows);
    };
    if (!stay) {
      add(first, end, (rows) => body.append(rows));
    } else {
      if (first < before.first) add(first, before.first, (rows) => body.prepend(rows));
      if (end > before.end) add(before.end, end, (rows) => body.append(rows));
    }
    this.first = first;
    this.end = end;
    // What stood above the rows that stay is now part room, part rows.
    if (first < before.first) this.room -= this.span(first, before.first);
    else this.room += this.span(before.first, first);
    this.makeRoom();

    // The new rows above may be taller or shorter than thought.
    const guessed = stay && first < before.first ? this.span(first, before.first) : 0;
    this.measure();
    if (guessed) this.room += guessed - this.span(first, before.first);
    // At the top there is no room to give or take (nor when it has run low): the page
    // scrolls by the difference.
    const thought = this.span(0, first);
    const wrong = first === 0 || this.room < thought / 2 ? this.room - thought : 0;
    if (wrong) {
      this.room -= wrong;
      this.makeRoom();
      this.view.scrollTop -= Math.round(wrong);
    } else {
      this.makeRoom();
    }
    this.focusable();
  }

  /** Has row `i` in the page, to be scrolled to. */
  bring(i) {
    if (!this.on || i < 0 || (i >= this.first && i < this.end)) return;
    this.measure();
    const rows = Math.ceil(this.tall / this.average) + BEYOND;
    this.show(Math.max(0, i - rows), Math.min(this.count(), i + rows));
  }

  /**
   * Tab stops at the table itself while the selected row is not in the page, and the row
   * takes the focus back from it once it is.
   */
  focusable() {
    if (!this.on) return;
    const row = this.body.querySelector('tr[tabindex="0"]');
    const held = document.activeElement === this.container;
    if (row && held) row.focus({ preventScroll: true });
    if (row) this.container.removeAttribute("tabindex");
    else this.container.tabIndex = 0;
  }
}
