import "./support.mjs";
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import { accountsIn, isWithin, rangeButton } from "../../ui/js/views/balances.js";
import { dayNumber } from "../../ui/js/chart.js";
import { markupOf } from "./markup.mjs";

const held = (liability, worth = { amount: "1.00", currency: "USD" }) => ({ liability, worth });

describe("accountsIn", () => {
  test("counts the accounts on its own side", () => {
    const rows = [held(false), held(false), held(false), held(true)];

    assert.equal(accountsIn(rows, false), "across 3 accounts");
    assert.equal(accountsIn(rows, true), "in 1 account");
  });

  test("leaves out an account with nothing in the figure", () => {
    const rows = [held(false), held(false, null), held(true, null)];

    assert.equal(accountsIn(rows, false), "in 1 account");
    assert.equal(accountsIn(rows, true), "across 0 accounts");
  });

  test("counts an account that holds nothing", () => {
    const rows = [held(true, { amount: "0.00", currency: "USD" })];

    assert.equal(accountsIn(rows, true), "in 1 account");
  });
});

describe("the range", () => {
  test("holds its first and last day, and nothing outside", () => {
    const view = [dayNumber("2026-03-02"), dayNumber("2026-03-04")];

    const held = ["2026-03-01", "2026-03-02", "2026-03-04", "2026-03-05"].map((d) => isWithin(d, view));

    assert.deepEqual(held, [false, true, true, false]);
  });

  test("a button past the readings can be reached and says why", () => {
    const button = markupOf(rangeButton({ id: "1y", label: "1Y", name: "One year", open: false }));

    assert.match(button, /aria-disabled="true" title="The readings don't go back that far"/);
    assert.doesNotMatch(button, / disabled/);
  });

  test("a button within the readings is not disabled", () => {
    const button = markupOf(rangeButton({ id: "1m", label: "1M", name: "One month", open: true }));

    assert.doesNotMatch(button, /disabled|title=/);
  });
});
