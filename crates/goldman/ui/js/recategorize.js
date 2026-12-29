// Re-categorizing: the dialog that runs the rules and Jev again over the categories chosen
// automatically (what `goldman reclassify` does), and the prompt that offers it after the
// categories change. Every entry point uses this one.

import { api } from "./tauri.js";
import { $, html, raw, render, messageOf, toast } from "./dom.js";
import { spinner } from "./spinner.js";
import { icon } from "./icons.js";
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
function requestOf({ source, since, date }, ids) {
  if (ids) return { source: source || null, ids };
  if (since === "date" && !date) throw new Error("Choose a date.");
  return {
    source: source || null,
    since: since === "date" ? date : since ? daysAgo(Number(since)) : null,
  };
}

/** What a preview says, in a sentence or two; `selected` is how many rows were chosen. */
function previewText(p, selected) {
  const kept = selected === undefined ? 0 : selected - p.examined;
  const stay = kept > 0
    ? ` ${kept.toLocaleString()} of the selected ${kept === 1 ? "stays" : "stay"} as is: chosen by hand, inherited, not this source, or covered by linked purchases.`
    : "";
  if (!p.examined) return `There is nothing to re-categorize here.${stay}`;
  const parts = [
    p.rule_changes && `rules would move ${p.rule_changes.toLocaleString()}`,
    p.rule_same && `${p.rule_same.toLocaleString()} ${p.rule_same === 1 ? "stays" : "stay"} where a rule put ${p.rule_same === 1 ? "it" : "them"}`,
    p.classifier && `${p.classifier.toLocaleString()} go to the decision model, which decides when you run it`,
    p.left && `${p.left.toLocaleString()} have no rule and there is no decision model to ask`,
  ].filter(Boolean);
  return `Looks at ${plural(p.examined, "transaction")}: ${parts.join("; ")}.${stay}`;
}

let running = false;

const STAGES = {
  collecting: "Finding the transactions…",
  classifying: "Re-categorizing…",
  saving: "Saving the categories…",
  alerts: "Checking budget alerts…",
};

