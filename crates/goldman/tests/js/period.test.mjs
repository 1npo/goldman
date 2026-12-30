import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import {
  elapsed, nextKind, periodQuery, showPeriod, shown, shownMonth, stepPeriod,
} from "../../ui/js/period.js";

const november = { kind: "month", start: "2026-11-01", end: "2026-12-01" };

test("stepping names the day before a period, or its end", () => {
  showPeriod("month", null);
  assert.equal(periodQuery(), "kind=month");
  stepPeriod(november, -1);
  assert.equal(periodQuery(), "kind=month&date=2026-10-31");
  stepPeriod(november, 1);
  assert.equal(periodQuery(), "kind=month&date=2026-12-01");
  // Budgets' month moves by itself.
  stepPeriod(november, -1, shownMonth);
  assert.equal(periodQuery(shownMonth), "kind=month&date=2026-10-31");
  assert.equal(shown.date, "2026-12-01");
});

test("the kinds cycle, each from its current period", () => {
  showPeriod("month", "2026-01-01");
  for (const kind of ["quarter", "year", "week", "month"]) {
    nextKind();
    assert.equal(periodQuery(), `kind=${kind}`);
  }
});

test("elapsed is how far through the period today is", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: new Date(2026, 10, 16, 12) });
  assert.equal(elapsed(november), 15.5 / 30);
  assert.equal(elapsed({ start: "2026-10-01", end: "2026-11-01" }), null);
  assert.equal(elapsed({ start: "2026-11-17", end: "2026-11-24" }), null);
});
