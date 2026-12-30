import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import { duration, reasonOf, size } from "../../ui/js/format.js";

test("a duration is its two largest units", () => {
  const cases = [
    [-5, "0.0 s"], [400, "0.4 s"], [12_000, "12 s"], [125_000, "2 min 5 s"],
    [3_600_000, "1 h"], [3_605_000, "1 h"], [273_600_000, "3 d 4 h"],
  ];
  for (const [ms, shown] of cases) assert.equal(duration(ms), shown, String(ms));
});

test("a file's size is in the unit that keeps it short", () => {
  const cases = [[0, "0 B"], [999, "999 B"], [1000, "1.0 kB"], [812_000, "812 kB"], [4_200_000, "4.2 MB"], [3e9, "3.0 GB"]];
  for (const [bytes, shown] of cases) assert.equal(size(bytes), shown, String(bytes));
});

test("the reason of a failure drops the bridge's opening", () => {
  const url = "https://server:8765";
  assert.equal(reasonOf({ message: `Cannot reach the server at ${url}: timed out` }, url), "timed out");
  assert.equal(reasonOf({ message: "refused" }, url), "refused");
  assert.equal(reasonOf("offline", url), "offline");
});
