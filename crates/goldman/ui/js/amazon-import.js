// The "Amazon orders" dialog, from the Transactions page's Import button: take a
// "Your Orders.zip" (dropped on the window or chosen), show what is in it, let the user
// choose the kinds and days, and import that. The Rust side reads the zip, holds what it
// read, and sends the server only the choice (src/ui/bridge/import.rs); the dialog gets a
// row per item, and amazon-data.js does the sums. One size through every step.

import { alertBox } from "./alert.js";
import { dataTable, viewSwitch } from "./chart.js";
import {
  KINDS, bucketAt, buckets, ceiling, dragged, headerName, isZip, nudged, place, preset, pressed, rangeProblem,
  selected, span, summary, ticks,
} from "./amazon-data.js";
import { $, $$, announce, element, html, messageOf, raw, render } from "./dom.js";
import { cents, dayOf, fullDate, isDay, money } from "./format.js";
import { icon } from "./icons.js";
import { spinner } from "./spinner.js";
import { heard, invoke, listen } from "./tauri.js";

/** The largest zip the app reads, as Rust has it: a larger one is never loaded. */
const LARGEST = 256 * 1024 * 1024;

const count = (n) => n.toLocaleString();

const monthName = new Intl.DateTimeFormat(undefined, { month: "short", timeZone: "UTC" });
const monthAndYear = new Intl.DateTimeFormat(undefined, { month: "short", year: "numeric", timeZone: "UTC" });

/** Under the timeline. */
function axis(list, unit) {
  const months = unit === "month" && list.length <= 18;
  return ticks(list, unit).map(({ i, at }) => html`<span data-left="${at * 100}">${months
    ? monthName.format(dayOf(list[i].start))
    : list[i].start.slice(0, 4)}</span>`);
}

/** The fill over a kind's bars; orders are plain. */
const PATTERNS = { digital: "import-stripes", returns: "import-dots" };

/** A slider end's values for a screen reader: days since 1970, the day itself as text. */
export function sliderValues(day, all) {
  const at = (text) => String(dayOf(text).getTime() / 86400000);
  return {
    "aria-valuetext": day,
    ...(all && isDay(day) ? { "aria-valuemin": at(all.first), "aria-valuemax": at(all.last), "aria-valuenow": at(day) } : {}),
  };
}

/** A bar's segment, its top corners rounded when it is the top one. */
function segment(kind, x, y, width, height, top, pattern = null) {
  const r = top ? Math.min(4, width / 2, height) : 0;
  const d = `M${x} ${y + height}V${y + r}q0 ${-r} ${r} ${-r}h${width - 2 * r}q${r} 0 ${r} ${r}V${y + height}z`;
  return pattern
    ? html`<path d="${d}" fill="url(#${pattern})"></path>`
    : html`<path class="bar" data-kind="${kind}" d="${d}"></path>`;
}

/** The chart, in the plot's own pixels: the scale's lines, a grey bar for all each month or
 * year holds, and over it the ticked kinds, showing only inside the selected range (`at`,
 * from `place`). */
