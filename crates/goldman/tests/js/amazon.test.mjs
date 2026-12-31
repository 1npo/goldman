import "./support.mjs";
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import {
  bucketAt, buckets, daysOf, headerName, isZip, place, preset, selected, span, summary, touched,
} from "../../ui/js/amazon-data.js";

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

describe("the range on the timeline", () => {
  const months = buckets(rows, "month", all, "", "");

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

  test("dragging picks whole months, kept within the rows' days", () => {
    const days = span(rows);

    assert.deepEqual([-0.1, 0, 0.26, 0.99, 1.2].map((f) => bucketAt(months, f)), [0, 0, 1, 3, 3]);
    assert.deepEqual(daysOf(months, 2, 1, days), { from: "2026-02-01", to: "2026-03-31" });
    assert.deepEqual(daysOf(months, 0, 3, days), { from: "2026-01-20", to: "2026-04-01" });
  });

  test("knows which months a range touches", () => {
    assert.deepEqual(touched(months, "2026-02-09", "2026-04-01"), [1, 3]);
    assert.deepEqual(touched(months, "2025-01-01", "2027-01-01"), [0, 3]);
  });
});

describe("headerName", () => {
  test("carries any file name as base64 of its UTF-8", () => {
    const name = "Bestellungen für Zoë.zip";
    assert.equal(Buffer.from(headerName(name), "base64").toString("utf8"), name);
  });
});
