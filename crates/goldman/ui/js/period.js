// Stepping through periods. Analytics shows a period of any kind (`shown`); Budgets always
// shows a month (`shownMonth`). Each view renders `periodHead` and calls `bindPeriodHead`;
// the period commands go through `stepPeriod` and `showPeriod`. Functions take the period
// to act on last, `shown` unless given.

import { $$, html, raw } from "./dom.js";
import { icon } from "./icons.js";
import { addDays, dayOf, periodDays, periodName, today } from "./format.js";

export const KINDS = ["week", "month", "quarter", "year"];
const KIND_LABELS = { week: "Week", month: "Month", quarter: "Quarter", year: "Year" };

/** The kind of period Analytics shows, and a day in it (null: today's). */
export const shown = { kind: "month", date: null };

/** The month Budgets shows. */
export const shownMonth = { kind: "month", date: null };

/** The query naming the shown period: `kind=month&date=…`. */
export function periodQuery(of = shown) {
  return `kind=${of.kind}${of.date ? `&date=${of.date}` : ""}`;
}

/** Shows the period of `kind` holding `date` (null: today's). */
export function showPeriod(kind, date, of = shown) {
  of.kind = kind;
  of.date = date;
}

/** Steps from period `p` to the one before (-1) or after (1). */
export function stepPeriod(p, direction, of = shown) {
  showPeriod(of.kind, direction < 0 ? addDays(p.start, -1) : p.end, of);
}

/** The next kind of period, after the shown one, from its current period. */
export function nextKind() {
  showPeriod(KINDS[(KINDS.indexOf(shown.kind) + 1) % KINDS.length], null);
}

/** How far through period `p` today is (0–1), or null when today is outside it. */
export function elapsed(p) {
  const now = today();
  if (now < p.start || now >= p.end) return null;
  const span = dayOf(p.end) - dayOf(p.start);
  return (dayOf(now) - dayOf(p.start) + 86400000 / 2) / span;
}

/**
 * The period's name with arrows to step, a way back to the current one, and, for
 * `shown`, the kinds. `prefix` names the view's commands (`budgets`, `analytics`) for the tooltips.
 */
export function periodHead(p, prefix, hint, of = shown) {
  const isCurrent = elapsed(p) !== null;
  return html`<div class="period-nav">
      <button type="button" class="btn" data-variant="outline" data-size="icon-sm" data-step="-1" data-focus="period-step:-1"
        aria-label="Previous period" title="Previous period${hint(`${prefix}.period.previous`)}">${raw(icon("chevron-left"))}</button>
      <div class="period-name">
        <h2>${periodName(p)}</h2>
        <p class="muted">${periodDays(p)}${isCurrent ? " · now" : ""}</p>
      </div>
      <button type="button" class="btn" data-variant="outline" data-size="icon-sm" data-step="1" data-focus="period-step:1"
        aria-label="Next period" title="Next period${hint(`${prefix}.period.next`)}">${raw(icon("chevron-right"))}</button>
      ${isCurrent ? "" : html`<button type="button" class="btn" data-variant="outline" data-size="sm" data-step="0" data-focus="period-step:0"
        title="Back to this ${of.kind}${hint(`${prefix}.period.current`)}">${raw(icon("rotate-ccw"))} This ${of.kind}</button>`}
    </div>
    ${of !== shown ? "" : html`<div class="segmented" role="radiogroup" aria-label="Period" title="Switch period${hint(`${prefix}.period.kind`)}">
      ${KINDS.map((k) => html`<button type="button" role="radio" data-kind="${k}" data-focus="period-kind:${k}" aria-checked="${String(k === shown.kind)}">${KIND_LABELS[k]}</button>`)}
    </div>`}`;
}

/** Wires the head's buttons: `changed()` reloads the view after the period moves. */
export function bindPeriodHead(root, p, changed, of = shown) {
  for (const b of $$("[data-step]", root)) {
    b.addEventListener("click", () => {
      const step = Number(b.dataset.step);
      if (step) stepPeriod(p, step, of);
      else showPeriod(of.kind, null, of);
      changed();
    });
  }
  for (const b of $$("[data-kind]", root)) {
    b.addEventListener("click", () => {
      showPeriod(b.dataset.kind, null);
      changed();
    });
  }
}