function bars(list, most, width, height, at) {
  const slot = width / list.length;
  const gap = Math.min(8, Math.max(1.5, slot * 0.15));
  const lines = [0, 0.5, 1].map((part) => {
    const y = Math.round(height * part) + (part < 1 ? 0.5 : -0.5);
    return html`<line class="grid" x1="0" x2="${width}" y1="${y}" y2="${y}"></line>`;
  });
  const grey = [];
  const lit = [];
  for (const [i, b] of list.entries()) {
    const parts = KINDS.map(([kind]) => [kind, b.counts[kind]]).filter(([, n]) => n);
    const total = parts.reduce((sum, [, n]) => sum + n, b.out);
    if (!total) continue;
    // A month with little in it still shows.
    const each = Math.max(total / most * height, 3) / total;
    const x = i * slot + gap / 2;
    grey.push(segment("out", x, height - total * each, slot - gap, total * each, true));
    let y = height;
    for (const [index, [kind, n]] of parts.entries()) {
      y -= n * each;
      const space = index && n * each > 2.5 ? 1 : 0; // a sliver between the segments
      const bar = [x, y, slot - gap, n * each - space, index === parts.length - 1];
      lit.push(segment(kind, ...bar));
      // Stripes or dots over it, so that the kinds don't differ by colour alone.
      if (PATTERNS[kind]) lit.push(segment(kind, ...bar, PATTERNS[kind]));
    }
  }
  const [left, right] = at ? [at.left * width, at.right * width] : [0, 0];
  return html`<svg viewBox="0 0 ${width} ${height}" aria-hidden="true">
    <defs>
      <pattern id="import-stripes" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect class="gap" width="2" height="6"></rect></pattern>
      <pattern id="import-dots" width="6" height="6" patternUnits="userSpaceOnUse"><circle class="gap" cx="3" cy="3" r="1.6"></circle></pattern>
    </defs>
    <clipPath id="import-lit"><rect x="${left}" y="0" width="${right - left}" height="${height}"></rect></clipPath>
    ${lines}${grey}<g clip-path="url(#import-lit)">${lit}</g></svg>`;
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
          <span class="import-name"></span>
          <button type="button" class="btn" data-variant="outline" data-size="sm" data-change>Change file</button>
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

  const showError = (message) => {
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
      announce(step === "reading" ? "Reading the file" : "Importing");
    }
  };

  const drawDrop = () => {
    render(body, html`<div class="import-drop">
      ${raw(icon("upload"))}
      <strong>Drop Your Orders.zip</strong>
      <button type="button" class="btn" data-choose>Choose file</button>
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

  /** Says beside the days why they pick nothing, or takes that back. */
  const checkRange = () => {
    $(".import-range-error", body).textContent = rangeProblem(choice.from, choice.to) ?? "";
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
        <span class="import-range-error" role="alert"></span>
        <div class="segmented" role="radiogroup" aria-label="Timeline">
          ${[["month", "Month"], ["year", "Year"]].map(([unit, label]) => html`<button type="button" role="radio" data-unit="${unit}">${label}</button>`)}
        </div>
      </div>
      <div class="import-values" hidden></div>
      <div class="import-timeline">
        <div class="import-scale" aria-hidden="true"></div>
        <div class="import-plot">
          <div class="import-bars" role="img" aria-label="Amazon items over time"></div>
          <div class="import-selection">
            <button type="button" data-handle="from" role="slider" aria-label="From"></button>
            <button type="button" data-handle="to" role="slider" aria-label="To"></button>
          </div>
        </div>
        <div class="import-axis" aria-hidden="true"></div>
        <div class="tooltip-card import-tip" aria-hidden="true" hidden></div>
      </div>`);
    render(footer, html`<span class="import-selected">Selected <strong></strong></span>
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
        if (!rangeProblem(choice.from, choice.to)) checkRange();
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
    const plot = $(".import-plot", body);
    $(".import-range", body).append(viewSwitch("amazon", (on) => {
      $(".import-values", body).hidden = !on;
      $(".import-timeline", body).hidden = on;
    }));
    dragging(plot);
    for (const handle of $$("[data-handle]", plot)) {
      handle.addEventListener("keydown", (event) => {
        const by = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1, PageDown: -30, PageUp: 30 }[event.key];
        if (!by) return;
        event.preventDefault();
        setDays(nudged(choice.from, choice.to, handle.dataset.handle, by, span(data.rows)));
      });
    }
    // The chart is drawn to its size: an alert above it, or the window, changes that.
    new ResizeObserver(() => step === "choose" && update()).observe(plot);
    $("[data-import]", footer).addEventListener("click", send);
    update();
    // An export older than every other transaction has From after To. One with nothing to
    // import has no days at all, and nothing is wrong with what the user typed.
    if (data.rows.length) checkRange();
    $("input[type=checkbox]", body).focus();
  };

  /** The months or years of the whole file, each with all that the ticked kinds hold. */
  const list = () => {
    const all = span(data.rows);
    return buckets(data.rows, choice.unit, choice.kinds, all?.first, all?.last);
  };

  /** What each month or year of the whole file holds, of every kind, as a table. */
  const values = () => {
    const all = span(data.rows);
    const every = new Set(KINDS.map(([kind]) => kind));
    const held = buckets(data.rows, choice.unit, every, all?.first, all?.last);
    const unit = choice.unit === "year" ? "Year" : "Month";
    return dataTable(`Amazon items by ${unit.toLowerCase()}`, [unit, ...KINDS.map(([, label]) => label)], held.map((b) => [
      choice.unit === "year" ? b.start.slice(0, 4) : monthAndYear.format(dayOf(b.start)),
      ...KINDS.map(([kind]) => count(b.counts[kind])),
    ]));
  };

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
    const n = selected(data.rows, choice.kinds, choice.from, choice.to);
    $(".import-selected strong", footer).textContent = `${count(n)} ${n === 1 ? "item" : "items"}`;
    $("[data-import]", footer).disabled = !n;
    render($(".import-values", body), values());
    const shown = list();
    const plot = $(".import-plot", body);
    // Shown as a table, the plot has no size; showing it again resizes it, which redraws.
    if (!plot.clientWidth) return;
    const most = ceiling(shown, choice.unit);
    const at = place(shown, choice.from, choice.to);
    render($(".import-bars", body), bars(shown, most, plot.clientWidth, plot.clientHeight, at));
    render($(".import-scale", body), html`${[most, most / 2, 0].map((n) => html`<span>${count(n)}</span>`)}`);
    for (const handle of $$("[data-handle]", plot)) {
      for (const [name, value] of Object.entries(sliderValues(choice[handle.dataset.handle], span(data.rows)))) {
        handle.setAttribute(name, value);
      }
    }
    render($(".import-axis", body), html`${axis(shown, choice.unit)}`);
    const selection = $(".import-selection", body);
    selection.hidden = !at;
    if (at) {
      selection.style.left = `${at.left * 100}%`;
      selection.style.width = `${(at.right - at.left) * 100}%`;
    }
  };

  const setDays = ({ from = choice.from, to = choice.to }) => {
    Object.assign(choice, { from, to });
    for (const input of $$("[data-day]", body)) {
      input.value = choice[input.dataset.day];
      input.removeAttribute("aria-invalid");
    }
    update();
    checkRange();
  };

  /** Closes the tip over the timeline; true if it showed. */
  const closeTip = () => {
    const tip = $(".import-tip", body);
    if (!tip || tip.hidden) return false;
    tip.hidden = true;
    return true;
  };

  // Esc closes the tip first, and only then the dialog.
  dialog.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && closeTip()) {
      e.preventDefault();
      e.stopPropagation();
    }
  }, true);

  /** What the month or year under the pointer holds, beside it. */
  const hover = (plot, event) => {
    const tip = $(".import-tip", body);
    const shown = list();
    const box = plot.getBoundingClientRect();
    const x = event.clientX - box.left;
    const i = bucketAt(shown, x / box.width);
    const bucket = shown[i];
    if (!bucket) return;
    // It stays put while the pointer is in one month or year, so the pointer can reach it.
    if (!tip.hidden && tip.dataset.at === bucket.start) return;
    tip.dataset.at = bucket.start;
    render(tip, html`<h3>${choice.unit === "year" ? bucket.start.slice(0, 4) : monthAndYear.format(dayOf(bucket.start))}</h3>
      <dl>${KINDS.map(([kind, label]) => html`<div><dt>${label}</dt><dd>${count(summary(data.rows, kind, bucket.start, bucket.end).count)}</dd></div>`)}</dl>`);
    tip.hidden = false;
    const at = (i + 0.5) * (box.width / shown.length) + plot.offsetLeft;
    const room = at + 4 + tip.offsetWidth <= plot.offsetLeft + plot.offsetWidth;
    tip.style.left = `${room ? at + 4 : at - 4 - tip.offsetWidth}px`;
  };

  /** Drag an end of the selected range, or all of it, or across the timeline for a new one. */
  const dragging = (plot) => {
    let drag = null;
    // A handle stands beside its end, so a drag counts from the end, not from the pointer.
    let grab = 0;
    const under = (event) => {
      const box = plot.getBoundingClientRect();
      return bucketAt(list(), (event.clientX - grab - box.left) / box.width);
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
      const held = event.target.closest("[data-handle]");
      const handle = held?.dataset.handle;
      grab = 0;
      if (held) {
        held.focus({ preventScroll: true, focusVisible: false }); // for the arrow keys
        const range = $(".import-selection", plot).getBoundingClientRect();
        grab = event.clientX - (handle === "from" ? range.left + 1 : range.right - 1);
      }
      const start = under(event);
      drag = { ...pressed(shown, choice.from, choice.to, start, handle), moved: false };
      $(".import-tip", body).hidden = true;
      // A press outside the range takes that month or year at once.
      if (drag.part === "new" && !(drag.i <= start && start <= drag.j)) {
        drag.moved = true;
        setDays(dragged(shown, drag, start, span(data.rows)));
      }
    });
    plot.addEventListener("pointermove", (event) => {
      if (drag) move(event);
      else hover(plot, event);
    });
    // The pointer may go from the plot onto the tip and back.
    const tip = $(".import-tip", body);
    plot.addEventListener("pointerleave", (e) => {
      if (!tip.contains(e.relatedTarget)) closeTip();
    });
    tip.addEventListener("pointerleave", (e) => {
      if (!plot.contains(e.relatedTarget)) closeTip();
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
    const counts = [
      [lines.added + refunds.added, "added"],
      [lines.updated + refunds.updated, "updated"],
      [lines.unchanged + refunds.unchanged, "unchanged"],
      [reconciled?.linked.length ?? 0, "linked"],
      [waiting ?? 0, "to review"],
    ];
    render(body, html`<div class="import-done">
      <span class="import-tick">${raw(icon("check"))}</span>
      <h3>Imported</h3>
      <ul>${counts.filter(([n]) => n).map(([n, label]) => html`<li class="badge" data-variant="secondary">${count(n)} ${label}</li>`)}</ul>
    </div>`);
    render(footer, html`<button type="button" class="btn import-close" data-close>Done</button>`);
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
