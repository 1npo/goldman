// Tooltips, shown at once (the browser's own, from a `title`, waits). One element in the
// body serves the whole page: it shows while the pointer is over, or the keyboard focus is
// on, an element that has a tip, beneath it or above when there is no room; beside it in
// the sidebar, where it would cover the next row (except the theme buttons, which are
// side by side). `titleTooltips` shows every `title` in the page this way, so views just
// write `title`; `tooltips` gives elements a formatted tip.
// The pointer can move onto a tip and stay, and Escape puts it away. A table row has no
// tip of its own: with the keyboard focus on it, it shows that of its cell marked
// data-row-tip.

import { element, html, render } from "./dom.js";

const GAP = 6;
const MARGIN = 8;

let tip = null;
let anchor = null;
/** Whether the tip is up for the keyboard focus, which the pointer doesn't take away. */
let focused = false;
/** What names the row or control whose tip Escape put away: a redraw doesn't bring it back. */
let dismissed = null;

/** A row's key, else a control's id or `data-focus` key, which a redraw of it keeps. */
const nameOf = (element) => element.dataset.key ?? (element.id ? `#${element.id}` : element.dataset.focus ?? null);

function place() {
  const at = anchor.getBoundingClientRect();
  const { offsetWidth: width, offsetHeight: height } = tip;
  const right = window.innerWidth - width - MARGIN, bottom = window.innerHeight - height - MARGIN;
  let left = at.left, top = at.bottom + GAP;
  if (anchor.closest("#sidebar") && !anchor.matches('body:not([data-sidebar="closed"]) .theme-picker button')) {
    left = at.right + GAP;
    top = at.top + (at.height - height) / 2;
  } else if (top > bottom) {
    top = at.top - GAP - height;
  }
  // The CSP refuses style attributes; setting the properties is allowed.
  tip.style.left = `${Math.max(MARGIN, Math.min(left, right))}px`;
  tip.style.top = `${Math.max(MARGIN, Math.min(top, bottom))}px`;
}

/** Whether `node` is the tip or what it belongs to, or inside either. */
const kept = (node) => Boolean(node && (tip?.contains(node) || anchor?.contains(node)));

/** A scroll moves what a tip belongs to; one brought by the focus takes its tip along. */
function scrolled() {
  if (!anchor) return;
  const at = anchor.getBoundingClientRect();
  if (focused && at.bottom > 0 && at.top < window.innerHeight) place();
  else hideTooltip();
}

/** Hides the tooltip when a redraw took away what it belongs to: no event says so. */
const redraws = new MutationObserver(() => anchor && !anchor.isConnected && hideTooltip());

function show(target, markup, { plain = false, byFocus = false, ofRow = false } = {}) {
  if (anchor === target) {
    focused ||= byFocus;
    return;
  }
  hideTooltip();
  if (!tip) {
    // A popover, so that it shows over an open dialog too.
    tip = element(html`<div id="tooltip" class="tooltip-card" role="tooltip" popover="manual"></div>`);
    document.body.append(tip);
    document.addEventListener("keydown", (e) => {
      if (e.key !== "Escape") return;
      dismissed = anchor ? nameOf(anchor.closest("tr[data-key]") ?? anchor) : null;
      hideTooltip();
    }, true);
    document.addEventListener("scroll", scrolled, true);
    tip.addEventListener("pointerout", (e) => !focused && !kept(e.relatedTarget) && hideTooltip());
  }
  render(tip, markup);
  tip.classList.toggle("plain", plain);
  // Nobody pointed at a focused row's tip, and it must not take the click meant for the next row.
  tip.classList.toggle("through", ofRow);
  anchor = target;
  focused = byFocus;
  anchor.setAttribute("aria-describedby", "tooltip");
  tip.showPopover();
  place();
  redraws.observe(document.body, { childList: true, subtree: true });
}

/** Hides the tooltip; call it before redrawing or leaving what it belongs to. */
export function hideTooltip() {
  if (!anchor) return;
  anchor.removeAttribute("aria-describedby");
  anchor = null;
  redraws.disconnect();
  tip.hidePopover();
}

/**
 * Gives every element in `root` that matches `selector`, now or later, a tooltip:
 * `content(element)` is its markup (from html``), or null for none. `signal` ends it.
 */
export function tooltips(root, selector, content, { signal } = {}) {
  const enter = (event) => {
    const target = event.target.closest?.(selector);
    const markup = target && content(target);
    if (markup) show(target, markup, { byFocus: event.type === "focusin" && target.matches(":focus-visible") });
  };
  const leave = (event) => {
    if (!anchor || kept(event.relatedTarget) || (event.type === "mouseout" && focused)) return;
    if (event.target.closest?.(selector) === anchor) hideTooltip();
  };
  root.addEventListener("mouseover", enter, { signal });
  root.addEventListener("focusin", enter, { signal });
  root.addEventListener("mouseout", leave, { signal });
  root.addEventListener("focusout", leave, { signal });
  signal?.addEventListener("abort", hideTooltip);
}

/** Sets the plain-text tip of `target`, and what shows if it is showing now. */
export function setTip(target, text) {
  target.removeAttribute("title");
  target.dataset.tip = text;
  if (anchor === target) {
    render(tip, html`${text}`);
    place();
    return;
  }
  // A row's tip that arrives while the row has the focus.
  if (target.dataset.rowTip === undefined) return;
  const row = target.closest("tr");
  if (row === document.activeElement && row.matches(":focus-visible")) showRowTip(row);
}

/** The tip of the focused `row`: that of its cell marked data-row-tip, if it has one. */
function showRowTip(row) {
  if (row.dataset.key === dismissed) return;
  const target = row.querySelector("[data-row-tip]");
  const text = target && (target.title || target.dataset.tip);
  if (!text) return;
  target.removeAttribute("title");
  target.dataset.tip = text;
  show(target, html`${text}`, { plain: true, byFocus: true, ofRow: true });
}

/**
 * Shows every `title` in the page, now or later, as a tooltip. The text moves to
 * `data-tip` the first time the pointer or the focus reaches it, so that the browser
 * doesn't show its own as well.
 */
export function titleTooltips() {
  const enter = (event, byFocus = false) => {
    const target = event.target.closest?.("[title], [data-tip]");
    if (!target) return;
    if (target.title) setTip(target, target.title);
    // Something inside it already shows a tip of its own.
    if (anchor !== target && anchor?.contains(event.target)) return;
    if (target.dataset.tip) show(target, html`${target.dataset.tip}`, { plain: true, byFocus });
  };
  document.addEventListener("pointerover", (e) => enter(e));
  document.addEventListener("pointerout", (e) => {
    if (anchor?.dataset.tip && !focused && anchor.contains(e.target) && !kept(e.relatedTarget)) hideTooltip();
  });
  // A click, or a view that takes the focus, is not a request for the tip.
  document.addEventListener("focusin", (e) => {
    if (nameOf(e.target) !== dismissed) dismissed = null;
    else if (dismissed !== null) return;
    if (!e.target.matches(":focus-visible")) return;
    if (e.target.matches("tr[data-key]")) showRowTip(e.target);
    else enter(e, true);
  });
  document.addEventListener("focusout", (e) => {
    if (!anchor?.dataset.tip || kept(e.relatedTarget)) return;
    if (anchor.contains(e.target) || e.target.contains(anchor)) hideTooltip();
  });
}
