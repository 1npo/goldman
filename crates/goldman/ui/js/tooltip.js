// Formatted tooltips, shown at once (a `title` waits, and is only text). One element in
// the body serves the whole page: it shows while the pointer is over, or the focus is
// on, an element that has a tip, beneath it or above when there is no room.

import { element, html, render } from "./dom.js";

const GAP = 6;
const MARGIN = 8;

let tip = null;
let anchor = null;

function place() {
  const at = anchor.getBoundingClientRect();
  const { offsetWidth: width, offsetHeight: height } = tip;
  const left = Math.max(MARGIN, Math.min(at.left, window.innerWidth - width - MARGIN));
  const below = at.bottom + GAP;
  const fits = below + height <= window.innerHeight - MARGIN;
  const top = fits ? below : Math.max(MARGIN, at.top - GAP - height);
  // The CSP refuses style attributes; setting the properties is allowed.
  tip.style.left = `${left}px`;
  tip.style.top = `${top}px`;
}

function show(target, markup) {
  if (anchor === target) return;
  hideTooltip();
  if (!tip) {
    tip = element(html`<div id="tooltip" class="tooltip-card" role="tooltip" hidden></div>`);
    document.body.append(tip);
    document.addEventListener("keydown", (e) => e.key === "Escape" && hideTooltip(), true);
    document.addEventListener("scroll", hideTooltip, true);
  }
  render(tip, markup);
  anchor = target;
  anchor.setAttribute("aria-describedby", "tooltip");
  tip.hidden = false;
  place();
}

/** Hides the tooltip; call it before redrawing or leaving what it belongs to. */
export function hideTooltip() {
  if (!anchor) return;
  anchor.removeAttribute("aria-describedby");
  anchor = null;
  tip.hidden = true;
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
