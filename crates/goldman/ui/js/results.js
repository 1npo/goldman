// Small read-only tables for results: the Sync toast, About's jobs and last sync, and
// a bank's accounts. One helper so they all look alike.
//
// A column is `{label, cell(row) -> markup|text, num?: true, className?}`. Numeric
// columns are right-aligned with tabular figures.

import { html } from "./dom.js";

/** A compact table of `rows`; `caption` names it for screen readers. */
export function resultTable({ columns, rows, caption = "", className = "" }) {
  const cls = (c) => [c.num ? "num" : "", c.className ?? ""].filter(Boolean).join(" ");
  return html`<table class="table result-table ${className}">
    ${caption ? html`<caption class="sr-only">${caption}</caption>` : ""}
    <thead><tr>${columns.map((c) => html`<th class="${cls(c)}">${c.label}</th>`)}</tr></thead>
    <tbody>${rows.map((r) => html`<tr>${columns.map((c) => html`<td class="${cls(c)}">${c.cell(r)}</td>`)}</tr>`)}</tbody>
  </table>`;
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

/** The status badge for an Item's `outcome`; the error text is its tooltip. */
export function outcomeBadge(r) {
  const [variant, label] = RESULTS[r.outcome] ?? ["outline", r.outcome];
  return html`<span class="badge" data-variant="${variant}" title="${r.error ?? ""}">${label}</span>`;
}

/** The three-number table for `item_results` from a sync (or a job run's `detail`). */
export function syncResultTable(results) {
  return resultTable({
    caption: "What each bank's sync changed",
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
