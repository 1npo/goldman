import "./support.mjs";
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import {
  bucketAt, buckets, ceiling, daysOf, dragged, headerName, isZip, nudged, place, preset, pressed, rangeProblem,
  selected, span, summary, ticks, touched,
} from "../../ui/js/amazon-data.js";
import { sliderValues } from "../../ui/js/amazon-import.js";

const rows = [
  { kind: "orders", date: "2026-01-20", cents: 1000 },
  { kind: "orders", date: "2026-03-02", cents: 250 },
  { kind: "digital", date: "2026-03-31", cents: 539 },
  { kind: "returns", date: "2026-04-01", cents: 1000 },
];
const all = new Set(["orders", "digital", "returns"]);

describe("isZip", () => {
  test("takes a .zip name in any case and nothing else", () => {
    assert.deepEqual(["Your Orders.zip", "O.ZIP", "a.zip.txt", "zip", "a.tar"].map(isZip), [true, true, false, false, false]);
  });
});

describe("preset", () => {
  test("starts at the oldest transaction from elsewhere and ends at the last row", () => {
    assert.deepEqual(preset(rows, "2026-02-09"), { from: "2026-02-09", to: "2026-04-01" });
  });

  test("starts at the first row with no transaction from elsewhere", () => {
    assert.deepEqual(preset(rows, null), { from: "2026-01-20", to: "2026-04-01" });
    assert.deepEqual(preset([], null), { from: "", to: "" });
  });
});

describe("span", () => {
  test("is the first and last day in any order, and null for no rows", () => {
    assert.deepEqual(span([...rows].reverse()), { first: "2026-01-20", last: "2026-04-01" });
    assert.equal(span([]), null);
  });
});

describe("summary", () => {
  test("counts, adds, and dates one kind between both days inclusive", () => {
    assert.deepEqual(summary(rows, "orders", "2026-01-20", "2026-03-02"),
      { count: 2, cents: 1250, first: "2026-01-20", last: "2026-03-02" });
    assert.deepEqual(summary(rows, "orders", "2026-01-21", "2026-03-01"),
      { count: 0, cents: 0, first: null, last: null });
  });

  test("holds nothing while an end is blank or half typed", () => {
    const none = { count: 0, cents: 0, first: null, last: null };

    assert.deepEqual(summary(rows, "orders", "", "2026-04-01"), none);
    assert.deepEqual(summary(rows, "orders", "2026-1-1", "2026-04-01"), none);
    assert.deepEqual(summary(rows, "orders", "2026-01-01", "2026"), none);
  });
});

describe("rangeProblem", () => {
  test("is null for a range, one day included", () => {
    assert.equal(rangeProblem("2026-01-01", "2026-01-01"), null);
  });

  test("names the end that isn't a day", () => {
    assert.match(rangeProblem("", "2026-01-01"), /^From: use YYYY-MM-DD$/);
    assert.match(rangeProblem("2026-01-01", "2026-02-30"), /^To: use YYYY-MM-DD$/);
  });

  test("refuses days the wrong way round", () => {
    assert.equal(rangeProblem("2026-02-01", "2026-01-01"), "From is after To");
  });
});

describe("selected", () => {
  test("counts the ticked kinds in the range", () => {
    assert.equal(selected(rows, all, "2026-01-20", "2026-04-01"), 4);
    assert.equal(selected(rows, new Set(["digital"]), "2026-01-20", "2026-04-01"), 1);
    assert.equal(selected(rows, new Set(), "2026-01-20", "2026-04-01"), 0);
  });

  test("is nothing when the days are the wrong way round or not days", () => {
    assert.equal(selected(rows, all, "2026-04-01", "2026-01-20"), 0);
    assert.equal(selected(rows, all, "", "2026-04-01"), 0);
    assert.equal(selected(rows, all, "2026-01-01", "2026-4-1"), 0);
  });
});

