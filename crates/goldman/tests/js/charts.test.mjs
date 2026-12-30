import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import { dayNumber, dayTicks, sparkline } from "../../ui/js/chart.js";
import { dayText } from "../../ui/js/format.js";
import { ChartZoom, within, zoomed } from "../../ui/js/zoom.js";

const days = (ticks) => ticks.map((d) => dayText(new Date(d * 86400000)));

test("a timeline's labels fall on round days", () => {
  const ticks = (a, b) => days(dayTicks(dayNumber(a), dayNumber(b)));
  assert.deepEqual(ticks("2026-11-01", "2026-11-04"), ["2026-11-01", "2026-11-02", "2026-11-03", "2026-11-04"]);
  // Mondays.
  assert.deepEqual(ticks("2026-11-01", "2026-12-01"), ["2026-11-02", "2026-11-09", "2026-11-16", "2026-11-23", "2026-11-30"]);
  assert.deepEqual(ticks("2026-01-15", "2026-12-15"), ["2026-03-01", "2026-05-01", "2026-07-01", "2026-09-01", "2026-11-01"]);
});

test("a sparkline marks its last value and escapes its label", () => {
  const svg = sparkline([0, 10, 5], `"net" <worth>`);
  assert.match(svg, /points="0\.0,22\.0 48\.0,2\.0 96\.0,12\.0"/);
  assert.match(svg, /<circle cx="96\.0" cy="12\.0"/);
  assert.match(svg, /aria-label="&quot;net&quot; &lt;worth&gt;"/);
  assert.doesNotMatch(sparkline([]), /NaN/);
  assert.doesNotMatch(sparkline([3]), /NaN/);
});

test("a window stays inside its limits and no shorter than the least", () => {
  assert.deepEqual(within([0, 10], [0, 100], 3), [0, 10]);
  assert.deepEqual(within([-5, 5], [0, 100], 3), [0, 10]);
  assert.deepEqual(within([95, 105], [0, 100], 3), [90, 100]);
  assert.deepEqual(within([50, 51], [0, 100], 3), [49, 52]);
  assert.deepEqual(within([0, 500], [0, 100], 3), [0, 100]);
  // Zooming keeps the place under the pointer where it is.
  assert.deepEqual(zoomed([0, 100], 0.5, 25, [0, 100], 3), [12.5, 62.5]);
});

test("zooming changes the view, and reset shows everything", () => {
  let changes = 0;
  const zoom = new ChartZoom({ changed: () => changes++ });
  zoom.setPoints([{ x: 0, y: 100 }, { x: 10, y: 200 }, { x: 20, y: 150 }]);
  assert.deepEqual(zoom.x, [0, 20]);
  assert.equal(zoom.can().reset, false);
  zoom.showDays([5, 15]);
  assert.deepEqual(zoom.x, [5, 15]);
  assert.equal(zoom.inView(), 1);
  assert.equal(zoom.can().reset, true);
  zoom.showDays([5, 15]);
  assert.equal(changes, 1);
  zoom.reset();
  assert.deepEqual(zoom.view, { x: null, y: null });
  assert.equal(changes, 2);
});
