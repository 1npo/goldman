// Small helpers for building the page safely: every interpolated value is escaped
// unless it is marked as markup with raw().

import { spinner } from "./spinner.js";

const RAW = Symbol("raw");

/** Markup that html`` inserts as is: icons and fragments it built itself. */
export function raw(markup) {
  return { [RAW]: String(markup) };
}

export function escape(value) {
  return String(value ?? "").replace(/[&<>"']/g, (c) => ({
    "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;",
  })[c]);
}

function piece(value) {
  if (Array.isArray(value)) return value.map(piece).join("");
  if (value && typeof value === "object" && RAW in value) return value[RAW];
  if (value === false || value === null || value === undefined) return "";
  return escape(value);
}

/** A tagged template: html`<p>${text}</p>` escapes text. Returns raw markup. */
export function html(strings, ...values) {
  let out = strings[0];
  values.forEach((value, i) => { out += piece(value) + strings[i + 1]; });
  return raw(out);
}

/**
 * Replaces the children of `element` with `markup` (from html``). The CSP refuses
 * style attributes, so sizes are written as data-width and data-left (percentages)
 * and set here through the DOM.
 *
 * The keyboard focus, if it was inside `element`, stays on the same control: the one
 * with the same id, else the same `data-focus` key. A control of a list's item is keyed
 * `control:item`; with its item gone, the same control of the first item takes the
 * focus. With none of these, the page's heading does (a dialog's, in a dialog). A
 * control drawn just after this (a table's rows) counts, as does one the caller focuses.
 */
export function render(element, markup) {
  const restore = holdFocus(element);
  element.innerHTML = markup[RAW];
  setSizes(element);
  restore?.();
}

const drawn = new WeakMap();

/** As render(), unless `element` was last drawn with the same markup here. Whether it drew. */
export function renderChanged(element, markup) {
  if (drawn.get(element) === markup[RAW]) return false;
  drawn.set(element, markup[RAW]);
  render(element, markup);
  return true;
}

/** What names a control across a redraw: its id, else its `data-focus` key. */
const focusKey = (control) => (control.id ? `#${control.id}` : control.dataset?.focus ?? null);

/**
 * Of `keys`, in page order, the index of the one that takes over the focus of the control
 * keyed `held`: the same, else, for a list's `control:item`, the same control of the
 * first item. -1 when neither is there.
 */
export function focusMatch(held, keys) {
  if (held === null) return -1;
  const same = keys.indexOf(held);
  if (same >= 0) return same;
  const colon = held.indexOf(":");
  if (colon < 0) return -1;
  const control = held.slice(0, colon + 1);
  return keys.findIndex((key) => key?.startsWith(control));
}

/** Whether a focus can be put on `control`: it is neither disabled nor hidden. */
const focusable = (control) => !control.disabled
  && (control.checkVisibility?.({ visibilityProperty: true }) ?? !control.closest("[hidden]"));

/** Puts the focus on the page's heading, or, from inside a dialog, on the dialog's. */
function focusHeading(element, focusVisible) {
  const dialog = element.closest?.("dialog[open]");
  const heading = dialog ? dialog.querySelector("h2") : document.getElementById("view-title");
  if (!heading) return;
  heading.tabIndex = -1;
  heading.focus({ focusVisible });
}

/** How many redraws wait for a control with a key, to give it back the focus. */
let awaited = 0;

/** Whether a redraw still looks for the control that had the focus: nothing else should take it. */
export const focusAwaited = () => awaited > 0;

/** Notes where the focus is in `element`, which is about to be redrawn; the answer puts it back. */
function holdFocus(element) {
  const held = globalThis.document?.activeElement;
  if (!held || held === element || !element.contains?.(held)) return null;
  const key = focusKey(held);
  const focusVisible = held.matches(":focus-visible");
  const caret = typeof held.selectionStart === "number" ? [held.selectionStart, held.selectionEnd] : null;
  const find = (match) => {
    if (key === null) return null;
    const controls = [...element.querySelectorAll("[id], [data-focus]")].filter(focusable);
    return controls[match(controls.map(focusKey))] ?? null;
  };
  const put = (control) => {
    control.focus({ preventScroll: true, focusVisible });
    if (caret) control.setSelectionRange?.(...caret);
  };
  return () => {
    const same = find((keys) => keys.indexOf(key));
    if (same) {
      put(same);
      return;
    }
    // The control may be drawn by what comes next, and the view may choose for itself.
    const waits = key === null ? 0 : 1;
    awaited += waits;
    queueMicrotask(() => {
      awaited -= waits;
      const now = document.activeElement;
      if (now && now !== document.body) return;
      const other = find((keys) => focusMatch(key, keys));
      if (other) put(other);
      else focusHeading(element, focusVisible);
    });
  };
}

