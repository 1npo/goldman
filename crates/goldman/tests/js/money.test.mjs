import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import {
  amountOf, axisMoney, cents, centsOf, change, money, percent, typedCents,
} from "../../ui/js/format.js";

const usd = (amount) => ({ amount, currency: "USD" });

test("money is formatted from the server's text", () => {
  const cases = [
    ["0.00", "$0.00"], ["5", "$5.00"], ["7.5", "$7.50"], ["1234.56", "$1,234.56"],
    ["-12.00", "−$12.00"], ["-0.01", "−$0.01"], ["+2.50", "$2.50"],
    ["1234567890123.99", "$1,234,567,890,123.99"],
  ];
  for (const [amount, shown] of cases) assert.equal(money(usd(amount)), shown, amount);
  assert.equal(money({ amount: "1234.50", currency: "EUR" }), "€1,234.50");
  assert.equal(money({ amount: "1234", currency: "JPY" }), "¥1,234");
  assert.equal(money(null), "—");
  assert.equal(money(undefined), "—");
});

test("whole cents and the server's amounts convert both ways", () => {
  for (const [n, amount] of [[0, "0.00"], [5, "0.05"], [-1, "-0.01"], [-1250, "-12.50"], [123456, "1234.56"]]) {
    assert.deepEqual(cents(n), usd(amount));
    assert.equal(centsOf(usd(amount)), n);
  }
  assert.deepEqual(cents(100.6, "EUR"), { amount: "1.01", currency: "EUR" });
  // Cents that binary fractions would get wrong.
  for (const amount of ["0.29", "0.57", "1.13", "-4.35", "1000000.07"]) {
    assert.equal(cents(centsOf(usd(amount))).amount, amount);
  }
  assert.equal(centsOf(usd("0.10")) + centsOf(usd("0.20")), 30);
  assert.ok(Number.isNaN(centsOf(null)));
  assert.ok(Number.isNaN(amountOf(undefined)));
  assert.equal(amountOf(usd("-3.50")), -3.5);
});

// The cases of tests/unit/domain/money.rs: the dialog reads an amount as the server does.
test("a typed amount is read as Money::parse reads it", () => {
  const good = [
    ["12.34", 1234], ["-0.01", -1], ["1,234.56", 123456], ["$5", 500], ["-$3.00", -300],
    ["$-3.00", -300], ["0", 0], ["7.5", 750], [".99", 99], ["  42.00 ", 4200],
    ["1,000,000", 100000000], ["+2.50", 250],
  ];
  for (const [text, n] of good) assert.equal(typedCents(text), n, JSON.stringify(text));
  const bad = [
    "1.234", "abc", "", "$", "1,23.00", "12,34", "1.2.3", "--1", "1e3", "NaN", "5$", "+-1",
    "-$-1", "1,234,56", "5.", ".", "-", "$ 5", "0x10",
  ];
  for (const text of bad) assert.equal(typedCents(text), null, JSON.stringify(text));
});

test("fractions read as whole percents", () => {
  assert.equal(percent(0.534), "53%");
  assert.equal(percent(-0.05), "−5%");
  assert.equal(change(0.12), "+12%");
  assert.equal(change(-0.05), "−5%");
  assert.equal(change(0.001), "0%");
  for (const none of [null, undefined, NaN]) assert.equal(change(none), "—");
});

test("an axis label is compact unless the labels are close together", () => {
  assert.equal(axisMoney(1200), "$1.2K");
  assert.equal(axisMoney(21140, 20), "$21,140");
  // Older ICU writes "$50.0" here: the labels are the engine's own.
  assert.match(axisMoney(50, 10), /^\$50(\.0)?$/);
});
