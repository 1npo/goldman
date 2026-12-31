// Small read-only tables for results (the Sync toast, System's jobs and last sync, a
// bank's accounts, a dialog's counts) and stat tiles. One helper so they all look alike.
//
// A column is `{label, cell(row) -> markup|text, num?: true, className?}`. Numeric
// columns are right-aligned with tabular figures.

import { html } from "./dom.js";

/**
 * A compact table of `rows`; `caption` names it for screen readers. `header: false` leaves
 * out the headings, for a table inside a cell that a heading above already names. `row`
 * gives a row's `{className, title}`, or null.
 */
export function resultTable({ columns, rows, caption = "", className = "", header = true, row = () => null }) {
  const cls = (c) => [c.num ? "num" : "", c.className ?? ""].filter(Boolean).join(" ");
  return html`<table class="table result-table ${className}">
    ${caption ? html`<caption class="sr-only">${caption}</caption>` : ""}
    ${header ? html`<thead><tr>${columns.map((c) => html`<th class="${cls(c)}">${c.label}</th>`)}</tr></thead>` : ""}
    <tbody>${rows.map((r) => {
      const { className: rowClass = "", title = "" } = row(r) ?? {};
      // A row with a tip is a Tab stop, so that the keyboard reaches it.
      return html`<tr class="${rowClass}" ${title ? html`title="${title}" tabindex="0"` : ""}>${
        columns.map((c) => html`<td class="${cls(c)}">${c.cell(r)}</td>`)}</tr>`;
    })}</tbody>
  </table>`;
}

/**
 * A `resultTable` only as wide as its content, centered, with tight rows: the small
 * table inside a dialog.
 */
export function compactTable({ className = "", ...table }) {
  return resultTable({ ...table, className: `compact-table ${className}` });
}

/**
 * Tiles of one value each, `[{label, value, wide?}]`, side by side, a `wide` one on a
 * row of its own; numbers are grouped.
 */
export function statTiles(tiles) {
  return html`<dl class="stat-tiles">${tiles.map(({ label, value, wide }) => html`<div ${wide ? "data-wide" : ""}>
    <dt>${label}</dt><dd>${typeof value === "number" ? value.toLocaleString() : value}</dd></div>`)}</dl>`;
}

/** `+3` in the good colour, `-1` in the bad colour, a muted `0`. */
export function delta(n, sign) {
  if (!n) return html`<span class="muted">0</span>`;
  if (sign === "+") return html`<span class="delta-add">+${n}</span>`;
  if (sign === "-") return html`<span class="delta-remove">-${n}</span>`;
  return html`<span>${n}</span>`;
}

const RESULTS = {
  ok: ["secondary", "Synced"],
  needs_login: ["destructive", "Needs login"],
  failed: ["destructive", "Failed"],
};

/** The status badge for an Item's `outcome`; an error is its tooltip, and then it is a Tab stop. */
export function outcomeBadge(r) {
  const [variant, label] = RESULTS[r.outcome] ?? ["outline", r.outcome];
  return html`<span class="badge" data-variant="${variant}" ${r.error ? html`title="${r.error}" tabindex="0"` : ""}>${label}</span>`;
}

/** The three-number table for `item_results` from a sync (or a job run's `detail`). */
export function syncResultTable(results) {
  return resultTable({
    caption: "What each institution's sync changed",
    columns: [
      { label: "Institution", cell: (r) => r.institution },
      { label: "Added", num: true, cell: (r) => delta(r.added, "+") },
      { label: "Changed", num: true, cell: (r) => delta(r.modified) },
      { label: "Removed", num: true, cell: (r) => delta(r.removed, "-") },
      { label: "Result", cell: outcomeBadge },
    ],
    rows: results,
  });
}

/**
 * A sync's one-line summary (`Bank A: +3 ~1 -0; Bank B: needs a new login; ...`) as the
 * rows of syncResultTable, for runs the server recorded before it kept the numbers. Null
 * when any part is not in that form, so the text is shown as it is.
 */
export function parseSyncSummary(message) {
  const rows = [];
  for (const part of String(message ?? "").split(/; (?!run goldman link)/)) {
    let m = part.match(/^(.+): \+(\d+) ~(\d+) -(\d+)$/);
    if (m) {
      rows.push({ institution: m[1], added: +m[2], modified: +m[3], removed: +m[4], outcome: "ok" });
      continue;
    }
    m = part.match(/^(.+): needs a new login\b/);
    if (m) {
      rows.push({ institution: m[1], added: 0, modified: 0, removed: 0, outcome: "needs_login" });
      continue;
    }
    m = part.match(/^(.+?): failed: (.*)$/);
    if (!m) return null;
    rows.push({ institution: m[1], added: 0, modified: 0, removed: 0, outcome: "failed", error: m[2] });
  }
  return rows.length ? rows : null;
}
