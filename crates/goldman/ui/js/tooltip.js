// Tooltips, shown at once (the browser's own, from a `title`, waits). One element in the
// body serves the whole page: it shows while the pointer is over, or the keyboard focus is
// on, an element that has a tip, beneath it or above when there is no room; beside it in
// the sidebar, where it would cover the next row. `titleTooltips` shows every `title` in the
// page this way, so views just write `title`; `tooltips` gives elements a formatted tip.

import { element, html, render } from "./dom.js";

const GAP = 6;
const MARGIN = 8;

let tip = null;
let anchor = null;

function place() {
  const at = anchor.getBoundingClientRect();
  const { offsetWidth: width, offsetHeight: height } = tip;
  const right = window.innerWidth - width - MARGIN, bottom = window.innerHeight - height - MARGIN;
  let left = at.left, top = at.bottom + GAP;
  if (anchor.closest("#sidebar")) {
    left = at.right + GAP;
    top = at.top + (at.height - height) / 2;
  } else if (top > bottom) {
    top = at.top - GAP - height;
  }
  // The CSP refuses style attributes; setting the properties is allowed.
  tip.style.left = `${Math.max(MARGIN, Math.min(left, right))}px`;
  tip.style.top = `${Math.max(MARGIN, Math.min(top, bottom))}px`;
}

/** Hides the tooltip when a redraw took away what it belongs to: no event says so. */
const redraws = new MutationObserver(() => anchor && !anchor.isConnected && hideTooltip());

function show(target, markup, plain = false) {
  if (anchor === target) return;
  hideTooltip();
  if (!tip) {
    // A popover, so that it shows over an open dialog too.
    tip = element(html`<div id="tooltip" class="tooltip-card" role="tooltip" popover="manual"></div>`);
    document.body.append(tip);
    document.addEventListener("keydown", (e) => e.key === "Escape" && hideTooltip(), true);
    document.addEventListener("scroll", hideTooltip, true);
  }
  render(tip, markup);
  tip.classList.toggle("plain", plain);
  anchor = target;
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
    if (markup) show(target, markup);
  };
  const leave = (event) => {
    if (!anchor || anchor.contains(event.relatedTarget)) return;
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
  if (anchor !== target) return;
  render(tip, html`${text}`);
  place();
}

/**
 * Shows every `title` in the page, now or later, as a tooltip. The text moves to
 * `data-tip` the first time the pointer or the focus reaches it, so that the browser
 * doesn't show its own as well.
 */
export function titleTooltips() {
  const enter = (event) => {
    const target = event.target.closest?.("[title], [data-tip]");
    if (!target) return;
    if (target.title) setTip(target, target.title);
    // Something inside it already shows a tip of its own.
    if (anchor !== target && anchor?.contains(event.target)) return;
    if (target.dataset.tip) show(target, html`${target.dataset.tip}`, true);
  };
  const leave = (event) => {
    if (anchor?.dataset.tip && !anchor.contains(event.relatedTarget)) hideTooltip();
  };
  document.addEventListener("pointerover", enter);
  document.addEventListener("pointerout", leave);
  // A click, or a view that takes the focus, is not a request for the tip.
  document.addEventListener("focusin", (e) => e.target.matches(":focus-visible") && enter(e));
  document.addEventListener("focusout", leave);
}
