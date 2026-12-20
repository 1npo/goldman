// Charts through Basecoat's chart helper (vendor/basecoat/chart.min.js over Chart.js),
// which takes its colours from the theme and redraws when the theme changes; and
// sparklines, small enough to be plain SVG.

import { escape } from "./dom.js";
import { axisMoney, day, dayOf, dayText } from "./format.js";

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

/**
 * Draws a chart into `canvas`. rows: [{label, …}]; series: {key: {label, color?, type?}}
 * names the values of each row (colours default to the theme's --chart-N). `money`
 * formats the value axis and the tooltips as dollars; `horizontal` lays bars on their
 * side (`zero`: whether the value axis starts at zero); `timeline` places rows
 * `{day, …}` along a time axis (a series' `fill` colours the area under it; `zoom`, a ChartZoom (zoom.js) holding the
 * same points, says which part is shown and lets the user change it); `legend` lists
 * the series under the chart; `click(index)` hears a click on a row's bar or point.
 */
export function chart(canvas, { type = "bar", rows, series, money = true, horizontal = false, stacked = false, click = null, axis = true, legend = false, zero = true, timeline = false, zoom = null }) {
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
  let config = { type, data: rows, series, options, legend };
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
    config = { type, chartData: { datasets }, options, legend };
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
  drawn.add(canvas);
  return instance;
}

/** Removes the charts drawn so far (and their tooltips) before their canvases go. */
export function clearCharts() {
  for (const canvas of drawn) canvas._destroy?.();
  drawn.clear();
}

/** A line of `values` (oldest first) as an inline SVG; the last point is marked. */
export function sparkline(values, label = "") {
  const width = 96;
  const height = 24;
  const max = Math.max(...values, 0);
  const min = Math.min(...values, 0);
  const span = max - min || 1;
  const step = values.length > 1 ? width / (values.length - 1) : 0;
  const points = values.map((v, i) => [i * step, height - 2 - ((v - min) / span) * (height - 4)]);
  const line = points.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
  const [lx, ly] = points.at(-1) ?? [0, height / 2];
  return `<svg class="sparkline" viewBox="-2 0 ${width + 4} ${height}" width="${width + 4}" height="${height}" role="img" aria-label="${escape(label)}">
    <polyline points="${line}" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round"/>
    <circle cx="${lx.toFixed(1)}" cy="${ly.toFixed(1)}" r="2" fill="currentColor"/></svg>`;
}
