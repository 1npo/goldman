import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import {
  addDays, clockTime, day, dayOf, dayText, fullDate, isDay, monthName, monthShort, periodDays,
  periodName, today, weekdayDate, when, whenExact, whenShort, yearAndDay,
} from "../../ui/js/format.js";

/** 10 p.m. on December 30, 2026 here; already the 31st in UTC. */
const NOW = Date.parse("2026-12-31T03:00:00Z");
const at = (t) => t.mock.timers.enable({ apis: ["Date"], now: NOW });
/** ICU puts a narrow no-break space before AM and PM. */
const plain = (text) => text.replace(/\s/g, " ");

test("days are civil dates, the same in every time zone", () => {
  assert.equal(dayText(dayOf("2026-11-21")), "2026-11-21");
  assert.equal(addDays("2026-12-31", 1), "2027-01-01");
  assert.equal(addDays("2028-03-01", -1), "2028-02-29");
  assert.equal(addDays("2026-03-07", 2), "2026-03-09"); // across a clock change
  assert.equal(fullDate("2026-11-21"), "Nov 21, 2026");
  assert.equal(fullDate(null), "—");
  assert.equal(weekdayDate("2027-01-01"), "Fri, Jan 1");
  assert.equal(monthName("2027-01-31"), "January 2027");
  assert.deepEqual(yearAndDay("2026-11-05"), ["2026", "Nov 05"]);
});

test("isDay takes only real days written in full", () => {
  for (const text of ["2026-12-30", "2028-02-29"]) assert.ok(isDay(text), text);
  for (const text of ["2026-02-29", "2026-13-01", "2026-1-5", "20261230", "tomorrow", ""]) {
    assert.ok(!isDay(text), text);
  }
});

test("today and the year left out are this device's", (t) => {
  at(t);
  assert.equal(today(), "2026-12-30");
  assert.equal(day("2026-11-21"), "Nov 21");
  assert.equal(day("2025-11-21"), "Nov 21, 2025");
  assert.equal(day(""), "—");
  assert.equal(day("someday"), "someday");
  assert.equal(monthShort("2026-11-01"), "Nov");
  assert.equal(monthShort("2025-11-01"), "Nov ’25");
});

test("periods go by name and by their days", () => {
  const p = (kind, start, end) => ({ kind, start, end });
  assert.equal(periodName(p("month", "2026-11-01", "2026-12-01")), "November 2026");
  assert.equal(periodName(p("quarter", "2026-10-01", "2027-01-01")), "Q4 2026");
  assert.equal(periodName(p("year", "2026-01-01", "2027-01-01")), "2026");
  assert.equal(periodName(p("week", "2026-11-16", "2026-11-23")), "Week of Nov 16, 2026");
  assert.equal(periodName(p("custom", "2026-11-01", "2026-12-01")), "Nov 1, 2026 – Nov 30, 2026");
  assert.equal(periodDays(p("week", "2026-11-16", "2026-11-23")), "Nov 16 – Nov 22, 2026");
  assert.equal(periodDays(p("week", "2026-12-28", "2027-01-04")), "Dec 28, 2026 – Jan 3, 2027");
});

test("instants read in local time", (t) => {
  at(t);
  const instant = "2026-12-20T18:46:05Z";
  assert.match(plain(when(instant)), /^Dec 20, 2026\D+1:46 PM$/);
  assert.match(plain(whenShort(instant)), /^Dec 20\D+1:46 PM$/);
  assert.match(plain(whenShort("2025-12-20T18:46:05Z")), /^Dec 20, 2025\D+1:46 PM$/);
  assert.match(plain(whenExact(instant)), /^Dec 20\D+13:46:05$/);
  assert.equal(plain(clockTime(new Date(2026, 11, 30, 21, 0))), "9:00 PM");
  assert.equal(when(""), "—");
  assert.equal(whenShort(null), "—");
  for (const read of [when, whenShort, whenExact]) assert.equal(read("not a time"), "not a time");
});
