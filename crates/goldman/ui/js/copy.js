// Copying a value or a command: the small button beside it, the block that shows a
// command with its button, and the toast that says whether it worked.

import { html, raw, messageOf, toast } from "./dom.js";
import { icon } from "./icons.js";

/** Puts `value` on the clipboard and says so; `what` names it in the toast. */
export async function copyText(value, what) {
  try {
    await navigator.clipboard.writeText(value);
    toast("success", `${what} copied`);
  } catch (e) {
    toast("error", "Not copied", messageOf(e));
  }
}

/** A button that copies `value`. It needs `onCopyClick` on something around it. */
export function copyButton(value, what) {
  const label = `Copy the ${what.toLowerCase()}`;
  return html`<button type="button" class="btn copy-button" data-variant="ghost" data-size="icon-xs"
    data-copy="${value}" data-what="${what}" data-focus="copy:${what}" title="${label}" aria-label="${label}">${raw(icon("copy"))}</button>`;
}

/** A command to run elsewhere, with its copy button. */
export function commandBlock(command) {
  return html`<div class="command-block"><code>${command}</code>${copyButton(command, "Command")}</div>`;
}

/** Copies when a click lands on one of `copyButton`'s buttons. */
export function onCopyClick(event) {
  const button = event.target.closest("[data-copy]");
  if (button) copyText(button.dataset.copy, button.dataset.what);
}
