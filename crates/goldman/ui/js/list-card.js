// What every centered list card does alike, the command palette and the picker: Page Up
// and Page Down, the keys listed at its foot (About's too), and starting from the top. Basecoat's
// command component does the arrows, Home, End, and Enter.

import { $$, announce, html, render } from "./dom.js";
import { glideTo, stopGlide } from "./glide.js";

/** Moves the selection a list's height down (`by` 1) or up (-1), stopping at the ends. */
function turnPage(list, by) {
  const options = $$("[role=option]", list);
  if (!options.length) return;
  const at = Math.max(options.findIndex((o) => o.classList.contains("active")), 0);
  // One row of the last page stays in view.
  const rows = Math.max(Math.floor(list.clientHeight / options[0].offsetHeight) - 1, 1);
  const to = Math.min(Math.max(at + by * rows, 0), options.length - 1);
  // The selection is Basecoat's, which takes it from the pointer: tell it the pointer is there.
  options[to].dispatchEvent(new MouseEvent("mousemove", { bubbles: true }));
  // Just into view, or to the very top: the first group's heading too.
  const frame = list.getBoundingClientRect();
  const row = options[to].getBoundingClientRect();
  const above = row.top - frame.top;
  const below = row.bottom - frame.bottom;
  const move = above < 0 ? above : Math.max(below, 0);
  glideTo(list, to === 0 ? 0 : list.scrollTop + move);
}

/** Says how many of `list`'s options are left, or what it shows when none are. */
function sayMatches(list) {
  const n = $$("[role=option]", list).length;
  announce(n ? `${n} ${n === 1 ? "result" : "results"}` : list.dataset.empty);
}

/**
 * Page Up and Page Down in `input` turn the pages of `list`, and what is typed there is
 * answered by how many are left, for a screen reader. Call once for each card.
 */
export function pageKeys(input, list) {
  // After the card has filled the list, whichever listener was added first.
  input.addEventListener("input", () => setTimeout(() => sayMatches(list)));
  input.addEventListener("keydown", (event) => {
    const by = { PageUp: -1, PageDown: 1 }[event.key];
    if (!by || event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
    event.preventDefault();
    turnPage(list, by);
  });
}

/** Lists the keys of a card at its foot: `hints` is `[[keys, what they do]]`. */
export function keyHints(footer, hints) {
  render(footer, html`${hints.map(([keys, what]) => html`<span>${keys.map((k) => html`<kbd class="kbd">${k}</kbd>`)} ${what}</span>`)}`);
}

/** The keys that move about in any list card. */
export const MOVING = [
  [["↑", "↓"], "move"],
  [["PgUp", "PgDown"], "page"],
  [["Home", "End"], "first, last"],
];

/** A list that is about to open shows its start. */
export function fromTheTop(list) {
  stopGlide(list);
  list.scrollTop = 0;
}
