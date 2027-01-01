import "./support.mjs";
import assert from "node:assert/strict";
import { afterEach, beforeEach, describe, test } from "node:test";

import { rowName, spokenText, Table } from "../../ui/js/table.js";

/** A stand-in for an element of a cell, or, from a string, for a text node. */
function node(tagName, attributes = {}, ...children) {
  return {
    nodeType: 1,
    tagName,
    hidden: "hidden" in attributes,
    childNodes: children.map((c) => (typeof c === "string" ? { nodeType: 3, textContent: c } : c)),
    getAttribute: (name) => attributes[name] ?? null,
    hasAttribute: (name) => name in attributes,
  };
}

// UI-B014
describe("spokenText", () => {
  test("blocks are read apart, and a word broken for wrapping is not", () => {
    const cell = node("TD", {},
      node("DIV", {}, node("SPAN", {}, "Coffee shop"), node("SPAN", {}, "pending")),
      node("DIV", {}, "FOOD_", node("WBR"), "AND_DRINK"));

    assert.equal(spokenText(cell), "Coffee shop pending, FOOD_AND_DRINK");
  });

  test("a control's label stands for what is in it", () => {
    const cell = node("TD", {}, node("BUTTON", { "aria-label": "Covers 3 purchases" }, "Covers 3", "3"));

    assert.equal(spokenText(cell), "Covers 3 purchases");
  });

  test("a switch reads as yes or no", () => {
    assert.equal(spokenText(node("TD", {}, node("INPUT", { type: "checkbox", checked: "" }))), "yes");
    assert.equal(spokenText(node("TD", {}, node("INPUT", { type: "checkbox" }))), "no");
  });

  test("a row's chevron and what is hidden say nothing", () => {
    const cell = node("TD", {}, "Bank",
      node("BUTTON", { "data-expand": "", "aria-label": "Show Bank in full" }),
      node("SPAN", { hidden: "" }, "not shown"),
      node("SPAN", { "aria-hidden": "true" }, "for the eye"));

    assert.equal(spokenText(cell), "Bank");
  });
});

// UI-B014
describe("rowName", () => {
  test("each column's heading and value are said in order, empty ones left out", () => {
    const name = rowName([
      { label: "Date", text: "2026 Dec 3" },
      { label: "Link", text: "" },
      { label: "Amount", text: "-$4.50" },
      { label: "Budget Category", text: "—" },
    ]);

    assert.equal(name, "Date 2026 Dec 3, Amount -$4.50, Budget Category none");
  });

  test("a tip that repeats the value stands for it", () => {
    const name = rowName([
      { label: "Transaction Category", text: "Coffee", tip: "Coffee · set by hand" },
      { label: "Matches", text: "12", tip: "Matches 12 transactions: 3 would change." },
    ]);

    assert.equal(name, "Transaction Category Coffee · set by hand, Matches 12 transactions: 3 would change.");
  });

  test("a tip that says more follows the value", () => {
    const name = rowName([{ label: "Status", text: "Needs your login", tip: "Sign in again." }]);

    assert.equal(name, "Status Needs your login. Sign in again.");
  });
});

describe("Table.keydown", () => {
  /** A table whose selected row has a chevron, and what clicking it did. */
  function withChevron({ open = false, hidden = false } = {}) {
    let clicks = 0;
    const button = { hidden, getAttribute: () => String(open), click: () => { clicks += 1; } };
    const row = { dataset: { key: "a" }, querySelector: (selector) => (selector === "[data-expand]" ? button : null) };
    const table = new Table({ label: "Rows", columns: [], key: (r) => r.id });
    table.root = { querySelectorAll: () => [row] };
    table.selectedKey = "a";
    const press = (key) => {
      let prevented = false;
      table.keydown({ key, target: { closest: () => null }, preventDefault: () => { prevented = true; } });
      return { clicks, prevented };
    };
    return press;
  }

  const { getElementById, querySelectorAll } = globalThis.document;
  beforeEach(() => Object.assign(globalThis.document, { getElementById: () => null, querySelectorAll: () => [] }));
  afterEach(() => Object.assign(globalThis.document, { getElementById, querySelectorAll }));

  test("Right shows a cut row in full", () => {
    assert.deepEqual(withChevron()("ArrowRight"), { clicks: 1, prevented: true });
  });

  test("Left cuts a row shown in full", () => {
    assert.deepEqual(withChevron({ open: true })("ArrowLeft"), { clicks: 1, prevented: true });
  });

  test("with nothing to show or cut, the key is left to scroll", () => {
    assert.deepEqual(withChevron()("ArrowLeft"), { clicks: 0, prevented: false });
    assert.deepEqual(withChevron({ open: true })("ArrowRight"), { clicks: 0, prevented: false });
    assert.deepEqual(withChevron({ hidden: true })("ArrowRight"), { clicks: 0, prevented: false });
  });
});