describe("buckets", () => {
  test("has every month from the first row to the last, empty ones too", () => {
    const months = buckets(rows, "month", new Set(["orders", "digital"]), "2026-02-01", "2026-04-30");

    assert.deepEqual(months.map((b) => [b.start, b.end]), [
      ["2026-01-01", "2026-01-31"], ["2026-02-01", "2026-02-28"],
      ["2026-03-01", "2026-03-31"], ["2026-04-01", "2026-04-30"],
    ]);
    assert.deepEqual(months.map((b) => [b.counts.orders, b.counts.digital, b.counts.returns, b.out]), [
      [0, 0, 0, 1], [0, 0, 0, 0], [1, 1, 0, 0], [0, 0, 0, 1],
    ]);
  });

  test("by year, and none for no rows", () => {
    const years = buckets([...rows, { kind: "orders", date: "2024-12-31", cents: 1 }], "year", all, "2026-01-01", "2026-12-31");

    assert.deepEqual(years.map((b) => [b.start, b.end, b.counts.orders + b.counts.digital + b.counts.returns, b.out]), [
      ["2024-01-01", "2024-12-31", 0, 1], ["2025-01-01", "2025-12-31", 0, 0], ["2026-01-01", "2026-12-31", 4, 0],
    ]);
    assert.deepEqual(buckets([], "month", all, "", ""), []);
  });
});

const months = buckets(rows, "month", all, "", "");

describe("place", () => {
  test("lies where its days are", () => {
    assert.deepEqual(place(months, "2026-01-01", "2026-04-30"), { left: 0, right: 1 });
    assert.deepEqual(place(months, "2025-01-01", "2030-01-01"), { left: 0, right: 1 });
    assert.deepEqual(place(months, "2026-02-01", "2026-02-14"), { left: 0.25, right: 0.375 });
  });

  test("shows nothing for days that pick nothing", () => {
    assert.equal(place(months, "2026-03-01", "2026-02-01"), null);
    assert.equal(place(months, "", "2026-02-01"), null);
    assert.equal(place(months, "2027-01-01", "2027-02-01"), null);
  });

});

describe("bucketAt", () => {
  test("is the bucket under a fraction of the width, kept on the timeline", () => {
    assert.deepEqual([-0.1, 0, 0.26, 0.99, 1.2].map((f) => bucketAt(months, f)), [0, 0, 1, 3, 3]);
  });
});

describe("daysOf", () => {
  test("is whole months in either order, kept within the rows' days", () => {
    const days = span(rows);

    assert.deepEqual(daysOf(months, 2, 1, days), { from: "2026-02-01", to: "2026-03-31" });
    assert.deepEqual(daysOf(months, 0, 3, days), { from: "2026-01-20", to: "2026-04-01" });
  });

});

describe("touched", () => {
  test("is the first and last month a range touches", () => {
    assert.deepEqual(touched(months, "2026-02-09", "2026-04-01"), [1, 3]);
    assert.deepEqual(touched(months, "2025-01-01", "2027-01-01"), [0, 3]);
  });
});

describe("pressed", () => {
  test("takes an end by its handle, the range inside it, and a new one outside", () => {
    const [from, to] = ["2026-02-09", "2026-03-15"];

    assert.equal(pressed(months, from, to, 1, "from").part, "from");
    assert.equal(pressed(months, from, to, 2).part, "range");
    assert.equal(pressed(months, from, to, 3).part, "new");
    assert.equal(pressed(months, "", to, 1).part, "new");
  });

  test("draws a new range inside one that covers the whole timeline", () => {
    assert.equal(pressed(months, "2026-01-20", "2026-04-01", 2).part, "new");
  });
});

