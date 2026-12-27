// The Dot Stream loader from LDRS 1.1.9 (https://uiball.com/ldrs/; MIT, vendor/ldrs/LICENSE)
// at size 150 and speed 2.5. LDRS makes it a custom element with a <style> of its own, which
// the CSP refuses, so this is its markup, and its styles are in app.css (.dot-stream).

import { html } from "./dom.js";

/** The loader, in the center of the page's area: what shows while a page loads. */
export function dotStream() {
  return html`<div class="page-loading" role="status" aria-label="Loading">
    <div class="dot-stream" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div></div>`;
}
