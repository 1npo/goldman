import "./support.mjs";
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import { overview, sums } from "../../ui/js/overview.js";
import { markupOf } from "./markup.mjs";

const usd = (amount) => ({ amount, currency: "USD" });

const plan = (changes = {}) => ({
  expected_income: usd("5000.30"), income: usd("2500.10"),
  interest: { expected: usd("10.10"), received: usd("0.20") },
  spending_cap: usd("3000.00"), spent: usd("3100.29"),
  contribution_target: usd("500.00"), contributed: usd("800.00"),
  unallocated: usd("200.00"),
  sources: [
    { kind: "paychecks", expected: usd("4900.20"), received: usd("2450.05") },
    { kind: "other", expected: usd("100.10"), received: usd("50.05") },
  ],
  upcoming: [{ date: "2026-01-15", name: "<Employer>", amount: usd("2450.10") }],
  ...changes,
});

test("the month's sums add up in whole cents", () => {
  const m = sums(plan());
  assert.deepEqual(m.income, { plan: 500030, actual: 250010 });
  assert.deepEqual(m.interest, { plan: 1010, actual: 20 });
  assert.deepEqual(m.spend, { plan: 350000, actual: 390029 });
  assert.deepEqual(m.left, { plan: 151040, actual: -139999 });
  assert.ok(m.over);
  assert.deepEqual(m.sources.map((s) => [s.name, s.plan, s.actual]),
    [["Paychecks", 490020, 245005], ["Other", 10010, 5005]]);
  const [spend, give] = m.groups;
  assert.deepEqual(spend.parts.map((p) => [p.name, p.actual]), [["Budget", 300000], ["Excess", 10029]]);
  assert.deepEqual(give.parts.map((p) => [p.name, p.actual]), [["Target", 50000], ["Surplus", 20000], ["Excess", 10000]]);
  assert.equal(give.state, "gain");
});

test("contributions fall short, are met, or are left out", () => {
  const give = (changes) => sums(plan(changes)).groups.find((g) => g.kind === "give");
  assert.equal(give({ contributed: usd("499.99") }).state, "short");
  assert.equal(give({ contributed: usd("500.00") }).state, "met");
  const none = usd("0.00");
  assert.equal(give({ contribution_target: none, contributed: none, unallocated: usd("-5.00") }), undefined);
});

test("the card shows the sums and escapes names", () => {
  const card = markupOf(overview(plan(), () => ""));
  assert.match(card, /\$5,000\.30/);
  assert.match(card, /−\$1,399\.99/);
  assert.match(card, /&lt;Employer&gt;/);
  assert.doesNotMatch(card, /<Employer>|NaN|undefined/);
});

describe("overview's keyboard stops", () => {
  test("what a bar's piece and the expected income tell, the keyboard reaches", () => {
    const card = markupOf(overview(plan(), () => ""));

    assert.match(card, /tabindex="0" role="img" data-focus="month-part:over-Excess" aria-label="Excess: \$100\.29"/);
    assert.match(card, /tabindex="0" role="img" data-focus="income-received" aria-label="Received \$2,500\.10"/);
    assert.match(card, /tabindex="0" role="group" data-focus="expected-income" title="Still expected/);
    assert.doesNotMatch(markupOf(overview(plan({ upcoming: [] }), () => "")), /expected-income/);
  });
});
