import "./support.mjs";
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import { accountsIn } from "../../ui/js/views/balances.js";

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