describe("dragged", () => {
  const days = span(rows);
  const range = pressed(months, "2026-02-09", "2026-04-01", 2);

  test("moves a range by whole months", () => {
    assert.deepEqual(dragged(months, range, 1, days), { from: "2026-01-20", to: "2026-03-31" });
  });

  test("keeps the days of a range that can't move further", () => {
    assert.deepEqual(dragged(months, range, 3, days), { from: "2026-02-09", to: "2026-04-01" });
    assert.deepEqual(dragged(months, range, 2, days), { from: "2026-02-09", to: "2026-04-01" });
  });

  test("moves one end and not past the other", () => {
    assert.deepEqual(dragged(months, { ...range, part: "from" }, 0, days), { from: "2026-01-20" });
    assert.deepEqual(dragged(months, { ...range, part: "to" }, 0, days), { to: "2026-02-28" });
  });

  test("draws a new range either way from where it started", () => {
    assert.deepEqual(dragged(months, { part: "new", start: 2 }, 1, days), { from: "2026-02-01", to: "2026-03-31" });
  });
});

describe("ticks", () => {
  const monthly = (first, last) => buckets([{ kind: "orders", date: first }, { kind: "orders", date: last }], "month", all, "", "");

  test("names each month of a short timeline", () => {
    assert.deepEqual(ticks(months, "month"), [
      { i: 0, at: 0.125 }, { i: 1, at: 0.375 }, { i: 2, at: 0.625 }, { i: 3, at: 0.875 },
    ]);
  });

  test("keeps a whole year over the part of a year too near it", () => {
    const long = monthly("2019-12-05", "2031-12-05");

    assert.deepEqual(ticks(long, "month").map(({ i }) => long[i].start.slice(0, 4)),
      Array.from({ length: 12 }, (_, n) => String(2020 + n)));
  });

  test("names the first year when there is room", () => {
    const long = monthly("2024-03-05", "2026-12-05");

    assert.deepEqual(ticks(long, "month").map(({ i }) => long[i].start), ["2024-03-01", "2025-01-01", "2026-01-01"]);
  });
});

describe("ceiling", () => {
  test("rounds the fullest bucket up, to a ten by month and a fifty by year", () => {
    assert.equal(ceiling(months, "month"), 10);
    assert.equal(ceiling(months, "year"), 50);
    assert.equal(ceiling([{ counts: { orders: 30, digital: 5, returns: 0 }, out: 6 }], "month"), 50);
    assert.equal(ceiling([], "month"), 10);
  });
});

describe("nudged", () => {
  const days = span(rows);

  test("moves one end by days, not past the other", () => {
    assert.deepEqual(nudged("2026-02-01", "2026-03-01", "from", 1, days), { from: "2026-02-02" });
    assert.deepEqual(nudged("2026-02-01", "2026-02-01", "from", 1, days), { from: "2026-02-01" });
    assert.deepEqual(nudged("2026-02-01", "2026-02-02", "to", -30, days), { to: "2026-02-01" });
  });

  test("goes no further out than the rows, or than it already is", () => {
    assert.deepEqual(nudged("2026-01-21", "2026-04-01", "from", -30, days), { from: "2026-01-20" });
    assert.deepEqual(nudged("2025-12-01", "2026-04-01", "from", -1, days), { from: "2025-12-01" });
    assert.deepEqual(nudged("2025-12-01", "2026-04-01", "from", 1, days), { from: "2025-12-02" });
    assert.deepEqual(nudged("2026-01-20", "2026-03-31", "to", 30, days), { to: "2026-04-01" });
  });
});

describe("headerName", () => {
  test("carries any file name as base64 of its UTF-8", () => {
    const name = "Bestellungen für Zoë.zip";
    assert.equal(Buffer.from(headerName(name), "base64").toString("utf8"), name);
  });
});

describe("sliderValues", () => {
  test("gives a day as a number within the file's days, and as text", () => {
    assert.deepEqual(sliderValues("1970-01-03", { first: "1970-01-02", last: "1970-01-05" }),
      { "aria-valuetext": "1970-01-03", "aria-valuemin": "1", "aria-valuemax": "4", "aria-valuenow": "2" });
  });

  test("gives only the text of a day half typed", () => {
    assert.deepEqual(sliderValues("2026-1", { first: "1970-01-02", last: "1970-01-05" }), { "aria-valuetext": "2026-1" });
  });
});
