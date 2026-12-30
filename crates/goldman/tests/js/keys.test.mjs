import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import { escape } from "../../ui/js/dom.js";
import { keysMarkup, strokeOf } from "../../ui/js/keys.js";

test("key presses are written as src/ui/keys.rs writes them", () => {
  const cases = [
    [{ key: "g" }, "G"],
    [{ key: "G", shiftKey: true }, "Shift+G"],
    [{ key: "k", ctrlKey: true }, "Ctrl+K"],
    [{ key: "?", shiftKey: true }, "?"],
    [{ key: "&", code: "Digit1", ctrlKey: true, shiftKey: true }, "Ctrl+1"],
    [{ key: "ArrowUp", shiftKey: true }, "Shift+ArrowUp"],
    [{ key: " " }, "Space"],
    [{ key: "F5" }, "F5"],
    [{ key: "Enter", altKey: true, metaKey: true }, "Alt+Meta+Enter"],
    [{ key: "Shift", shiftKey: true }, null],
    [{ key: "MediaPlay" }, null],
  ];
  for (const [event, stroke] of cases) assert.equal(strokeOf(event), stroke, JSON.stringify(event));
});

test("keys show one to a kbd, escaped, with short page names", () => {
  assert.equal(keysMarkup("G <", escape), `<kbd class="kbd">G</kbd> <kbd class="kbd">&lt;</kbd>`);
  assert.equal(keysMarkup("Ctrl+PageDown", escape), `<kbd class="kbd">Ctrl+PgDown</kbd>`);
});
