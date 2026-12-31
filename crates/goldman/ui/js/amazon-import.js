// The "Amazon orders" dialog, from the Transactions page's Import button: take a
// "Your Orders.zip" (dropped on the window or chosen), show what is in it, let the user
// choose the kinds and days, and import that. The Rust side reads the zip, holds what it
// read, and sends the server only the choice (src/ui/bridge/import.rs); the dialog gets a
// row per item, and amazon-data.js does the sums. One size through every step.

import { alertBox } from "./alert.js";
import {
  KINDS, bucketAt, buckets, dragged, headerName, isZip, place, preset, pressed, rangeProblem, selected, span,
  summary, ticks,
} from "./amazon-data.js";
import { $, $$, element, html, messageOf, raw, render } from "./dom.js";
import { cents, dayOf, fullDate, isDay, money } from "./format.js";
import { icon } from "./icons.js";
import { statTiles } from "./results.js";
import { spinner } from "./spinner.js";
import { heard, invoke, listen } from "./tauri.js";

/** The largest zip the app reads, as Rust has it: a larger one is never loaded. */
const LARGEST = 256 * 1024 * 1024;

const count = (n) => n.toLocaleString();

const monthName = new Intl.DateTimeFormat(undefined, { month: "short", timeZone: "UTC" });

/** Under the timeline. */
function axis(list, unit) {
  const months = unit === "month" && list.length <= 18;
  return ticks(list, unit).map((i) => html`<span data-left="${(i / list.length) * 100}">${months
    ? monthName.format(dayOf(list[i].start))
    : list[i].start.slice(0, 4)}</span>`);
}

/** The bars: what the import takes of each month or year, by kind, then what it leaves. */
function bars(list) {
  const total = (b) => b.counts.orders + b.counts.digital + b.counts.returns + b.out;
  const most = Math.max(1, ...list.map(total));
  return html`<svg viewBox="0 0 ${list.length} 100" preserveAspectRatio="none" aria-hidden="true">${list.map((b, i) => {
    // A month with little in it still shows.
    const scale = total(b) ? Math.max(total(b) / most * 100, 2) / total(b) : 0;
    let y = 100;
    return [...KINDS.map(([kind]) => [kind, b.counts[kind]]), ["out", b.out]].filter(([, n]) => n).map(([kind, n]) => {
      y -= n * scale;
      return html`<rect class="bar" data-kind="${kind}" x="${i + 0.08}" width="0.84" y="${y}" height="${n * scale}"></rect>`;
    });
  })}</svg>`;
}

/**
 * Opens the dialog, and resolves when it closes. `imported()` runs when the server has
 * taken an import, while the dialog still shows what it did.
 */
