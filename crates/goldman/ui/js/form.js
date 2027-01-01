// A dialog with a small form (a cap, a date range): Basecoat's dialog, built for each
// use and removed when it closes. The save runs while the dialog stays open, so a
// refusal from the server is shown in it and the user can correct what they typed.

import { $, element, html, raw, render, messageOf } from "./dom.js";
import { alertBox } from "./alert.js";
import { icon } from "./icons.js";

let count = 0;

class Kept {
  constructor(value) {
    this.value = value;
  }
}

/**
 * What `save` returns to leave the dialog open on what it now shows, finished: it can't
 * be submitted again, and closing it resolves with `value`.
 */
export const keepOpen = (value) => new Kept(value);

/** The inputs a person types in. */
const TYPED = "input:not([type=hidden], [type=checkbox], [type=radio]), textarea";

/** Adds `id` to what describes `input`, or takes it away, keeping the rest. */
function describe(input, id, on) {
  const ids = (input.getAttribute("aria-describedby") ?? "").split(" ").filter((x) => x && x !== id);
  if (on) ids.push(id);
  if (ids.length) input.setAttribute("aria-describedby", ids.join(" "));
  else input.removeAttribute("aria-describedby");
}

/** A field's name: its label, else its accessible name. */
const nameOf = (input) => input.getAttribute("aria-label")
  ?? input.labels?.[0]?.textContent.trim() ?? input.name;

/** Whether `error`, from the bridge, is about what was sent to it. */
export const refusal = (error) => error?.kind === "invalid"
  || (error?.kind === "api" && [400, 409, 422].includes(error.status));

