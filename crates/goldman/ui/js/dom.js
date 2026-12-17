// Small helpers for building the page safely: every interpolated value is escaped
// unless it is marked as markup with raw().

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

/** Replaces the children of `element` with `markup` (from html``). */
export function render(element, markup) {
  element.innerHTML = markup[RAW];
}

/** One element from markup. */
export function element(markup) {
  const template = document.createElement("template");
  template.innerHTML = markup[RAW].trim();
  return template.content.firstElementChild;
}

export const $ = (selector, root = document) => root.querySelector(selector);
export const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

/** A toast: kind is success, info, warning, error, or loading. */
export function toast(kind, title, description = "") {
  const toaster = document.getElementById("toaster");
  if (toaster?.toast) return toaster.toast({ category: kind, title, description });
  return null;
}

/** A message for an error from the bridge, or anything thrown. */
export function messageOf(error) {
  return error?.message ?? String(error);
}
