// What rules, sync results, the schedule, and the theme say and decide.
import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import { delta, parseSyncSummary } from "../../ui/js/results.js";
import { countTiles, isPlaidRule, previewText, whenList, whenText } from "../../ui/js/rules.js";
import { describeWhen } from "../../ui/js/schedule.js";
import { nextBoundary, themeFor } from "../../ui/js/theme.js";
import { markupOf } from "./markup.mjs";

const rule = (...groups) => ({ when: { any: groups.map((all) => ({ all })) } });
const name = (value) => ({ field: "name", op: "contains", value });
const amount = (min, max) => ({ field: "amount", op: "between", min, max });
const plaid = { field: "plaid_pfc", op: "equals", value: "FOOD" };

test("a rule's conditions read as a line", () => {
  assert.match(whenText(rule([name("SAV"), amount("10.00", "50.00")], [amount("1000", null)])),
    /“SAV” and Amount \$10\.00 to \$50\.00 or Amount at least \$1,000\.00$/);
  assert.match(whenText(rule([amount(null, "5.5")])), /^Amount at most \$5\.50$/);
  const list = markupOf(whenList(rule([name("<b>")])));
  assert.match(list, /&lt;b&gt;/);
  assert.doesNotMatch(list, /<b>/);
});

test("a Plaid rule is one category, with or without an amount", () => {
  assert.ok(isPlaidRule(rule([plaid])));
  assert.ok(isPlaidRule(rule([plaid, amount("1", null)])));
  assert.ok(!isPlaidRule(rule([plaid], [plaid])));
  assert.ok(!isPlaidRule(rule([plaid, name("x")])));
  assert.ok(!isPlaidRule(rule()));
});

test("a preview says what a rule would do", () => {
  const p = { matches: 1234, change: 10, already: 0, manual: 2, earlier: 1 };
  assert.equal(previewText(p), "Matches 1,234 transactions: 10 would change; 2 chosen by hand, 1 decided by an earlier rule stay.");
  assert.equal(previewText({ matches: 1, change: 0 }), "Matches 1 transaction: none would change.");
  assert.equal(previewText({ matches: 0 }), "Matches no transaction yet.");
  assert.deepEqual(countTiles(p).map((t) => [t.label, t.value]), [["Will change", 10], ["Earlier rule", 1], ["Set by hand", 2]]);
});

test("an old sync summary becomes rows, or stays text", () => {
  const rows = parseSyncSummary("Bank A: +3 ~1 -0; Bank B: needs a new login; run goldman link; Bank C: failed: timed out: twice");
  assert.deepEqual(rows.map((r) => [r.institution, r.outcome, r.added, r.modified]),
    [["Bank A", "ok", 3, 1], ["Bank B", "needs_login", 0, 0], ["Bank C", "failed", 0, 0]]);
  assert.equal(rows[2].error, "timed out: twice");
  for (const other of ["Nothing to sync", "", null]) assert.equal(parseSyncSummary(other), null);
  assert.match(markupOf(delta(3, "+")), />\+3</);
  assert.match(markupOf(delta(0, "-")), /muted">0</);
});

test("a job's time reads in words", () => {
  const values = { "sync-every-hours": "1", "sync-minute": 5, "report-weekly": "sun 07:05", "report-daily": "07:00", backup: "off" };
  assert.equal(describeWhen("sync-every-hours", values), "Every hour, at :05");
  assert.equal(describeWhen("sync-every-hours", { "sync-every-hours": "6" }), "Every 6 hours, at :00");
  assert.equal(describeWhen("report-weekly", values), "Sunday, 07:05");
  assert.equal(describeWhen("report-weekly", { "report-weekly": "07:05" }), "Monday, 07:05");
  assert.equal(describeWhen("report-daily", values), "07:00");
  assert.equal(describeWhen("backup", values), "Off");
});

test("the theme follows the choice, the desktop, or the clock", () => {
  const hours = { day: "07:00", dusk: "18:00", night: "21:00" };
  const at = (h, m = 0) => new Date(2026, 11, 30, h, m);
  const theme = (choice, now, dark = false) => themeFor(choice, { dark, now, hours });
  assert.equal(theme("dusk", at(9)), "dusk");
  assert.equal(theme("system", at(9), true), "night");
  assert.equal(theme("system", at(23)), "day");
  assert.deepEqual([[6, 59], [7, 0], [18, 0], [21, 0]].map(([h, m]) => theme("auto", at(h, m))), ["night", "day", "dusk", "night"]);
  assert.deepEqual(nextBoundary(at(9), hours), at(18));
  assert.deepEqual(nextBoundary(at(21), hours), new Date(2026, 11, 31, 7, 0));
});
