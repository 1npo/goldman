// Charts through Basecoat's chart helper (vendor/basecoat/chart.min.js over Chart.js),
// which takes its colours from the theme and redraws when the theme changes; and
// sparklines, small enough to be plain SVG. Every chart has a name, and its values are
// there as text: the Chart/Table switch (viewSwitch) with a table (dataTable), or what
// the caller shows beside it. The charts' tooltips stay while the pointer is on them,
// and Esc closes them.

import { $, $$, element, escape, html, render } from "./dom.js";
import { axisMoney, cents, day, dayOf, dayText, fullDate, money as usd } from "./format.js";

const DAY = 86400000;

/** A `YYYY-MM-DD` day as a place on a timeline's axis: days since 1970. */
export const dayNumber = (text) => dayOf(text).getTime() / DAY;

/** The most labels a timeline's axis gets. */
const DAY_LABELS = 7;

/**
 * Round days from day `min` to day `max` (days since 1970) for a timeline's labels: every
 * day or few, else Mondays, else firsts of months.
 */
export function dayTicks(min, max) {
  const span = max - min;
  const step = [1, 2, 7, 14].find((s) => span / s < DAY_LABELS);
  const ticks = [];
  if (step) {
    // Day 4 (January 5, 1970) was a Monday.
    for (let d = Math.ceil((min - 4) / step) * step + 4; d <= max; d += step) ticks.push(d);
    return ticks;
  }
  const months = [1, 2, 3, 6, 12].find((s) => span / (s * 30.4) < DAY_LABELS) ?? 12 * Math.ceil(span / 365 / DAY_LABELS);
  const first = new Date(min * DAY);
  const start = first.getUTCFullYear() * 12 + first.getUTCMonth();
  for (let m = Math.ceil(start / months) * months; ; m += months) {
    const d = Date.UTC(Math.floor(m / 12), m % 12, 1) / DAY;
    if (d > max) return ticks;
    if (d >= min) ticks.push(d);
  }
}

const drawn = new Set();

/** The keys of the charts shown as tables: for as long as the app runs, saved nowhere. */
const tabled = new Set();

/** The Chart/Table switch's markup, with `table` saying which is chosen. */
export function switchMarkup(key, table) {
  return html`<div class="segmented" role="radiogroup" aria-label="View" data-view>${[["chart", "Chart"], ["table", "Table"]].map(
    ([id, name]) => html`<button type="button" role="radio" data-as="${id}" data-focus="view-${key}-${id}"
      aria-checked="${String((id === "table") === table)}">${name}</button>`)}</div>`;
}

/**
 * The Chart/Table switch of the chart named `key`, as an element to put in the page.
 * `show(table)` hears the choice, at once and on every change.
 */
export function viewSwitch(key, show) {
  const node = element(switchMarkup(key, tabled.has(key)));
  const choose = (table) => {
    if (table) tabled.add(key);
    else tabled.delete(key);
    for (const b of $$("[data-as]", node)) b.setAttribute("aria-checked", String((b.dataset.as === "table") === table));
    show(table);
  };
  node.addEventListener("click", (e) => {
    const chosen = e.target.closest("[data-as]");
    if (chosen) choose(chosen.dataset.as === "table");
  });
  choose(tabled.has(key));
  return node;
}

/** dataTable's body rows: [name, ...values] each. */
export function dataRows(rows) {
  return html`${rows.map(([name, ...values]) => html`<tr><th scope="row">${name}</th>${values.map((v) => html`<td class="num">${v}</td>`)}</tr>`)}`;
}

/**
 * A chart's values as a table that scrolls by itself: `heads` over the columns, and
 * `rows` of [name, ...values], each already text.
 */
export function dataTable(label, heads, rows) {
  return html`<div class="chart-table" role="region" tabindex="0" aria-label="${label}"><table class="table data-table" aria-label="${label}">
    <thead><tr>${heads.map((h, i) => html`<th scope="col" class="${i ? "num" : ""}">${h}</th>`)}</tr></thead>
    <tbody>${dataRows(rows)}</tbody>
  </table></div>`;
}

/** A chart's `rows` as dataTable takes them: a name, then each series' value. */
export function tableRows(rows, series, { money = true, names = null } = {}) {
  const value = (v) => (money ? usd(cents(Math.round(v * 100))) : v.toLocaleString());
  return rows.map((r, i) => [
    names?.[i] ?? (r.day ? fullDate(r.day) : r.label),
    ...Object.keys(series).map((key) => value(r[key])),
  ]);
}

/** How each chart's table is filled again, by canvas. */
const refills = new WeakMap();

/** Fills the table of `canvas`'s chart again, if it is showing: what `keep` lets
 * through may have changed. */
export function refreshTable(canvas) {
  refills.get(canvas)?.();
}

