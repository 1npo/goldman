// Scrolling that slides to its place, for Page Up and Page Down. Each frame moves by a
// step rather than to a position, so a table that corrects the scroll position as it draws
// its rows (row-window.js) keeps its correction. Our own, so both web engines move alike.

const MS = 220;

const reduced = matchMedia("(prefers-reduced-motion: reduce)");

/** The scroll under way in each element: how far is left of it, and its next frame. */
const gliding = new Map();

export function stopGlide(element) {
  cancelAnimationFrame(gliding.get(element)?.frame);
  gliding.delete(element);
}

/** Scrolls `element` by `distance` pixels, over what is left of a scroll the same way. */
export function glideBy(element, distance) {
  const left = gliding.get(element)?.left ?? 0;
  stopGlide(element);
  const total = Math.round(distance + (left * distance > 0 ? left : 0));
  if (reduced.matches) {
    element.scrollTop += total;
    return;
  }
  const state = { left: total, frame: 0 };
  let start = null;
  let moved = 0;
  const step = (now) => {
    start ??= now;
    const t = Math.min((now - start) / MS, 1);
    const to = Math.round(total * (1 - (1 - t) ** 3)); // fast at first, and easing in
    element.scrollTop += to - moved;
    moved = to;
    state.left = total - moved;
    if (t < 1) state.frame = requestAnimationFrame(step);
    else gliding.delete(element);
  };
  state.frame = requestAnimationFrame(step);
  gliding.set(element, state);
}

/** Scrolls `element` to `top`, from wherever it is. */
export function glideTo(element, top) {
  stopGlide(element);
  const end = element.scrollHeight - element.clientHeight;
  glideBy(element, Math.min(Math.max(top, 0), end) - element.scrollTop);
}

/** What keeps Page Up and Page Down for itself: a dialog, a field, or a box that scrolls. */
const OWN_PAGING = "dialog, textarea, select, [role=listbox], [data-popover], .filter-panel, .log-box";

/** What of the page stays in view over a page's scroll: what sticks, and a row to go on from. */
const OVERLAP = 100;

/** Page Up and Page Down scroll the page in `view`, whatever in it has the focus. */
export function pageWithKeys(view) {
  document.addEventListener("keydown", (event) => {
    const by = { PageUp: -1, PageDown: 1 }[event.key];
    if (!by || event.defaultPrevented || event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
    if (document.querySelector("dialog[open]") || event.target.closest?.(OWN_PAGING)) return;
    event.preventDefault();
    glideBy(view, by * Math.max(view.clientHeight - OVERLAP, view.clientHeight / 2));
  });
}
