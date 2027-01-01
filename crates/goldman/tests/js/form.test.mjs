import "./support.mjs";
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import { missing, refusal } from "../../ui/js/form.js";

describe("missing", () => {
  test("missing names one field, or each of several", () => {
    assert.equal(missing(["Allocation"]), "Give a value for Allocation.");
    assert.equal(missing(["Name", "Allocation"]), "Give a value for Name and Allocation.");
    assert.equal(missing(["A", "B", "C"]), "Give a value for A, B and C.");
  });
});

describe("refusal", () => {
  test("the server or the app turning the value down is one", () => {
    assert.equal(refusal({ kind: "api", status: 422 }), true);
    assert.equal(refusal({ kind: "invalid" }), true);
  });

  test("no answer, a server's failure and any other error are not", () => {
    assert.equal(refusal({ kind: "unreachable" }), false);
    assert.equal(refusal({ kind: "api", status: 500 }), false);
    assert.equal(refusal({ kind: "api", status: 401 }), false);
    assert.equal(refusal(new Error("no")), false);
  });
});
