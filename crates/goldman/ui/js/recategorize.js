// Re-categorizing: the dialog that runs the rules and Jev again over the categories chosen
// automatically (what `goldman reclassify` does), and the prompt that offers it after the
// categories change. Every entry point uses this one.

import { api } from "./tauri.js";
import { $, html, render, messageOf, toast } from "./dom.js";
import { form } from "./form.js";
import { fullDate } from "./format.js";

const plural = (n, one, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

/** The day `days` before today, as the server reads it: local time, `YYYY-MM-DD`. */
function daysAgo(days) {
  const day = new Date();
  day.setDate(day.getDate() - days);
  const two = (n) => String(n).padStart(2, "0");
  return `${day.getFullYear()}-${two(day.getMonth() + 1)}-${two(day.getDate())}`;
}

/** The request the dialog's fields describe; throws when the date is missing. */
function requestOf({ source, since, date }) {
  if (since === "date" && !date) throw new Error("Choose a date.");
  return {
    source: source || null,
    since: since === "date" ? date : since ? daysAgo(Number(since)) : null,
  };
}

/** What a preview says, in a sentence or two. */
function previewText(p) {
  if (!p.examined) return "There is nothing to re-categorize here.";
  const parts = [
    p.rule_changes && `rules would move ${p.rule_changes.toLocaleString()}`,
    p.rule_same && `${p.rule_same.toLocaleString()} stay where a rule put them`,
    p.classifier && `${p.classifier.toLocaleString()} go to Jev, which decides when you run it`,
    p.left && `${p.left.toLocaleString()} have no rule and there is no Jev to ask`,
  ].filter(Boolean);
  return `Looks at ${plural(p.examined, "transaction")}: ${parts.join("; ")}.`;
}

let running = false;

/** Opens the dialog, runs what it says, and shows what moved. */
export async function recategorize() {
  if (running) {
    toast("info", "Already re-categorizing", "Wait for it to finish.");
    return;
  }
  let asked = 0;
  const done = await form({
    title: "Re-categorize transactions",
    description: "Runs your rules and Jev again, with the categories as they are now.",
    fields: html`
      <div class="field">
        <label for="redo-source">Which categories to redo</label>
        <select class="select" id="redo-source" name="source">
          <option value="">Everything chosen by a rule or Jev</option>
          <option value="rule">Only what rules chose</option>
          <option value="jev">Only what Jev chose</option>
        </select>
      </div>
      <div class="field-row">
        <div class="field">
          <label for="redo-since">Transactions from</label>
          <select class="select" id="redo-since" name="since">
            <option value="">All time</option>
            <option value="30">The last 30 days</option>
            <option value="90">The last 90 days</option>
            <option value="date">A date…</option>
          </select>
        </div>
        <div class="field" id="redo-date-field" hidden>
          <label for="redo-date">Date</label>
          <input class="input" type="date" id="redo-date" name="date">
        </div>
      </div>
      <p class="redo-preview" id="redo-preview" aria-live="polite">Counting…</p>
      <p class="hint muted">Categories you chose by hand, and ones inherited from a pending transaction, are never changed.</p>`,
    submit: "Re-categorize",
    init: (dialog) => {
      const formElement = $("form", dialog);
      const note = $("#redo-preview", dialog);
      const preview = async () => {
        const mine = ++asked;
        const values = Object.fromEntries(new FormData(formElement));
        $("#redo-date-field", dialog).hidden = values.since !== "date";
        let text;
        try {
          text = previewText(await api("POST", "/classify/preview", requestOf(values)));
        } catch (e) {
          text = messageOf(e);
        }
        if (mine === asked) note.textContent = text;
      };
      formElement.addEventListener("change", preview);
      preview();
    },
    save: async (values) => {
      if (running) throw new Error("Already re-categorizing.");
      const request = requestOf(values);
      const button = document.querySelector(".form-dialog[open] button[type=submit]");
      const label = button?.textContent;
      if (button) button.textContent = "Re-categorizing…";
      running = true;
      try {
        const result = await api("POST", "/classify", request);
        announce(result);
        return result;
      } catch (e) {
        // The dialog may have been closed while this ran.
        toast("error", "Re-categorizing failed", messageOf(e));
        throw e;
      } finally {
        running = false;
        if (button) button.textContent = label;
      }
    },
  });
  if (done?.moves?.length) await showMoves(done);
}

/** The toast after a run. */
function announce({ examined, changed, waiting, alerts, summary }) {
  const sent = alerts?.subjects?.length ?? 0;
  // A server from before the counts sends only its summary line.
  if (examined === undefined) {
    toast("success", "Re-categorized", summary);
    return;
  }
  const lines = [`${plural(examined, "transaction")} examined.`];
  if (waiting) lines.push(`${waiting.toLocaleString()} still without a category.`);
  if (sent) lines.push(`${plural(sent, "budget alert")} sent.`);
  toast("success", changed ? `Moved ${plural(changed, "transaction")}` : "No category changed", lines.join(" "));
}

/** The first few changes: "name: old → new". */
function showMoves({ changed, moves }) {
  const name = (c) => c ?? "no category";
  const more = changed - moves.length;
  return form({
    title: `Moved ${plural(changed, "transaction")}`,
    fields: html`<ul class="redo-moves" tabindex="0">${moves.map((m) => html`<li>
        <span class="redo-name">${m.name}</span> <span class="muted small">${fullDate(m.date)}</span>
        <div class="small">${name(m.from)} → <strong>${name(m.to)}</strong></div></li>`)}</ul>
      ${more > 0 ? html`<p class="muted small">And ${more.toLocaleString()} more.</p>` : ""}`,
    submit: "Done",
    cancel: false,
    save: () => true,
  });
}

let timer = null;
let prompt = null;

/**
 * Offers the dialog after the categories changed: once for a burst of changes, and not
 * again while the last offer is still up. It never gets in the way of the edit.
 */
export function suggestRecategorize() {
  clearTimeout(timer);
  timer = setTimeout(() => {
    if (running || (prompt?.isConnected && prompt.getAttribute("aria-hidden") !== "true")) return;
    prompt = toast("info", "Categories changed", "Re-categorize transactions to match?", 15000, {
      label: "Re-categorize…",
      run: () => recategorize(),
    });
  }, 1500);
}
