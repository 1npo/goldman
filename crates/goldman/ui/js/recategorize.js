// Re-categorizing: the dialog that runs the rules, the decision model, or both again over
// the categories chosen automatically (what `goldman reclassify` does), and the prompt
// that offers it after the categories change. Every entry point uses this one.

import { api } from "./tauri.js";
import { $, html, render, messageOf, toast } from "./dom.js";
import { form, keepOpen } from "./form.js";
import { alertBox } from "./alert.js";
import { compactTable, resultTable, statTiles } from "./results.js";
import { fullDate } from "./format.js";

const plural = (n, one, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

const TITLES = {
  running: "Re-categorizing transactions",
  complete: "Re-categorization complete",
};

/** The day `days` before today, as the server reads it: local time, `YYYY-MM-DD`. */
function daysAgo(days) {
  const day = new Date();
  day.setDate(day.getDate() - days);
  const two = (n) => String(n).padStart(2, "0");
  return `${day.getFullYear()}-${two(day.getMonth() + 1)}-${two(day.getDate())}`;
}

/** The request the dialog's fields describe. With `ids` there is no date range. */
function requestOf({ method, source, range, start, end }, ids) {
  const request = { method, source: source || null };
  if (ids) return { ...request, ids };
  if (range === "custom") return { ...request, since: start || null, until: end || null };
  return { ...request, since: range ? daysAgo(Number(range)) : null, until: null };
}

/**
 * One of the Custom dates. Left empty it means any day, which it says itself: WebKitGTK
 * draws today's date in an empty date field.
 */
const dateField = (name, label) => html`
  <div class="field">
    <label for="redo-${name}">${label}</label>
    <div class="redo-date" data-empty>
      <input class="input" type="date" id="redo-${name}" name="${name}" aria-describedby="redo-${name}-error">
      <span aria-hidden="true">Any</span>
    </div>
    <p class="field-error" id="redo-${name}-error" role="alert" hidden></p>
  </div>`;

/**
 * Says beside each date what is wrong with it, and answers whether either can't be used.
 * A date typed in part reads as empty, which would mean "any": it is refused instead.
 */
function checkDates(dialog, custom) {
  const start = $("#redo-start", dialog);
  const end = $("#redo-end", dialog);
  const partial = (input) => (input.validity.badInput ? "Incomplete date" : "");
  const backwards = start.value && end.value && end.value < start.value;
  const problems = [
    [start, custom ? partial(start) : ""],
    [end, custom ? partial(end) || (backwards ? "Before the start date" : "") : ""],
  ];
  for (const [input, problem] of problems) {
    const shown = $(`#${input.id}-error`, dialog);
    shown.textContent = problem;
    shown.hidden = !problem;
    input.toggleAttribute("aria-invalid", Boolean(problem));
    input.parentElement.toggleAttribute("data-empty", !input.value && !input.validity.badInput);
  }
  return problems.some(([, problem]) => problem);
}

/** A table of `[label, count]` rows. */
const countTable = (caption, rows) => compactTable({
  caption,
  header: false,
  columns: [
    { cell: ([label]) => label },
    { num: true, cell: ([, count]) => count.toLocaleString() },
  ],
  rows,
});

/** What a preview counted, as the box of what will change and the one of what won't. */
function changesView(p, method) {
  const will = [
    ["Moved by a rule", p.rule_changes],
    ["Unchanged by a rule", p.rule_same],
    ["Asked of the decision model", p.classifier],
    [method === "rules" ? "Left alone, no matching rule" : "Left alone, no decision model", p.left],
  ].filter(([, count]) => count);
  const wont = [
    ["Chosen by hand", p.by_hand],
    ["Inherited", p.inherited],
  ].filter(([, count]) => count);
  return html`
    ${alertBox("warning", countTable("What will change", [["Transactions included", p.examined], ...will]), { title: "What will change" })}
    ${wont.length ? alertBox("notice", countTable("What will not change", wont), { title: "What will not change" }) : ""}`;
}

let running = false;
/** The request of the run this window has going, until it answers. */
let started = null;

/** 75 → "1 min 15 s". */
function duration(seconds) {
  const s = Math.round(seconds);
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${s % 60} s`;
}

/** The bar, the count and the time, and the totals. `p` is null before the first answer. */
function countsView(p, elapsed, { left = null, complete = false } = {}) {
  const counting = complete || (p?.stage === "classifying" && p.total > 0);
  const share = p?.total ? p.done / p.total : 1;
  const count = p && (complete || p.total) ? `${p.done.toLocaleString()} of ${p.total.toLocaleString()} (${Math.floor(share * 100)}%)` : "";
  return html`
    ${counting ? html`<progress max="${p?.total || 1}" value="${p?.total ? p.done : 1}" aria-label="Transactions done"></progress>`
      : html`<progress aria-label="Working"></progress>`}
    <p class="redo-count"><span>${count}</span>
      <span class="muted">${duration(elapsed)} elapsed${left === null ? "" : `, about ${duration(left)} left`}</span></p>
    ${p && (complete || p.total) ? statTiles([
      { label: "By a rule", value: p.rule },
      { label: "By decision model", value: p.jev },
      { label: "Decision model failed", value: p.failed },
    ]) : ""}`;
}

/** What the panel shows while the run with the server's progress `p` goes. */
function runningView(p, elapsed, waited) {
  const counting = p?.stage === "classifying" && p.total > 0;
  const left = counting && p.done > 2 && p.done < p.total ? (elapsed / p.done) * (p.total - p.done) : null;
  return html`
    ${alertBox("notice", "Keeps running on the server after closing this dialog")}
    ${countsView(p, elapsed, { left })}
    ${p?.current ? resultTable({
      caption: "What the decision model is being asked",
      className: "redo-asking",
      columns: [
        { label: "Asking", cell: (r) => Math.max(1, r.in_flight).toLocaleString() },
        { label: "Longest waiting", cell: (r) => r.current },
        { label: "For", num: true, cell: () => duration(waited) },
      ],
      rows: [p],
    }) : ""}
    ${p?.notice ? html`<p class="small redo-notice">${p.notice}.</p>` : ""}`;
}

/** Turns the panel into the finished run's: the full bar and the final counts. */
function complete(dialog, panel, last, showError) {
  $("h2", dialog).textContent = TITLES.complete;
  showError(last?.last_error ?? null);
  panel.removeAttribute("data-running");
  render(panel, countsView(last, last?.elapsed ?? 0, { complete: true }));
}

/**
 * Fills `panel` with the run's progress, asking the server twice a second, until
 * stopped. Its errors go to `showError`. With `gone`, a server that says no run is left
 * ends the watch, and `gone` hears the last run's final counts. Answers the stopper.
 */
function watchProgress(panel, showError, gone) {
  const began = Date.now();
  let p = null;
  let offset = 0;
  let movedAt = Date.now();
  let stopped = false;
  let timer = null;
  let said = null;
  // Once for each new message: the box is announced whenever it is drawn.
  const say = (message) => {
    if (message === said) return;
    said = message;
    showError(message);
  };
  const tick = async () => {
    let unavailable = null;
    try {
      const { progress, last } = await api("GET", "/classify/progress");
      if (stopped) return;
      if (progress) {
        if (progress.done !== p?.done || progress.stage !== p?.stage) movedAt = Date.now();
        offset = progress.elapsed - (Date.now() - began) / 1000;
        p = progress;
      } else if (gone) {
        gone(last);
        return;
      }
    } catch (e) {
      unavailable = `Progress unavailable: ${messageOf(e)}`;
    }
    if (stopped) return;
    const seconds = (Date.now() - began) / 1000;
    say(unavailable ?? p?.last_error ?? null);
    render(panel, runningView(p, Math.max(0, seconds + offset), (Date.now() - movedAt) / 1000));
    timer = setTimeout(tick, 500);
  };
  panel.setAttribute("data-running", "");
  render(panel, runningView(null, 0, 0));
  tick();
  return () => {
    stopped = true;
    clearTimeout(timer);
  };
}

/**
 * The dialog for a run already going: its progress, then its final counts, until it is
 * closed. A run this window started is followed by what it moved.
 */
async function watchRunning() {
  const own = running ? started : null;
  let stop = () => {};
  let finished = false;
  await form({
    title: TITLES.running,
    fields: html`<div class="redo-progress" id="redo-progress" role="status"></div>`,
    submit: "Close",
    cancel: false,
    errorFirst: true,
    init: (dialog, showError) => {
      const panel = $("#redo-progress", dialog);
      stop = watchProgress(panel, showError, (last) => {
        finished = true;
        if (last) {
          complete(dialog, panel, last, showError);
          return;
        }
        // The server kept no counts: the run failed, or the server started again.
        showError("The run did not finish");
        panel.removeAttribute("data-running");
        panel.replaceChildren();
      });
    },
    save: () => true,
  });
  stop();
  if (!finished || !own) return;
  // A run that failed has already said so.
  const result = await own.catch(() => null);
  if (result?.moves?.length) await showMoves(result);
}

/** The server's progress, or null when nothing runs (or it can't say). */
async function progressNow() {
  try {
    return (await api("GET", "/classify/progress")).progress;
  } catch {
    return null;
  }
}

/** The finished run's counts, or null when the server can't say. */
async function lastCounts() {
  try {
    return (await api("GET", "/classify/progress")).last;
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
  let stop = () => {};
  // The key of the request the fields describe now, and the request whose counts show.
  let wanted;
  let previewed = null;
  let update = () => {};
  let fail = () => {};
  let showError = () => {};
  const done = await form({
    title: ids ? `Re-categorize ${plural(ids.length, "selected transaction")}` : "Re-categorize transactions",
    fields: html`
      <div class="redo-fields">
        <div class="field">
          <label for="redo-method">How to re-categorize</label>
          <select class="select" id="redo-method" name="method">
            <option value="both">Decision model and rules</option>
            <option value="model">Decision model only</option>
            <option value="rules">Rules only</option>
          </select>
        </div>
        <div class="field">
          <label for="redo-source">Which categories to redo</label>
          <select class="select" id="redo-source" name="source">
            <option value="">Everything chosen by a rule or the decision model</option>
            <option value="rule">Only what rules chose</option>
            <option value="jev">Only what the decision model chose</option>
          </select>
        </div>
        <div class="field" ${ids ? "hidden" : ""}>
          <label for="redo-range">Transactions to include</label>
          <select class="select" id="redo-range" name="range">
            <option value="">All time</option>
            <option value="30">The last 30 days</option>
            <option value="90">The last 90 days</option>
            <option value="custom">Custom</option>
          </select>
        </div>
        <div class="field-row" id="redo-custom" hidden>
          ${dateField("start", "Start date")}
          ${dateField("end", "End date")}
        </div>
        <div class="redo-changes" id="redo-changes" aria-live="polite"><p class="muted">Counting…</p></div>
      </div>
      <div class="redo-progress" id="redo-progress" role="status" hidden></div>`,
    submit: "Re-categorize",
    errorFirst: true,
    init: (dialog, show, setReady) => {
      showError = show;
      const formElement = $("form", dialog);
      const changes = $("#redo-changes", dialog);
      let failed = false;
      // Counts what the fields describe; the button is off until their counts show.
      update = async () => {
        const values = Object.fromEntries(new FormData(formElement));
        const custom = !ids && values.range === "custom";
        $("#redo-custom", dialog).hidden = !custom;
        const request = checkDates(dialog, custom) ? null : requestOf(values, ids);
        const key = JSON.stringify(request);
        if (key === wanted) return;
        wanted = key;
        previewed = null;
        setReady(false);
        changes.setAttribute("aria-busy", "true");
        let counts = null;
        let error = null;
        try {
          if (request) counts = await api("POST", `${route}/preview`, request);
        } catch (e) {
          error = messageOf(e);
        }
        if (key !== wanted) return;
        changes.removeAttribute("aria-busy");
        if (counts) render(changes, changesView(counts, request.method));
        else changes.replaceChildren();
        // Only what a preview put there is taken away: a failed run's message stays.
        if (error !== null || failed) showError(error);
        failed = error !== null;
        if (failed) wanted = undefined; // any change asks again
        if (counts) {
          previewed = request;
          setReady(true);
        }
      };
      fail = () => {
        wanted = undefined;
        update();
      };
      // A date typed in part may fire neither input nor change.
      for (const type of ["input", "change", "keyup", "focusout"]) formElement.addEventListener(type, update);
      update();
    },
    // The fields may have changed with no event, or the day turned over.
    check: () => {
      update();
      return previewed !== null;
    },
    save: async () => {
      if (running) throw new Error("Already re-categorizing.");
      // Exactly what was counted.
      const request = previewed;
      const dialog = document.querySelector(".form-dialog[open]");
      const panel = $("#redo-progress", dialog);
      const button = $("button[type=submit]", dialog);
      const close = $("footer [data-cancel]", dialog);
      const heading = $("h2", dialog);
      const title = heading.textContent;
      const settings = (shown) => {
        heading.textContent = shown ? title : TITLES.running;
        $(".redo-fields", dialog).hidden = !shown;
        panel.hidden = shown;
        button.hidden = !shown;
        close.textContent = shown ? "Cancel" : "Close";
        if (shown) close.setAttribute("data-variant", "outline");
        else close.removeAttribute("data-variant");
      };
      settings(false);
      close.focus();
      running = true;
      started = api("POST", route, request);
      stop = watchProgress(panel, showError);
      try {
        const result = await started;
        stop();
        announce(result);
        const last = dialog.open ? await lastCounts() : null;
        // Closed while this ran, or no counts to be had: there is nothing to keep open.
        if (!last) return result;
        complete(dialog, panel, last, showError);
        return keepOpen(result);
      } catch (e) {
        // The dialog may have been closed while this ran.
        toast("error", "Re-categorizing failed", messageOf(e));
        settings(true);
        fail();
        throw e;
      } finally {
        running = false;
        started = null;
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
