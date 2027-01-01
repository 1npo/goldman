import "./support.mjs";
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import { chart, dataTable, dayNumber, dayTicks, hoverableTip, sparkline, switchMarkup, tableRows } from "../../ui/js/chart.js";
import { dayText } from "../../ui/js/format.js";
import { ChartZoom, within, zoomed } from "../../ui/js/zoom.js";
import { increaseBadge } from "../../ui/js/views/analytics.js";
import { markupOf } from "./markup.mjs";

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
  assert.match(svg, /aria-label="&quot;net&quot; &lt;worth&gt;: 0, 10, 5"/);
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

describe("sparkline", () => {
  test("a sparkline's name gives its values as they read", () => {
    const svg = sparkline([100, 250], "Dining", (c) => `$${c / 100}`);

    assert.match(svg, /role="img" aria-label="Dining: \$1, \$2\.5"/);
  });
});

describe("chart", () => {
  test("a chart without a name is refused", () => {
    assert.throws(() => chart({}, { rows: [], series: {} }), /needs a label/);
  });
});

describe("tableRows", () => {
  test("a chart's rows are named by day, label or the names given, with money written out", () => {
    const series = { net: { label: "Net worth" } };

    assert.deepEqual(tableRows([{ day: "2026-10-12", net: 5120 }], series), [["Oct 12, 2026", "$5,120.00"]]);
    assert.deepEqual(tableRows([{ label: "Mon", net: -0.1 }], series, { names: ["Monday"] }), [["Monday", "−$0.10"]]);
    assert.deepEqual(tableRows([{ label: "1", net: 1200 }], series, { money: false }), [["1", "1,200"]]);
  });
});

describe("dataTable", () => {
  test("a chart's table is named, scrolls with the keys and escapes its text", () => {
    const table = markupOf(dataTable("By <day>", ["Day", "Spent"], [["<Mon>", "$1.00"]]));

    assert.match(table, /<div class="chart-table" role="region" tabindex="0" aria-label="By &lt;day&gt;">/);
    assert.match(table, /<th scope="col" class="num">Spent<\/th>/);
    assert.match(table, /<th scope="row">&lt;Mon&gt;<\/th><td class="num">\$1\.00<\/td>/);
  });
});

test("the switch is a named radio group that says what is shown", () => {
  const markup = markupOf(switchMarkup("weekday", true));

  assert.match(markup, /role="radiogroup" aria-label="View"/);
  assert.match(markup, /data-focus="view-weekday-chart"\s+aria-checked="false">Chart</);
  assert.match(markup, /data-focus="view-weekday-table"\s+aria-checked="true">Table</);
});

test("leaving a chart for its tooltip doesn't close it", () => {
  const onTip = {};
  const instance = { canvas: { _basecoatChartTooltip: { contains: (e) => e === onTip } } };
  const out = (relatedTarget) => hoverableTip.beforeEvent(instance, { event: { type: "mouseout", native: { relatedTarget } } });

  assert.equal(out(onTip), false);
  assert.equal(out({}), undefined);
});

test("a recurring rise is a Tab stop of its row that names what it went up from", () => {
  const usd = (amount) => ({ amount, currency: "USD" });

  const badge = markupOf(increaseBadge({ increase: usd("5.00"), previous: usd("20.00") }));

  assert.match(badge, /data-row-stop tabindex="-1"/);
  assert.match(badge, /aria-label="\+\$5\.00, up from \$20\.00"/);
  assert.match(badge, /title="Up from \$20\.00"/);
  assert.equal(increaseBadge({ increase: null }), "");
});
