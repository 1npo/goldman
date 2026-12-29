// A dialog with a small form (a cap, a date range): Basecoat's dialog, built for each
// use and removed when it closes. The save runs while the dialog stays open, so a
// refusal from the server is shown in it and the user can correct what they typed.

import { $, element, html, raw, render, messageOf } from "./dom.js";
import { alertBox } from "./alert.js";
import { icon } from "./icons.js";

let count = 0;

/**
 * Shows a form. `fields` is markup (from html``) of the form's fields; `save(values)`
 * gets the form's values by name and may throw to keep the dialog open with the
 * message. `danger` styles the submit button as destructive. With `errorFirst`, that
 * message is a red "Error" box directly under the title, above the fields and outside
 * the part that scrolls; without it, it follows the fields. A form with no inputs
 * (a confirm, or one whose body only shows data) focuses its submit button, so Enter
 * submits. `init(dialog, showError)` wires up the fields: `showError(message)` shows a
 * failed request of theirs where a failed save shows, and `showError(null)` takes it
 * away. `check()`, run before `save`, returns false to keep the dialog open without a
 * message, for a form that says what is wrong beside its fields. Resolves with what
 * `save` returned, or null when cancelled.
 */
export function form({ title, description = "", fields, submit = "Save", cancel = true, danger = false, errorFirst = false, save, init = () => {}, check = () => true }) {
  const id = `form-${++count}`;
  const dialog = element(html`<dialog class="dialog form-dialog" aria-labelledby="${id}-title">
    <div>
      <header>
        <h2 id="${id}-title">${title}</h2>
        ${errorFirst ? html`<div class="form-alert" hidden></div>` : ""}
        ${description ? html`<p>${description}</p>` : ""}
      </header>
      <form id="${id}" class="form-fields" novalidate>
        ${fields}
        ${errorFirst ? "" : html`<div class="form-error" role="alert" hidden></div>`}
      </form>
      <footer>
        ${cancel ? html`<button type="button" class="btn" data-variant="outline" data-cancel>Cancel</button>` : ""}
        <button type="submit" class="btn" ${danger ? raw('data-variant="destructive"') : ""} form="${id}">${submit}</button>
      </footer>
      <button type="button" class="btn dialog-close" data-variant="ghost" data-size="icon-sm" data-cancel aria-label="Close">${raw(icon("x"))}</button>
    </div>
  </dialog>`);
  document.body.append(dialog);
  const formElement = $("form", dialog);
  const error = $(errorFirst ? ".form-alert" : ".form-error", dialog);
  const showError = (message) => {
    error.hidden = message === null;
    if (message === null) return;
    if (errorFirst) render(error, alertBox("error", message, { title: "Error" }));
    else error.textContent = message;
  };
  const button = $("button[type=submit]", dialog);
  // A confirm with no fields: no empty band, and Enter confirms.
  const empty = !formElement.querySelector(":scope > :not(.form-error)");
  formElement.toggleAttribute("data-empty", empty);
  init(dialog, showError);

  return new Promise((resolve) => {
    let result = null;
    dialog.addEventListener("close", () => {
      dialog.remove();
      resolve(result);
    });
    for (const close of dialog.querySelectorAll("[data-cancel]")) {
      close.addEventListener("click", () => dialog.close());
    }
    formElement.addEventListener("submit", async (event) => {
      event.preventDefault();
      button.disabled = true;
      error.hidden = true;
      try {
        if (!(await check())) return;
        result = await save(Object.fromEntries(new FormData(formElement)));
        dialog.close();
      } catch (e) {
        showError(messageOf(e));
      } finally {
        button.disabled = false;
      }
    });
    dialog.showModal();
    const first = dialog.querySelector("input:not([type=hidden]), select, textarea");
    if (!first) {
      button.focus();
      return;
    }
    first.focus();
    // In a one-line field, typing replaces what is there; a longer text is not selected,
    // where one key would wipe it.
    if (first.value && first.matches("input")) first.select();
  });
}
