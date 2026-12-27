// Keeps a long table quick while the page's width changes at every frame (the sidebar
// sliding). Laying out hundreds of rows each time takes far longer than a frame, so for the
// slide only the rows on screen are in the table, between two spacers as tall as the rest;
// afterwards the rest return a few at a time, so that no frame is long then either.

import { $$ } from "./dom.js";

/** How many rows return in one frame. */
const BATCH = 12;

const MODIFIERS = ["Control", "Shift", "Alt", "Meta"];

const heightOf = (rows, boxes) => (rows.length ? boxes.get(rows.at(-1)).bottom - boxes.get(rows[0]).top : 0);

function spacer(columns) {
  const tr = document.createElement("tr");
  const td = document.createElement("td");
  tr.setAttribute("aria-hidden", "true");
  td.className = "slide-spacer";
  td.colSpan = columns;
  tr.append(td);
  return tr;
}

export class RowWindow {
  /** `keeps(event)`: whether a key press may leave rows away (the sidebar's own key). */
  constructor(scroller, keeps) {
    this.scroller = scroller;
    this.keeps = keeps;
    this.away = null;
  }

  /** Takes away the rows that are off the screen. */
  start(table) {
    cancelAnimationFrame(this.frame);
    if (this.away?.top.isConnected) return; // they are still coming back from the last slide
    this.stop();
    const view = this.scroller.getBoundingClientRect();
    const rows = $$("tbody tr[data-key]", table);
    // Some more than is on screen: rows get shorter as the page gets wider.
    const boxes = new Map(rows.map((tr) => [tr, tr.getBoundingClientRect()]));
    const near = rows.filter((tr) => boxes.get(tr).bottom > view.top - view.height / 4 && boxes.get(tr).top < view.bottom + view.height / 4);
    if (!near.length || rows.length - near.length < 2 * BATCH) return;
    const above = rows.slice(0, rows.indexOf(near[0])), below = rows.slice(rows.indexOf(near.at(-1)) + 1);
    // The columns stay as wide as all the rows made them; the widest cell takes the rest.
    // They keep these widths until the table is next drawn: undoing them would lay it all out.
    const headings = $$("thead th", table);
    const widths = headings.map((th) => th.getBoundingClientRect().width);
    const wide = [...near[0].children].findIndex((td) => td.classList.contains("wide-cell"));
    const top = spacer(headings.length), bottom = spacer(headings.length);
    const away = { above, below, top, bottom, focused: document.activeElement,
      topHeight: heightOf(above, boxes), bottomHeight: heightOf(below, boxes),
      anchor: near.find((tr) => boxes.get(tr).top >= view.top) ?? near[0], listening: new AbortController() };
    headings.forEach((th, i) => { th.style.width = i === wide ? "auto" : `${widths[i]}px`; });
    table.classList.add("fixed-columns");
    this.away = away;
    // The engine would keep the reading place too, and the two corrections would add up.
    this.scroller.style.overflowAnchor = "none";
    this.size();
    // The spacers first: taking away the focused row lays the page out at once, and a table
    // without them would be too short to stay scrolled.
    near[0].before(top);
    near.at(-1).after(bottom);
    for (const tr of [...above, ...below]) tr.remove();
    // The engine's last correction, from before it was told not to, is undone.
    this.hold(boxes.get(away.anchor).top);
    // Whatever is done to the table meanwhile finds every row.
    const { signal } = away.listening;
    document.addEventListener("keydown", (e) => {
      if (!MODIFIERS.includes(e.key) && !this.keeps(e)) this.finish();
    }, { capture: true, signal });
    table.addEventListener("pointerdown", () => this.finish(), { capture: true, signal });
  }

  /** Brings the rows back, a batch in each frame. */
  end() {
    if (!this.away) return;
    cancelAnimationFrame(this.frame);
    this.frame = requestAnimationFrame(() => {
      this.bring(BATCH);
      this.end();
    });
  }

  /** Brings all of them back now. */
  finish() {
    cancelAnimationFrame(this.frame);
    if (this.away) this.bring(Infinity);
  }

  /** Forgets them: the table is gone, or drawn anew. */
  stop() {
    cancelAnimationFrame(this.frame);
    if (!this.away) return;
    this.away.listening.abort();
    this.away = null;
    // Once the last rows have been laid out.
    this.frame = requestAnimationFrame(() => {
      this.frame = requestAnimationFrame(() => { this.scroller.style.overflowAnchor = ""; });
    });
  }

  size() {
    const { top, bottom, topHeight, bottomHeight } = this.away;
    top.firstChild.style.height = `${topHeight}px`;
    bottom.firstChild.style.height = `${bottomHeight}px`;
  }

  /** Scrolls so that the row being read is at `top` again. */
  hold(top) {
    // Scrolling is by whole pixels: the rest is kept for the next time, or it would add up.
    const by = this.away.anchor.getBoundingClientRect().top - top + (this.away.rest ?? 0);
    this.scroller.scrollTop += Math.round(by);
    this.away.rest = by - Math.round(by);
  }

  bring(count) {
    const { away } = this;
    const { above, below, top, bottom, anchor, focused } = away;
    if (!top.isConnected) {
      this.stop();
      return;
    }
    if (below.length) {
      away.bottomHeight *= 1 - Math.min(count, below.length) / below.length;
      bottom.before(...below.splice(0, count));
      if (count !== Infinity) {
        this.size();
        return;
      }
    }
    // Above what is being read: it must not move.
    const before = anchor.getBoundingClientRect().top;
    if (above.length) {
      away.topHeight *= 1 - Math.min(count, above.length) / above.length;
      top.after(...above.splice(-Math.min(count, above.length)));
    }
    this.size();
    const done = !above.length && !below.length;
    if (done) {
      top.remove();
      bottom.remove();
    }
    this.hold(before);
    if (!done) return;
    // A selected row that was off the screen lost the keyboard focus with its place.
    if (focused?.isConnected && document.activeElement === document.body) focused.focus({ preventScroll: true });
    this.stop();
  }
}
