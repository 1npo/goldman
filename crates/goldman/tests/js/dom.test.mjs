import "./support.mjs";
import assert from "node:assert/strict";
import { test } from "node:test";

import { announce, escape, html, messageOf, raw, textLength } from "../../ui/js/dom.js";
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

test("announce puts the text in the page's live region, if it has one", () => {
  const region = { textContent: "" };
  globalThis.document.getElementById = (id) => (id === "announcer" ? region : null);
  announce("3 selected");
  globalThis.document.getElementById = () => null;
  announce("no page to say it on");

  assert.equal(region.textContent, "3 selected");
});

test("messageOf takes an error or anything thrown", () => {
  assert.equal(messageOf(new Error("no")), "no");
  assert.equal(messageOf("no"), "no");
});