/** 75 → "1 min 15 s". */
function duration(seconds) {
  const s = Math.round(seconds);
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${s % 60} s`;
}

/** What the panel shows for the server's progress `p` (null before the first answer). */
function progressView(p, elapsed, waited, note) {
  const counting = p?.stage === "classifying" && p.total > 0;
  const left = counting && p.done > 2 && p.done < p.total ? (elapsed / p.done) * (p.total - p.done) : null;
  const stat = (label, value) => html`<div><dt>${label}</dt><dd>${value.toLocaleString()}</dd></div>`;
  return html`
    <p class="redo-stage">${spinner()} ${p ? STAGES[p.stage] ?? p.stage : note}</p>
    ${counting ? html`<progress max="${p.total}" value="${p.done}" aria-label="Transactions done"></progress>`
      : html`<progress aria-label="Working"></progress>`}
    <p class="redo-count">${p?.total ? html`<span>${p.done.toLocaleString()} of ${p.total.toLocaleString()} (${Math.floor((p.done / p.total) * 100)}%)</span>` : html`<span></span>`}
      <span class="muted">${duration(elapsed)} elapsed${left === null ? "" : `, about ${duration(left)} left`}</span></p>
    ${p?.total ? html`<dl class="redo-stats">${stat("By a rule", p.rule)}${stat("By decision model", p.jev)}${stat("Decision model failed", p.failed)}</dl>` : ""}
    ${p?.current ? html`<p class="small muted redo-current">${p.in_flight > 1 ? `Asking the decision model about ${p.in_flight} at once, longest waiting: ` : "Now: "}${p.current}${waited >= 3 ? ` (no answer for ${duration(waited)})` : ""}</p>` : ""}
    ${p?.notice ? html`<p class="small redo-notice">${p.notice}.</p>` : ""}
    ${p?.last_error ? html`<p class="small redo-error">${p.last_error}. A transaction the decision model fails on keeps the category it has.</p>` : ""}`;
}

/**
 * Fills `panel` with the run's progress, asking the server twice a second, until
 * stopped. `gone` hears that the server says no run is left. Answers the stopper.
 */
function watchProgress(panel, gone = () => {}) {
  const started = Date.now();
  let p = null;
  let note = "Asking the server…";
  let offset = 0;
  let movedAt = Date.now();
  let stopped = false;
  let timer = null;
  const tick = async () => {
    try {
      const { progress } = await api("GET", "/classify/progress");
      if (stopped) return;
      if (progress) {
        if (progress.done !== p?.done || progress.stage !== p?.stage) movedAt = Date.now();
        offset = progress.elapsed - (Date.now() - started) / 1000;
        p = progress;
      } else if (p) {
        gone();
        return;
      }
    } catch (e) {
      // A server from before progress has no such route; the clock still runs.
      p = null;
      note = e?.status === 404 ? "Running. This server doesn't report progress; upgrade it to see it." : `Progress unavailable: ${messageOf(e)}`;
    }
    if (stopped) return;
    const seconds = (Date.now() - started) / 1000;
    render(panel, progressView(p, Math.max(0, seconds + offset), (Date.now() - movedAt) / 1000, note));
    timer = setTimeout(tick, 500);
  };
  render(panel, progressView(null, 0, 0, note));
  tick();
  return () => {
    stopped = true;
    clearTimeout(timer);
  };
}

/** The dialog for a run already going: its progress, until it ends. */
async function watchRunning() {
  let stop = () => {};
  await form({
    title: "Re-categorizing transactions",
    description: "You can close this; the run goes on, on the server.",
    fields: html`<div class="redo-progress" id="redo-progress" role="status"></div>`,
    submit: "Close",
    cancel: false,
    errorFirst: true,
    init: (dialog) => {
      const panel = $("#redo-progress", dialog);
      stop = watchProgress(panel, () => render(panel, html`<p>The run has finished.</p>`));
    },
    save: () => true,
  });
  stop();
}

/** The server's progress, or null when nothing runs (or it can't say). */
async function progressNow() {
  try {
    return (await api("GET", "/classify/progress")).progress;
  } catch {
    return null;
  }
}

/**
 * Opens the dialog, runs what it says, and shows what moved. With `ids`, only those
 * transactions.
 */
export async function recategorize({ ids } = {}) {
  const route = ids ? "/classify/selected" : "/classify";
  // Started here and closed, or from another device or the command line.
  if (running || await progressNow()) {
    await watchRunning();
    return;
  }
  let asked = 0;
  let stop = () => {};
  const done = await form({
    title: ids ? `Re-categorize ${plural(ids.length, "selected transaction")}` : "Re-categorize transactions",
    description: "Runs your rules and the decision model again, with the categories as they are now.",
    fields: html`
      <div class="redo-fields">
        <div class="field">
          <label for="redo-source">Which categories to redo</label>
          <select class="select" id="redo-source" name="source">
            <option value="">Everything chosen by a rule or the decision model</option>
            <option value="rule">Only what rules chose</option>
            <option value="jev">Only what the decision model chose</option>
          </select>
        </div>
        <div class="field-row" ${ids ? "hidden" : ""}>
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
        <p class="hint muted">Categories you chose by hand, and ones inherited from a pending transaction, are never changed.</p>
      </div>
      <div class="redo-progress" id="redo-progress" role="status" hidden></div>`,
    submit: "Re-categorize",
    errorFirst: true,
    init: (dialog) => {
      const formElement = $("form", dialog);
      const note = $("#redo-preview", dialog);
      const preview = async () => {
        const mine = ++asked;
        const values = Object.fromEntries(new FormData(formElement));
        $("#redo-date-field", dialog).hidden = values.since !== "date";
        let text;
        try {
          text = previewText(await api("POST", `${route}/preview`, requestOf(values, ids)), ids?.length);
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
      const request = requestOf(values, ids);
      const dialog = document.querySelector(".form-dialog[open]");
      const panel = $("#redo-progress", dialog);
      const button = $("button[type=submit]", dialog);
      const close = $("footer [data-cancel]", dialog);
      const settings = (shown) => {
        $(".redo-fields", dialog).hidden = !shown;
        panel.hidden = shown;
        button.hidden = !shown;
        close.textContent = shown ? "Cancel" : "Close (keeps running)";
      };
      settings(false);
      running = true;
      stop = watchProgress(panel);
      try {
        const result = await api("POST", route, request);
        announce(result);
        return result;
      } catch (e) {
        // The dialog may have been closed while this ran.
        toast("error", "Re-categorizing failed", messageOf(e));
        settings(true);
        throw e;
      } finally {
        running = false;
        stop();
      }
    },
  });
  stop();
  if (done?.moves?.length) await showMoves(done);
}

/** The toast after a run. */
function announce({ examined, changed, waiting, failed, alerts, summary }) {
  const sent = alerts?.subjects?.length ?? 0;
  // A server from before the counts sends only its summary line.
  if (examined === undefined) {
    toast("success", "Re-categorized", summary);
    return;
  }
  const lines = [`${plural(examined, "transaction")} examined.`];
  if (failed) lines.push(`The decision model failed on ${failed.toLocaleString()}; run it again to retry.`);
  if (waiting) lines.push(`${waiting.toLocaleString()} still without a category.`);
  if (sent) lines.push(`${plural(sent, "budget alert")} sent.`);
  toast(failed ? "warning" : "success", changed ? `Moved ${plural(changed, "transaction")}` : "No category changed", lines.join(" "), failed ? 12000 : undefined);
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
    errorFirst: true,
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
