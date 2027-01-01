import "./support.mjs";
import assert from "node:assert/strict";
import { afterEach, describe, test } from "node:test";

import { announce, escape, focusAwaited, focusMatch, html, messageOf, raw, render, textLength, toastDuration } from "../../ui/js/dom.js";
import { markupOf } from "./markup.mjs";

test("escape covers text and quoted attributes", () => {
  assert.equal(escape(`<a href="x" title='y'>&</a>`), "&lt;a href=&quot;x&quot; title=&#39;y&#39;&gt;&amp;&lt;/a&gt;");
  assert.equal(escape(null), "");
  assert.equal(escape(undefined), "");
  assert.equal(escape(0), "0");
});

test("html escapes every value that isn't markup", () => {
  const name = `<img src=x onerror="a()">`;
  const escaped = "&lt;img src=x onerror=&quot;a()&quot;&gt;";
  assert.equal(markupOf(html`<p title="${name}">${name}</p>`), `<p title="${escaped}">${escaped}</p>`);
  assert.equal(markupOf(html`<ul>${[name, html`<li>${"a&b"}</li>`]}</ul>`), `<ul>${escaped}<li>a&amp;b</li></ul>`);
  assert.equal(markupOf(html`${raw("<br>")}`), "<br>");
  assert.equal(markupOf(html`[${false}${null}${undefined}${""}${0}]`), "[0]");
  // Only raw() makes markup: an object from the server that looks like it does not.
  assert.equal(markupOf(html`${JSON.parse(`{"raw":"<b>"}`)}`), "[object Object]");
});

test("textLength counts what shows", () => {
  assert.equal(textLength(html`<p>ab <b>cd</b></p>`), 4);
});

describe("announce", () => {
  const { getElementById, querySelectorAll } = globalThis.document;
  afterEach(() => Object.assign(globalThis.document, { getElementById, querySelectorAll }));

  test("announce puts the text in the page's live region, if it has one", () => {
    globalThis.document.querySelectorAll = () => [];
    const region = { textContent: "" };
    globalThis.document.getElementById = (id) => (id === "announcer" ? region : null);
    announce("3 selected");
    globalThis.document.getElementById = () => null;
    announce("no page to say it on");

    assert.equal(region.textContent, "3 selected");
  });

  test("announce speaks in the open dialog, which makes the page's region inert", () => {
    const inPage = { textContent: "" };
    const inDialog = { textContent: "" };
    const dialog = { querySelector: (selector) => (selector === ".announcer" ? inDialog : null) };
    globalThis.document.getElementById = () => inPage;
    globalThis.document.querySelectorAll = () => [dialog];
    announce("2 results");
    globalThis.document.querySelectorAll = () => [];

    assert.deepEqual([inDialog.textContent, inPage.textContent], ["2 results", ""]);
  });
});

// UI-B012
describe("toastDuration", () => {
  test("toastDuration keeps errors, warnings, and toasts with a button until closed", () => {
    const action = { label: "Undo", run() {} };

    assert.equal(toastDuration("error", undefined), -1);
    assert.equal(toastDuration("error", 12000), -1);
    assert.equal(toastDuration("warning", undefined), -1);
    assert.equal(toastDuration("success", 12000, action), -1);
    assert.equal(toastDuration("info", undefined, action), -1);
  });

  test("toastDuration leaves a plain confirmation to fade", () => {
    assert.equal(toastDuration("success", undefined), undefined);
    assert.equal(toastDuration("info", 12000), 12000);
    assert.equal(toastDuration("loading", undefined), undefined);
  });
});

test("messageOf takes an error or anything thrown", () => {
  assert.equal(messageOf(new Error("no")), "no");
  assert.equal(messageOf("no"), "no");
});

// UI-B013
describe("focusMatch", () => {
  const keys = [null, "#add", "key-add:app.quit", "key-add:app.refresh", "key-reset:app.refresh"];

  test("the same control takes the focus", () => {
    assert.equal(focusMatch("#add", keys), 1);
    assert.equal(focusMatch("key-add:app.refresh", keys), 3);
  });

  test("a list's control whose item is gone goes to the same control of the first item", () => {
    assert.equal(focusMatch("key-add:view.alerts", keys), 2);
    assert.equal(focusMatch("key-reset:app.quit", keys), 4);
  });

  test("nothing takes the focus of a control that is gone and in no list", () => {
    assert.equal(focusMatch("#retry", keys), -1);
    assert.equal(focusMatch("key-remove:q", keys), -1);
    assert.equal(focusMatch(null, keys), -1);
  });
});

describe("render", () => {
  const { body: realBody, getElementById } = globalThis.document;
  afterEach(() => Object.assign(globalThis.document, { body: realBody, getElementById }));

  /** A stand-in for a control, keyed by `id` or `focus`, that takes the focus. */
  const control = ({ id = "", focus, disabled = false }) => ({
    id, disabled, dataset: focus ? { focus } : {}, closest: () => null, matches: () => true,
    focus(options) {
      globalThis.document.activeElement = this;
      this.options = options;
    },
  });

  /**
   * Redraws an element holding `before`, the first of them focused, into `after`, and
   * answers the body and the page's heading.
   */
  async function redraw(before, after, { then = () => {} } = {}) {
    const body = {};
    const heading = control({ id: "view-title" });
    let held = before;
    const element = {
      contains: (node) => held.includes(node),
      querySelectorAll: (selector) => (selector === "[id], [data-focus]" ? held : []),
      closest: () => null,
      set innerHTML(markup) {
        held = after;
        globalThis.document.activeElement = body;
      },
    };
    globalThis.document.body = body;
    globalThis.document.getElementById = (id) => (id === "view-title" ? heading : null);
    globalThis.document.activeElement = before[0];
    render(element, html``);
    then();
    await null;
    const active = globalThis.document.activeElement;
    delete globalThis.document.activeElement;
    return { active, heading };
  }

  test("the focus stays on the control with the same id, shown as it was", async () => {
    const after = [control({ id: "add" }), control({ id: "sync" })];

    const { active } = await redraw([control({ id: "sync" })], after);

    assert.equal(active, after[1]);
    assert.deepEqual(active.options, { preventScroll: true, focusVisible: true });
  });

  test("a list's control whose item is gone leaves the focus to the first item's", async () => {
    const after = [control({ focus: "nav:budgets" }), control({ focus: "clear:text" }), control({ focus: "clear:dates" })];

    const { active } = await redraw([control({ focus: "clear:account" })], after);

    assert.equal(active, after[1]);
  });

  test("with the control gone and no list, the page's heading takes the focus", async () => {
    const { active, heading } = await redraw([control({ id: "retry" })], [control({ id: "add" })]);

    assert.equal(active, heading);
    assert.equal(heading.tabIndex, -1);
  });

  test("until a keyed control has its focus back, the focus is awaited", async () => {
    let during = false;
    let row = true;

    await redraw([control({ focus: "period-step:0" })], [control({ focus: "period-step:-1" })], { then: () => { during = focusAwaited(); } });
    await redraw([control({})], [], { then: () => { row = focusAwaited(); } });

    assert.deepEqual([during, row, focusAwaited()], [true, false, false]);
  });

  test("a disabled control doesn't take the focus", async () => {
    const { active, heading } = await redraw([control({ id: "next" })], [control({ id: "next", disabled: true })]);

    assert.equal(active, heading);
  });

  test("focus the caller moves itself, such as to a table's row, is left there", async () => {
    const row = control({});

    const { active } = await redraw([control({})], [], { then: () => row.focus() });

    assert.equal(active, row);
  });
});
