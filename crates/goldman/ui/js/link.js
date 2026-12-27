// The Link window: opens Plaid Link with the session's token and hands what it
// reports to the Rust side, which saves it (src/ui/link.rs). When the session ends,
// the Rust side closes this window and tells the main one.

import { invoke } from "./tauri.js";
import { $, html, raw, render, messageOf } from "./dom.js";
import { spinner } from "./spinner.js";
import { icon } from "./icons.js";
import { setAutoHours, setTheme } from "./theme.js";

/** Plaid's script: Plaid requires it to come from its CDN, never bundled. */
const PLAID_SCRIPT = "https://cdn.plaid.com/link/v2/stable/link-initialize.js";

const root = $("#link");

/** Loads Plaid's script, after tauri.js's listeners, so its failures reach the log. */
function loadPlaid() {
  return new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = PLAID_SCRIPT;
    script.addEventListener("load", resolve);
    script.addEventListener("error", () => reject(new Error(
      "Plaid's script did not load. Check this computer's internet connection and try again.")));
    document.head.append(script);
  });
}

function busy(text) {
  render(root, html`<div class="loading" role="status">${spinner()} ${text}</div>`);
}

/** Something failed: say what, and close (the main window hears it too). */
function failed(error) {
  const message = messageOf(error);
  render(root, html`<div class="empty-state failure" role="alert">
    ${raw(icon("circle-alert"))}
    <h2>Link did not finish</h2>
    <p>${message}</p>
    <button type="button" class="btn" data-variant="outline" id="close">Close</button>
  </div>`);
  const close = $("#close");
  close.addEventListener("click", () => invoke("link_exited", { error: { error_message: message } }));
  close.focus();
}

/** The next step the Rust side asks for; `done` needs nothing (it closes this window). */
function next(step) {
  if (step.step === "ask") ask(step);
  else if (step.step === "reopen") open(step.token, true);
}

/** Opens Plaid Link. */
function open(token, fixing) {
  if (typeof window.Plaid === "undefined") {
    failed("Plaid's script loaded but did not start; see the log.");
    return;
  }
  busy(fixing ? "Opening Plaid Link to fix the login…" : "Opening Plaid Link…");
  window.Plaid.create({
    token,
    onSuccess: (publicToken, metadata) => {
      busy("Saving the link…");
      invoke("link_succeeded", { publicToken, metadata }).then(next).catch(failed);
    },
    onExit: (error) => {
      invoke("link_exited", { error: error ?? null }).catch(failed);
    },
  }).open();
}

/** The new link may hold the same accounts as a linked Item: replace it, fix it, or cancel. */
function ask({ institution_name: name }) {
  render(root, html`<section class="card link-ask">
    <header>
      <h2>${name ?? "This institution"} is already linked</h2>
      <p>Some of the accounts you chose may already come from it. Plaid recommends fixing the existing link instead of linking the same accounts twice. Replacing links the new one and removes the old one.</p>
    </header>
    <footer>
      <button type="button" class="btn" data-choice="fix">Fix the existing link</button>
      <button type="button" class="btn" data-variant="outline" data-choice="replace">Replace it</button>
      <button type="button" class="btn" data-variant="ghost" data-choice="cancel">Cancel</button>
    </footer>
  </section>`);
  for (const button of root.querySelectorAll("[data-choice]")) {
    button.addEventListener("click", () => {
      busy(button.dataset.choice === "fix" ? "Getting ready to fix the login…" : "Saving…");
      invoke("link_choose", { choice: button.dataset.choice }).then(next).catch(failed);
    });
  }
  $("[data-choice=fix]", root).focus();
}

busy("Loading Plaid…");
const started = invoke("link_start").then((start) => {
  setAutoHours(start.auto_hours);
  setTheme(start.theme);
  return start;
});
Promise.all([started, loadPlaid()])
  .then(([{ token, fixing }]) => open(token, Boolean(fixing)))
  .catch(failed);
