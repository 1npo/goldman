import "./support.mjs";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";

import { aboutHints, engineName, inlineMarkdown, releases } from "../../ui/js/about.js";
import { markupOf } from "./markup.mjs";

const CHANGELOG = `# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Added

- Not out yet.

## [1.1.0] - 2026-02-03

### Added

- A first line
  that goes on.

### Fixed

- A fix.

## [1.0.0] - 2026-01-02

The first release.

[unreleased]: https://example.com/compare/v1.1.0...HEAD
[1.1.0]: https://example.com/compare/v1.0.0...v1.1.0
`;

const PARSED = [
  { version: "1.1.0", date: "2026-02-03", sections: [
    { name: "Added", items: ["A first line that goes on."] },
    { name: "Fixed", items: ["A fix."] },
  ] },
  { version: "1.0.0", date: "2026-01-02", sections: [{ name: "", items: ["The first release."] }] },
];

describe("releases", () => {
  test("gives the dated releases, without Unreleased or the links", () => {
    const found = releases(CHANGELOG);

    assert.deepEqual(found, PARSED);
  });

  test("reads a checkout with CRLF line ends the same", () => {
    const found = releases(CHANGELOG.replaceAll("\n", "\r\n"));

    assert.deepEqual(found, PARSED);
  });
});

describe("the repository's changelog", () => {
  const changelog = readFileSync(new URL("../../../../CHANGELOG.md", import.meta.url), "utf8");

  test("has every release in the form About reads", () => {
    const headings = changelog.split(/\r?\n/).filter((line) => line.startsWith("## ") && line !== "## [Unreleased]");

    const found = releases(changelog);

    assert.equal(found.length, headings.length);
  });

  test("has no block that About cannot show", () => {
    // Nested lists, numbered lists, quotes, tables, fences, and deeper headings.
    const blocks = changelog.split(/\r?\n/).filter((line) => /^(\s+[-*] |\s*\d+\. |\s*[>|]|\s*```|####)/.test(line));

    assert.deepEqual(blocks, []);
  });
});

describe("engineName", () => {
  test("names the engine of each system", () => {
    const names = ["linux", "windows", "macos"].map((os) => engineName(os, "1.2"));

    assert.deepEqual(names, ["WebKitGTK 1.2", "WebView2 1.2", "WKWebView 1.2"]);
  });

  test("keeps what is known when the rest is not", () => {
    const names = [engineName("linux", null), engineName("plan9", "1.2"), engineName(undefined, undefined)];

    assert.deepEqual(names, ["WebKitGTK", "1.2", "Unknown"]);
  });
});

describe("inlineMarkdown", () => {
  test("shows code, bold, and a link's text, and escapes the rest", () => {
    const markup = markupOf(inlineMarkdown("**Breaking:** `rules <add>` [docs](https://example.com) <b>"));

    assert.equal(markup, "<strong>Breaking:</strong> <code>rules &lt;add&gt;</code> docs &lt;b&gt;");
  });
});

describe("aboutHints", () => {
  const keys = (hints) => hints.flatMap(([k]) => k);

  test("lists what opens, and ESC last", () => {
    assert.deepEqual(keys(aboutHints(null, true)), ["C", "L", "O", "ESC"]);
  });

  test("adds the moving keys while a text is shown", () => {
    for (const open of ["changelog", "license"]) {
      assert.deepEqual(keys(aboutHints(open, true)), ["C", "L", "O", "↑", "↓", "PgUp", "PgDown", "Home", "End", "ESC"]);
    }
  });

  test("leaves out the texts it does not have", () => {
    assert.deepEqual(keys(aboutHints(null, false)), ["O", "ESC"]);
  });
});
