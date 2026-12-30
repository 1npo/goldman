// The webview loads the scripts as they are, with no build step to catch a wrong import, and
// the tests load only some of them. So every name a script imports must be one its source
// exports.
import { UI } from "./support.mjs";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const scripts = ["", "views/"].flatMap((folder) => readdirSync(new URL(folder || "./", UI))
  .filter((file) => file.endsWith(".js"))
  .map((file) => new URL(`${folder}${file}`, UI)));

function exportsOf(url) {
  const source = readFileSync(url, "utf8");
  return new Set([...source.matchAll(/^export (?:async )?(?:function|const|let|class) ([\w$]+)/gm)].map((m) => m[1]));
}

test("every imported name is exported", () => {
  let checked = 0;
  for (const script of scripts) {
    const source = readFileSync(script, "utf8");
    for (const [, names, from] of source.matchAll(/^import\s*\{([^}]*)\}\s*from\s*"(\.[^"]+)";/gm)) {
      const exported = exportsOf(new URL(from, script));
      for (const name of names.split(",").map((n) => n.trim().split(/\s+as\s+/)[0]).filter(Boolean)) {
        assert.ok(exported.has(name), `${script.pathname}: ${from} exports no ${name}`);
        checked += 1;
      }
    }
  }
  assert.ok(checked > 100, `only ${checked} imports found`);
});
