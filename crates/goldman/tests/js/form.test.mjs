import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import { missing } from "../../ui/js/form.js";

test("missing names one field, or each of several", () => {
  assert.equal(missing(["Allocation"]), "Give a value for Allocation.");
  assert.equal(missing(["Name", "Allocation"]), "Give a value for Name and Allocation.");
  assert.equal(missing(["A", "B", "C"]), "Give a value for A, B and C.");
});