export function amazonImport({ imported }) {
  // The palette opens over the dialog, and a second one would share what the app holds.
  if ($(".import-dialog[open]")) return Promise.resolve();
  const dialog = element(html`<dialog class="dialog import-dialog" aria-labelledby="import-title">
    <div>
      <header>
        <h2 id="import-title">Amazon orders</h2>
        <div class="import-file" hidden>
          <span class="chip">${raw(icon("receipt-text"))}<span class="import-name"></span></span>
          <button type="button" class="btn" data-variant="link" data-size="sm" data-change>Change file</button>
        </div>
      </header>
      <div class="import-alert" hidden></div>
      <section class="import-body"></section>
      <footer></footer>
      <button type="button" class="btn dialog-close" data-variant="ghost" data-size="icon-sm" data-close aria-label="Close">${raw(icon("x"))}</button>
    </div>
  </dialog>`);
  document.body.append(dialog);
  const body = $(".import-body", dialog);
  const footer = $("footer", dialog);

  let step = "drop";
  let turn = 0; // goes up with each read and import, so that a late answer is ignored
  let name = "";
  let data = null; // {rows, skipped, since}
  let choice = null; // {kinds, from, to, unit}
  let failed = false; // the last import brought no result
  let rangeShown = false; // the alert is about the days

  const showError = (message) => {
    rangeShown = false;
    const box = $(".import-alert", dialog);
    box.hidden = message === null;
    render(box, message === null ? html`` : alertBox("error", message, { title: "Error" }));
  };

  const cancel = html`<button type="button" class="btn" data-variant="outline" data-close>Cancel</button>`;

  /** Draws `next`, and puts the focus where it starts. */
  const show = (next) => {
    step = next;
    body.dataset.step = step;
    $(".import-file", dialog).hidden = step !== "choose";
    $(".import-name", dialog).textContent = name;
    if (step === "drop") drawDrop();
    else if (step === "choose") drawChoose();
    else {
      render(body, html`<div class="import-wait" role="status" aria-label="${step === "reading" ? "Reading the file" : "Importing"}">${spinner(true)}</div>`);
      render(footer, cancel);
      $("[data-close]", footer).focus();
    }
  };

  const drawDrop = () => {
    render(body, html`<div class="import-drop">
      ${raw(icon("upload"))}
      <strong>Drop Your Orders.zip</strong>
      <button type="button" class="btn" data-variant="outline" data-choose>Choose file</button>
      <input type="file" accept=".zip" hidden>
    </div>`);
    render(footer, cancel);
    const input = $("input", body);
    $("[data-choose]", body).addEventListener("click", () => input.click());
    input.addEventListener("change", () => chosen(input));
    $("[data-choose]", body).focus();
  };

  const chosen = (input) => {
    const file = input.files[0];
    input.value = ""; // so that the same file, mended, can be chosen again
    if (!file) return;
    if (!isZip(file.name)) return showError(`${file.name} is not a .zip file.`);
    if (file.size > LARGEST) return showError(`${file.name} is larger than 256 MiB.`);
    read(async (current) => {
      const bytes = new Uint8Array(await file.arrayBuffer());
      // Closed while the file loaded: the app mustn't be given it to hold.
      return current() && invoke("amazon_read", bytes, { headers: { "x-file-name": headerName(file.name) } });
    });
  };

  const dropped = (names) => {
    if (names.length !== 1) return showError("Drop one file.");
    if (!isZip(names[0])) return showError(`${names[0]} is not a .zip file.`);
    read(() => invoke("amazon_read_dropped"));
  };

  const read = async (ask) => {
    const mine = ++turn;
    const current = () => mine === turn && dialog.open;
    showError(null);
    show("reading");
    try {
      const raw = await ask(current);
      if (!current()) return;
      const answer = heard(raw);
      data = answer;
      name = answer.name;
      choice = { kinds: new Set(KINDS.map(([kind]) => kind)), ...preset(data.rows, data.since), unit: choice?.unit ?? "month" };
      failed = false;
      show("choose");
    } catch (e) {
      if (!current()) return;
      show("drop");
      showError(messageOf(e));
    }
  };

  /** Says why the days pick nothing, or takes that back. */
  const checkRange = () => {
    const problem = rangeProblem(choice.from, choice.to);
    if (problem) {
      showError(problem);
      rangeShown = true;
    } else if (rangeShown) showError(null);
  };

  const drawChoose = () => {
    render(body, html`<div class="import-kinds">${KINDS.map(([kind, label]) => html`<label class="import-kind" data-kind="${kind}">
        <span class="import-kind-head"><span class="swatch" aria-hidden="true"></span><span id="import-kind-${kind}">${label}</span>
          <input type="checkbox" class="input" value="${kind}" aria-labelledby="import-kind-${kind}" ${choice.kinds.has(kind) ? raw("checked") : ""}></span>
        <dl>
          <div class="big"><dt>Items</dt><dd data-value="count"></dd></div>
          <div class="big"><dt>Total</dt><dd data-value="total"></dd></div>
          <div><dt>First</dt><dd data-value="first"></dd></div>
          <div><dt>Last</dt><dd data-value="last"></dd></div>
        </dl>
      </label>`)}</div>
      <p class="import-skipped">${raw(icon("triangle-alert"))}<span>Rows that can't be imported</span><strong>${count(data.skipped)}</strong></p>
      <div class="import-range">
        <label>From <input class="input mono" data-day="from" value="${choice.from}" placeholder="YYYY-MM-DD" autocomplete="off" spellcheck="false"></label>
        <label>To <input class="input mono" data-day="to" value="${choice.to}" placeholder="YYYY-MM-DD" autocomplete="off" spellcheck="false"></label>
        <div class="segmented" role="radiogroup" aria-label="Timeline">
          ${[["month", "Month"], ["year", "Year"]].map(([unit, label]) => html`<button type="button" role="radio" data-unit="${unit}">${label}</button>`)}
        </div>
      </div>
      <div class="import-timeline">
        <div class="import-plot">
          <div class="import-bars"></div>
          <div class="import-selection" aria-hidden="true"><i data-handle="from"></i><i data-handle="to"></i></div>
        </div>
        <div class="import-axis" aria-hidden="true"></div>
      </div>`);
    render(footer, html`<span class="import-selected">Selected <strong></strong> <span></span></span>
      ${cancel}<button type="button" class="btn" data-import>${failed ? "Retry" : "Import"}</button>`);

    for (const box of $$("input[type=checkbox]", body)) {
      box.addEventListener("change", () => {
        if (box.checked) choice.kinds.add(box.value);
        else choice.kinds.delete(box.value);
        update();
      });
    }
    for (const input of $$("[data-day]", body)) {
      input.addEventListener("input", () => {
        choice[input.dataset.day] = input.value.trim();
        input.removeAttribute("aria-invalid");
        update();
        if (rangeShown && !rangeProblem(choice.from, choice.to)) showError(null);
      });
      // Once the field is left, or Enter pressed: not while a day is half typed.
      input.addEventListener("change", () => {
        input.setAttribute("aria-invalid", String(!isDay(input.value.trim())));
        checkRange();
      });
    }
    for (const button of $$("[data-unit]", body)) {
      button.addEventListener("click", () => {
        choice.unit = button.dataset.unit;
        update();
      });
    }
    dragging($(".import-plot", body));
    $("[data-import]", footer).addEventListener("click", send);
    update();
    // An export older than every other transaction has From after To. One with nothing to
    // import has no days at all, and nothing is wrong with what the user typed.
    if (data.rows.length) checkRange();
    $("input[type=checkbox]", body).focus();
  };

  const list = () => buckets(data.rows, choice.unit, choice.kinds, choice.from, choice.to);

  /** Puts the choice on screen. The elements stay, so a drag goes on. */
  const update = () => {
    for (const [kind] of KINDS) {
      const card = $(`.import-kind[data-kind="${kind}"]`, body);
      const held = summary(data.rows, kind, choice.from, choice.to);
      const values = {
        count: count(held.count), total: money(cents(held.cents)), first: fullDate(held.first), last: fullDate(held.last),
      };
      for (const [key, value] of Object.entries(values)) $(`[data-value="${key}"]`, card).textContent = value;
    }
    for (const button of $$("[data-unit]", body)) {
      button.setAttribute("aria-checked", String(button.dataset.unit === choice.unit));
    }
    const shown = list();
    render($(".import-bars", body), bars(shown));
    render($(".import-axis", body), html`${axis(shown, choice.unit)}`);
    const at = place(shown, choice.from, choice.to);
    const selection = $(".import-selection", body);
    selection.hidden = !at;
    if (at) {
      selection.style.left = `${at.left * 100}%`;
      selection.style.width = `${(at.right - at.left) * 100}%`;
    }
    const n = selected(data.rows, choice.kinds, choice.from, choice.to);
    $(".import-selected strong", footer).textContent = count(n);
    $(".import-selected span", footer).textContent = n === 1 ? "item" : "items";
    $("[data-import]", footer).disabled = !n;
  };

  const setDays = ({ from = choice.from, to = choice.to }) => {
    Object.assign(choice, { from, to });
    for (const input of $$("[data-day]", body)) {
      input.value = choice[input.dataset.day];
      input.removeAttribute("aria-invalid");
    }
    update();
    if (rangeShown) checkRange();
  };

  /** Drag an end of the selected range, or all of it, or across the timeline for a new one. */
  const dragging = (plot) => {
    let drag = null;
    const under = (event) => {
      const box = plot.getBoundingClientRect();
      return bucketAt(list(), (event.clientX - box.left) / box.width);
    };
    const move = (event) => {
      const here = under(event);
      if (here === drag.start && !drag.moved) return; // a click changes no day
      drag.moved = true;
      setDays(dragged(list(), drag, here, span(data.rows)));
    };
    plot.addEventListener("pointerdown", (event) => {
      if (event.button !== 0 || !data.rows.length) return;
      event.preventDefault(); // no text selection, and so no text pointer
      plot.setPointerCapture(event.pointerId);
      const shown = list();
      const start = under(event);
      const handle = event.target.closest("[data-handle]")?.dataset.handle;
      drag = { ...pressed(shown, choice.from, choice.to, start, handle), moved: false };
      // A press outside the range takes that month or year at once.
      if (drag.part === "new" && !(drag.i <= start && start <= drag.j)) {
        drag.moved = true;
        setDays(dragged(shown, drag, start, span(data.rows)));
      }
    });
    plot.addEventListener("pointermove", (event) => {
      if (drag) move(event);
    });
    for (const end of ["pointerup", "pointercancel"]) {
      plot.addEventListener(end, () => {
        drag = null;
      });
    }
  };

  const send = async () => {
    const mine = ++turn;
    showError(null);
    show("importing");
    try {
      const report = heard(await invoke("amazon_import", {
        kinds: [...choice.kinds], from: choice.from, to: choice.to,
      }));
      imported();
      if (mine !== turn || !dialog.open) return;
      result(report);
    } catch (e) {
      if (mine !== turn || !dialog.open) return;
      failed = true;
      show("choose");
      showError(messageOf(e));
    }
  };

  const result = ({ applied, reconciled, waiting }) => {
    step = "result";
    body.dataset.step = step;
    const { lines, refunds } = applied;
    render(body, statTiles([
      { label: "Added", value: lines.added + refunds.added },
      { label: "Updated", value: lines.updated + refunds.updated },
      { label: "Unchanged", value: lines.unchanged + refunds.unchanged },
      { label: "Linked to card charges", value: reconciled?.linked.length ?? 0 },
      { label: "Waiting for review", value: waiting ?? 0 },
    ]));
    render(footer, html`<button type="button" class="btn" data-close>Done</button>`);
    $("[data-close]", footer).focus();
  };

  dialog.addEventListener("click", (e) => {
    if (e.target.closest("[data-close]")) dialog.close();
    else if (e.target.closest("[data-change]")) {
      showError(null);
      show("drop");
    }
  });

  // While the drop step shows, a file dropped anywhere on the window counts.
  const listening = listen("amazon-drag", ({ kind, names }) => {
    if (step !== "drop") return;
    $(".import-drop", body)?.toggleAttribute("data-over", kind === "enter");
    if (kind === "drop") dropped(names);
  });

  return new Promise((resolve) => {
    dialog.addEventListener("close", () => {
      listening.then((stop) => stop());
      // Also after a success, when there is nothing left to discard.
      invoke("amazon_discard");
      dialog.remove();
      resolve();
    });
    dialog.showModal();
    show("drop");
  });
}
