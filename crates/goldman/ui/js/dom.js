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
 */
export function render(element, markup) {
  element.innerHTML = markup[RAW];
  setSizes(element);
}

const drawn = new WeakMap();

/** As render(), unless `element` was last drawn with the same markup here. Whether it drew. */
export function renderChanged(element, markup) {
  if (drawn.get(element) === markup[RAW]) return false;
  drawn.set(element, markup[RAW]);
  render(element, markup);
  return true;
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

/** Says `text` to screen readers, through the page's one live region (index.html). */
export function announce(text) {
  const region = document.getElementById("announcer");
  if (region) region.textContent = text;
}

/**
 * A toast: kind is success, info, warning, error, or loading. `description` is text, or
 * markup from html`` (then it is shown as markup, and stays up for `duration` ms: the
 * default of 3 s, or 5 s for an error, is too short to read a table). `action`
 * ({label, run}) adds a button that runs `run` and closes the toast.
 */
export function toast(kind, title, description = "", duration, action) {
  const toaster = document.getElementById("toaster");
  if (!toaster?.toast) return null;
  const options = { category: kind, title, description };
  if (description && typeof description === "object") {
    options.description = description[RAW];
    options.html = true;
  }
  if (duration) options.duration = duration;
  if (kind === "loading") options.icon = spinner()[RAW];
  // Basecoat would put an onclick attribute on the button, which the CSP refuses.
  if (action) options.action = { label: action.label };
  const shown = toaster.toast(options);
  if (action) shown.querySelector("[data-toast-action]")?.addEventListener("click", () => action.run());
  return shown;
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
