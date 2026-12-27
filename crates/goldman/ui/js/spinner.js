// The Dot Spinner loader from LDRS 1.1.9 (https://uiball.com/ldrs/; MIT, vendor/ldrs/LICENSE),
// the app's one loading animation. LDRS makes it a custom element with a <style> of its own,
// which the CSP refuses, so this is its markup, and its styles are in app.css (.dot-spinner).

import { html } from "./dom.js";

/** The spinner, as large as an icon where it stands (`large` in the middle of a page). */
export function spinner(large = false) {
  return html`<i class="dot-spinner${large ? " large" : ""}" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i></i>`;
}

/** The spinner and what is being waited for, on one line. */
export function waiting(text) {
  return html`<span class="waiting" role="status">${spinner()} ${text}</span>`;
}

/** The loader in the center of the page's area: what shows while a page loads. */
export function pageLoader() {
  return html`<div class="page-loading" role="status" aria-label="Loading">${spinner(true)}</div>`;
}