/** Puts the switch in the chart's heading, and the table where the chart is. */
function tableView(canvas, label, rows, series, money, { key, head, heading, values, names, keep = null, shown = null }) {
  const box = canvas.parentElement; // the helper's container
  const cells = tableRows(rows, series, { money, names });
  const kept = () => (keep ? cells.filter((_, i) => keep(rows[i])) : cells);
  const table = element(dataTable(label, [head, ...values], kept()));
  box.after(table);
  if (keep) refills.set(canvas, () => table.hidden || render($("tbody", table), dataRows(kept())));
  heading.classList.add("has-switch");
  heading.append(viewSwitch(key, (on) => {
    box.hidden = on;
    table.hidden = !on;
    refills.get(canvas)?.();
    shown?.(on);
  }));
}

/** Closes the tooltip of chart `instance`, if it shows one. */
function closeTip(instance) {
  const tip = instance.canvas?._basecoatChartTooltip;
  if (!tip || tip.hidden) return;
  instance.setActiveElements([]);
  instance.tooltip?.setActiveElements([], { x: 0, y: 0 });
  instance.update();
  tip.hidden = true;
}

/**
 * A tooltip that takes the pointer must not cover its marks, where it would take the click
 * meant for one: it stands above the highest of them, if the window has room there.
 */
function placeAbove(instance, tip) {
  const active = instance.tooltip?.getActiveElements() ?? [];
  if (!active.length) return;
  const mark = Math.min(...active.map((a) => a.element.y));
  tip.classList.toggle("above", instance.canvas.getBoundingClientRect().top + mark > (tip.offsetHeight || 120));
}

/** Lets the pointer onto a chart's tooltip: leaving the canvas for it doesn't close it. */
export const hoverableTip = {
  id: "hoverableTip",
  beforeEvent(instance, { event }) {
    const to = event.native?.relatedTarget;
    return event.type === "mouseout" && instance.canvas._basecoatChartTooltip?.contains(to) ? false : undefined;
  },
  afterEvent(instance) {
    const tip = instance.canvas._basecoatChartTooltip;
    if (!tip) return;
    placeAbove(instance, tip);
    if (tip.dataset.held) return;
    tip.dataset.held = "true";
    tip.addEventListener("mouseleave", (e) => {
      if (e.relatedTarget !== instance.canvas) closeTip(instance);
    });
  },
};

let escaping = false;

/** Esc closes the charts' tooltips. */
function closeOnEscape() {
  if (escaping) return;
  escaping = true;
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    for (const canvas of drawn) if (canvas.chart) closeTip(canvas.chart);
  }, true);
}

/** A colour as the theme has it now: `var(--x)` read from the page. */
const themed = (color) => {
  const name = color.match(/^var\((--[\w-]+)\)$/)?.[1];
  return name ? getComputedStyle(document.documentElement).getPropertyValue(name).trim() : color;
};

/** A fill of `color` with stripes of the card's colour across it, for a series that
 * colour alone would not tell apart. Asked anew when the chart is redrawn. */
function striped(color) {
  const made = new Map();
  return ({ chart: instance }) => {
    const [fill, gap] = [themed(color), themed("var(--card)")];
    const key = `${fill} ${gap}`;
    if (!made.has(key)) {
      const scale = window.devicePixelRatio || 1;
      const tile = document.createElement("canvas");
      tile.width = tile.height = Math.round(6 * scale);
      const pen = tile.getContext("2d");
      pen.scale(tile.width / 6, tile.height / 6);
      pen.fillStyle = fill;
      pen.fillRect(0, 0, 6, 6);
      pen.strokeStyle = gap;
      pen.lineWidth = 1.6;
      pen.beginPath();
      for (const [x1, y1, x2, y2] of [[-1, 1, 1, -1], [0, 6, 6, 0], [5, 7, 7, 5]]) {
        pen.moveTo(x1, y1);
        pen.lineTo(x2, y2);
      }
      pen.stroke();
      const pattern = instance.ctx.createPattern(tile, "repeat");
      pattern.setTransform?.(new DOMMatrix().scale(6 / tile.width));
      made.set(key, pattern);
    }
    return made.get(key);
  };
}

/**
 * Draws a chart into `canvas`. `label` is its accessible name, and is required.
 * rows: [{label, …}]; series: {key: {label, color?, type?, striped?}}
 * names the values of each row (colours default to the theme's --chart-N). `money`
 * formats the value axis and the tooltips as dollars; `horizontal` lays bars on their
 * side (`zero`: whether the value axis starts at zero); `timeline` places rows
 * `{day, …}` along a time axis (a series' `fill` colours the area under it; `zoom`, a ChartZoom (zoom.js) holding the
 * same points, says which part is shown and lets the user change it); `legend` lists
 * the series under the chart; `click(index)` hears a click on a row's bar or point.
 * `table` ({key, head, heading, values, names?, label?, keep?, shown?}) adds the Chart/Table switch to the
 * `heading` element: the table has `head` over the rows' names (`names`, else their day
 * or label) and `values` over the series; the choice is remembered under `key`. The
 * table is named `label`, else as the chart; it holds the rows `keep(row)` lets through
 * (refreshTable fills it again); `shown(table)` hears which of the two is showing.
 */