/** What is said of required fields left empty, by their names. */
export function missing(names) {
  const list = names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names.at(-1)}` : names[0];
  return `Give a value for ${list}.`;
}

/**
 * Shows a form. `fields` is markup (from html``) of the form's fields; `save(values)`
 * gets the form's values by name and may throw to keep the dialog open with the
 * message, which is tied to the form's field where only one is typed in. A `required`
 * field left empty is named there too, before `save`. `danger` styles the submit button
 * as destructive. With `errorFirst`, that message is a red "Error" box directly under
 * the title, above the fields and outside the part that scrolls; without it, it follows
 * the fields. A form with no inputs
 * (a confirm, or one whose body only shows data) focuses its submit button, so Enter
 * submits. Resolves with what `save` returned, or null when cancelled.
 *
 * `init(dialog, showError, setReady)` wires up the fields: `showError(message)` shows a
 * failed request of theirs where a failed save shows, `showError(null)` takes it away,
 * and `setReady(false)` keeps the submit button off until `setReady(true)`.
 * `check()`, run before `save`, returns false to keep the dialog open without a message,
 * for a form that says what is wrong beside its fields.
 *
 * `cancel` is false for no cancel button, or its label. With `preferCancel` it is the main
 * choice: last, filled, and focused. With `confirmWord` an input follows the fields and
 * the submit button is off until that word is typed in it. With `holdOpen` the dialog
 * can't be closed while `save` runs, for a change that happens whether or not it is seen.
 */
export function form({ title, description = "", fields, submit = "Save", cancel = true, preferCancel = false, confirmWord = "", holdOpen = false, danger = false, errorFirst = false, save, init = () => {}, check = () => true }) {
  const id = `form-${++count}`;
  const cancelButton = cancel ? html`<button type="button" class="btn" ${preferCancel ? "" : raw('data-variant="outline"')} data-cancel>${cancel === true ? "Cancel" : cancel}</button>` : "";
  const submitButton = html`<button type="submit" class="btn" ${danger ? raw('data-variant="destructive"') : ""} form="${id}">${submit}</button>`;
  const confirmField = confirmWord ? html`<div role="group" class="field confirm-field">
    <label for="${id}-confirm"><span>Type <code>${confirmWord}</code> to confirm</span></label>
    <input class="input mono" id="${id}-confirm" name="confirm" autocomplete="off" autocapitalize="off" spellcheck="false">
  </div>` : "";
  const dialog = element(html`<dialog class="dialog form-dialog" aria-labelledby="${id}-title">
    <div>
      <header>
        <h2 id="${id}-title">${title}</h2>
        ${errorFirst ? html`<div class="form-alert" id="${id}-error" hidden></div>` : ""}
        ${description ? html`<p>${description}</p>` : ""}
      </header>
      <form id="${id}" class="form-fields" novalidate>
        ${fields}
        ${confirmField}
        ${errorFirst ? "" : html`<div class="form-error" id="${id}-error" role="alert" hidden></div>`}
      </form>
      <div class="announcer sr-only" aria-live="polite"></div>
      <footer>
        ${preferCancel ? [submitButton, cancelButton] : [cancelButton, submitButton]}
      </footer>
      <button type="button" class="btn dialog-close" data-variant="ghost" data-size="icon-sm" data-cancel aria-label="Close">${raw(icon("x"))}</button>
    </div>
  </dialog>`);
  document.body.append(dialog);
  const formElement = $("form", dialog);
  const error = $(errorFirst ? ".form-alert" : ".form-error", dialog);
  // The fields the error box is about: marked wrong, and described by it.
  let marked = [];
  const mark = (inputs) => {
    for (const input of marked) {
      input.removeAttribute("aria-invalid");
      describe(input, `${id}-error`, false);
    }
    marked = inputs;
    for (const input of marked) {
      input.setAttribute("aria-invalid", "true");
      describe(input, `${id}-error`, true);
    }
  };
  // A refusal from the server is about the one field typed in, where there is only one.
  const only = () => {
    const typed = [...formElement.querySelectorAll(TYPED)].filter((input) => input.name !== "confirm");
    return typed.length === 1 ? typed : [];
  };
  const showError = (message, fields = only()) => {
    mark(message === null ? [] : fields);
    error.hidden = message === null;
    if (message === null) return;
    if (errorFirst) render(error, alertBox("error", message, { title: "Error" }));
    else error.textContent = message;
  };
  const button = $("button[type=submit]", dialog);
  const confirmInput = confirmWord ? $(`#${id}-confirm`, dialog) : null;
  const unconfirmed = () => Boolean(confirmInput) && confirmInput.value.trim() !== confirmWord;
  let saving = false;
  let ready = true;
  let finished = false;
  const enable = () => {
    button.disabled = saving || !ready || unconfirmed();
  };
  const setReady = (on) => {
    ready = on;
    enable();
  };
  enable();
  confirmInput?.addEventListener("input", enable);
  // A confirm with no fields: no empty band, and Enter confirms.
  const empty = !formElement.querySelector(":scope > :not(.form-error)");
  formElement.toggleAttribute("data-empty", empty);
  init(dialog, showError, setReady);

  return new Promise((resolve) => {
    let result = null;
    dialog.addEventListener("close", () => {
      dialog.remove();
      resolve(result);
    });
    const closers = dialog.querySelectorAll("[data-cancel]");
    for (const close of closers) {
      close.addEventListener("click", () => dialog.close());
    }
    dialog.addEventListener("cancel", (e) => {
      if (holdOpen && saving) e.preventDefault(); // Escape
    });
    const busy = (on) => {
      saving = on;
      enable();
      if (holdOpen) for (const close of closers) close.disabled = on;
    };
    formElement.addEventListener("submit", async (event) => {
      event.preventDefault();
      if (saving || finished || !ready || unconfirmed()) return;
      busy(true);
      showError(null);
      try {
        if (!(await check())) return;
        const empty = [...formElement.querySelectorAll("[required]")].filter((input) => !input.disabled
          && !input.closest("[hidden]") && !input.value.trim());
        if (empty.length) {
          showError(missing(empty.map(nameOf)), empty);
          empty[0].focus();
          return;
        }
        const value = await save(Object.fromEntries(new FormData(formElement)));
        finished = value instanceof Kept;
        result = finished ? value.value : value;
        if (!finished) dialog.close();
      } catch (e) {
        // Only a refusal of what was typed marks the field, not a server that can't be reached.
        showError(messageOf(e), refusal(e) ? only() : []);
      } finally {
        busy(false);
      }
    });
    dialog.showModal();
    const first = dialog.querySelector("input:not([type=hidden]), select, textarea");
    if (!first) {
      (preferCancel ? $("footer [data-cancel]", dialog) : button).focus();
      return;
    }
    first.focus();
    // In a one-line field, typing replaces what is there; a longer text is not selected,
    // where one key would wipe it.
    if (first.value && first.matches("input")) first.select();
  });
}
