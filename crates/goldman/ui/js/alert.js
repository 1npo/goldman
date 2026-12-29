// A tinted box for what the user must not miss: red for an error, yellow for a warning,
// blue for a notice. One helper so they all look alike.

import { html, raw } from "./dom.js";
import { icon } from "./icons.js";

const ICONS = { error: "circle-x", warning: "triangle-alert", notice: "info" };

/**
 * A box of tone `error`, `warning`, or `notice`. `body` is text or markup from html``.
 * `title` is a short name ("Error", "Warning"), never a sentence. An error is announced
 * when it appears.
 */
export function alertBox(tone, body, { title = "" } = {}) {
  return html`<div class="alert-box" data-tone="${tone}" role="${tone === "error" ? "alert" : "note"}">
    ${raw(icon(ICONS[tone]))}
    <div>${title ? html`<strong>${title}</strong>` : ""}<div>${body}</div></div>
  </div>`;
}