export function chart(canvas, { label: name, table = null, type = "bar", rows, series, money = true, horizontal = false, stacked = false, click = null, axis = true, legend = false, zero = true, timeline = false, zoom = null }) {
  if (!name) throw new Error("A chart needs a label");
  const value = horizontal ? "x" : "y";
  const label = horizontal ? "y" : "x";
  const ticks = money
    ? { display: axis, format: { style: "currency", currency: "USD" }, callback: (v, _i, all) => axisMoney(v, all.length > 1 ? all[1].value - all[0].value : undefined), maxTicksLimit: 5 }
    : { display: axis, maxTicksLimit: 5 };
  const options = {
    indexAxis: horizontal ? "y" : "x",
    scales: {
      [value]: { ticks, stacked, beginAtZero: zero },
      [label]: { stacked, ticks: { autoSkip: true, maxRotation: 0 } },
    },
    animation: { duration: 250 },
  };
  // The helper gives labels this colour, but only to scales that set no ticks.
  for (const scale of Object.values(options.scales)) scale.ticks.color = "var(--muted-foreground)";
  if (click) {
    options.onClick = (_event, elements) => {
      if (elements.length) click(elements[0].index);
    };
    options.onHover = (event, elements) => {
      event.native.target.style.cursor = elements.length ? "pointer" : "";
    };
  }
  const drawnSeries = Object.fromEntries(Object.entries(series).map(([key, s]) =>
    [key, s.striped ? { ...s, dataset: { ...s.dataset, backgroundColor: striped(s.color) } } : s]));
  const plugins = [hoverableTip];
  let config = { type, data: rows, series: drawnSeries, options, legend, plugins };
  if (timeline) {
    // Rows are {day: "YYYY-MM-DD", …}, placed by date: a week's gap looks like one.
    const dayLabel = (v) => day(dayText(new Date(v * DAY)));
    options.scales[label] = { type: "linear", ticks: { color: "var(--muted-foreground)", callback: dayLabel, maxTicksLimit: 6, maxRotation: 0 } };
    options.plugins = { tooltip: { callbacks: { title: (items) => dayLabel(items[0].parsed.x) } } };
    const datasets = Object.entries(series).map(([key, s]) => ({
      label: s.label,
      data: rows.map((r) => ({ x: dayNumber(r.day), y: r[key] })),
      borderColor: s.color,
      backgroundColor: s.fill ?? s.color,
      ...s.dataset,
    }));
    config = { type, chartData: { datasets }, options, legend, plugins };
    if (zoom) {
      // The edges are wherever the view puts them: only round values get a label.
      options.scales[value].ticks.includeBounds = false;
      options.scales[label].afterBuildTicks = (axis) => {
        axis.ticks = dayTicks(axis.min, axis.max).map((v) => ({ value: v }));
      };
      zoom.apply(options);
    }
  }
  const instance = window.basecoat.chart(canvas, config);
  zoom?.attach(canvas, options);
  // A chart that zooms takes the arrow keys, so a screen reader must pass them on.
  canvas.setAttribute("role", zoom ? "application" : "img");
  canvas.setAttribute("aria-label", name);
  if (table) tableView(canvas, table.label ?? name, rows, series, money, table);
  closeOnEscape();
  drawn.add(canvas);
  return instance;
}

/** Removes the charts drawn so far (and their tooltips) before their canvases go. */
export function clearCharts() {
  for (const canvas of drawn) canvas._destroy?.();
  drawn.clear();
}

/** A line of `values` (oldest first) as an inline SVG; the last point is marked. Its name
 * is `label` and then every value, as `format` writes it. */
export function sparkline(values, label = "", format = String) {
  const name = values.length ? `${label}: ${values.map(format).join(", ")}` : label;
  const width = 96;
  const height = 24;
  const max = Math.max(...values, 0);
  const min = Math.min(...values, 0);
  const span = max - min || 1;
  const step = values.length > 1 ? width / (values.length - 1) : 0;
  const points = values.map((v, i) => [i * step, height - 2 - ((v - min) / span) * (height - 4)]);
  const line = points.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
  const [lx, ly] = points.at(-1) ?? [0, height / 2];
  return `<svg class="sparkline" viewBox="-2 0 ${width + 4} ${height}" width="${width + 4}" height="${height}" role="img" aria-label="${escape(name)}">
    <polyline points="${line}" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round"/>
    <circle cx="${lx.toFixed(1)}" cy="${ly.toFixed(1)}" r="2" fill="currentColor"/></svg>`;
}
