// The Mirage loader from LDRS 1.1.9 (https://uiball.com/ldrs/; MIT, vendor/ldrs/LICENSE) at
// size 150 and speed 2.5. LDRS makes it a custom element with a <style> of its own, which
// the CSP refuses, so this is its SVG, and its styles are in app.css (.mirage).

import { html } from "./dom.js";

/** The loader, in the center of the window: what shows while a page loads. */
export function mirage() {
  return html`<div class="page-loading" role="status" aria-label="Loading">
    <svg class="mirage" viewBox="0 0 150 34.5" width="150" height="34.5" aria-hidden="true">
      <defs><filter id="mirage-ooze" filterUnits="userSpaceOnUse" x="-30" y="-30" width="210" height="94.5">
        <feGaussianBlur in="SourceGraphic" stdDeviation="7.5" result="blur"/>
        <feColorMatrix in="blur" mode="matrix" values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 18 -7" result="ooze"/>
        <feBlend in="SourceGraphic" in2="ooze"/>
      </filter></defs>
      <g filter="url(#mirage-ooze)">${[1, 2, 3, 4, 5].map(() => html`<circle cx="0" cy="17.25" r="17.25"/>`)}</g>
    </svg></div>`;
}