function setSizes(root) {
  for (const e of root.querySelectorAll("[data-width]")) e.style.width = `${e.dataset.width}%`;
  for (const e of root.querySelectorAll("[data-left]")) e.style.left = `${e.dataset.left}%`;
}

/** The elements of `markup`, sized as `render` does, to be put somewhere. */
export function fragment(markup) {
  const template = document.createElement("template");
  template.innerHTML = markup[RAW];
  setSizes(template.content);
  return template.content;
}

/** How many characters of text `markup` shows. */
export function textLength(markup) {
  return piece(markup).replace(/<[^>]*>|\s+/g, "").length;
}

/** One element from markup. */
export function element(markup) {
  const template = document.createElement("template");
  template.innerHTML = markup[RAW].trim();
  return template.content.firstElementChild;
}

export const $ = (selector, root = document) => root.querySelector(selector);
export const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

/**
 * Says `text` to screen readers, through a live region: the page's (index.html), or, under a
 * modal dialog, which makes the page's region inert, the dialog's own (`.announcer`).
 */
export function announce(text) {
  const dialog = document.activeElement?.closest("dialog[open]") ?? $$("dialog[open]").at(-1);
  const region = dialog ? dialog.querySelector(".announcer") : document.getElementById("announcer");
  if (region) {
    region.textContent = text;
  } else if (dialog?.firstElementChild) {
    // Inside the dialog's box: Basecoat places a dialog's own children. A region that
    // arrives with its first words may be missed, so the words follow it.
    const added = element(html`<div class="announcer sr-only" aria-live="polite"></div>`);
    dialog.firstElementChild.append(added);
    setTimeout(() => { added.textContent = text; }, 100);
  }
}

/**
 * How long a toast stays up, as Basecoat takes it: -1 is until it is closed, for an error, a
 * warning, or one with a button, which must not be gone before it is read or used. Another
 * stays `duration` ms, or Basecoat's 3 s without one.
 */
export function toastDuration(kind, duration, action) {
  return kind === "error" || kind === "warning" || action ? -1 : duration;
}

/**
 * A toast: kind is success, info, warning, error, or loading. `description` is text, or
 * markup from html`` (then it is shown as markup). `duration` is in ms, for a confirmation
 * that takes longer than the default 3 s to read (`toastDuration` says which toasts stay
 * until closed). `action` ({label, run}) adds a button that runs `run` and closes the toast.
 */
export function toast(kind, title, description = "", duration, action) {
  const toaster = document.getElementById("toaster");
  if (!toaster?.toast) return null;
  const options = { category: kind, title, description };
  if (description && typeof description === "object") {
    options.description = description[RAW];
    options.html = true;
  }
  const stays = toastDuration(kind, duration, action);
  if (stays) options.duration = stays;
  if (kind === "loading") options.icon = spinner()[RAW];
  // Basecoat would put an onclick attribute on the button, which the CSP refuses.
  if (action) options.action = { label: action.label };
  keepReachable(toaster);
  const shown = toaster.toast(options);
  // Basecoat also takes the focus off a toast it holds to be piled under three others, to
  // the newest, by asking whether the content holds it. Listed, none is under another.
  const content = shown.querySelector(".toast-content");
  if (content) content.contains = () => false;
  if (action) shown.querySelector("[data-toast-action]")?.addEventListener("click", () => action.run());
  // The newest is at the foot of a list that may hold more than the window: bring it into view.
  shown.scrollIntoView?.({ block: "nearest" });
  return shown;
}

const reachable = new WeakSet();

/**
 * Basecoat makes every toast but the front one inert while they are piled. Here they are
 * listed (app.css), so each must stay reachable, by Tab and by a screen reader.
 */
function keepReachable(toaster) {
  if (reachable.has(toaster)) return;
  reachable.add(toaster);
  new MutationObserver((changes) => {
    for (const { target } of changes) {
      if (target.inert && target.classList.contains("toast-content")) target.inert = false;
    }
  }).observe(toaster, { subtree: true, attributes: true, attributeFilter: ["inert"] });
}

/** Closes the toasts that are up, except one that says something is still going on. Whether there was one. */
export function closeToasts() {
  const up = $$('#toaster .toast:not([aria-hidden="true"], [data-category="loading"])');
  for (const shown of up) shown.close?.();
  return up.length > 0;
}

/** A message for an error from the bridge, or anything thrown. */
export function messageOf(error) {
  return error?.message ?? String(error);
}
