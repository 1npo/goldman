// Times the Transactions page with a long table, and System with a busy log, and logs what it finds, one
// `SPEED name value limit` a line: scripts/ui-speed.sh runs the app with
// GOLDMAN_UI_SPEED_CHECK set, which loads this, and fails on a value past its limit.

import { $, $$ } from "./dom.js";
import { invoke } from "./tauri.js";

const TIMES = 7;

const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const frame = () => new Promise((done) => requestAnimationFrame(done));
const median = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)];
const say = (message) => invoke("log", { level: "warn", message: `SPEED ${message}` });
const report = (name, value, limit) => say(`${name} ${Math.round(value * 10) / 10} ${limit}`);

const rows = () => $$("#txn-table tr[data-key]");
const topOf = (element) => element.getBoundingClientRect().top;
const bottomOf = (element) => element.getBoundingClientRect().bottom;
const widths = () => $$("#txn-table thead th").map((th) => th.getBoundingClientRect().width);

/** Runs `start`: how long until its first frame is done, and the longest frame of the `ms` after. */
async function time(start, ms) {
  await frame();
  const begun = performance.now();
  start();
  await frame();
  await wait(0);
  const first = performance.now() - begun;
  let longest = 0;
  for (let last = await frame(), end = last + ms; last < end;) {
    const now = await frame();
    longest = Math.max(longest, now - last);
    last = now;
  }
  return { first, longest };
}

async function many(start, ms, after = () => {}) {
  const runs = [];
  for (let i = 0; i < TIMES; i++) {
    runs.push(await time(start, ms));
    await wait(100);
    after();
    await wait(250);
  }
  return { first: median(runs.map((r) => r.first)), longest: median(runs.map((r) => r.longest)) };
}

/** Scrolls down and up again, a third of a screen at a frame. */
async function scroll(view, table) {
  const before = widths();
  const found = { longest: 0, blank: 0, jump: 0, drift: 0 };
  const step = Math.round(view.clientHeight / 3);
  for (const by of [step, -step]) {
    let last = await frame();
    for (let i = 0; i < 90; i++) {
      const row = rows().find((tr) => topOf(tr) > view.clientHeight / 2);
      const place = () => topOf(row) + view.scrollTop;
      const was = row && place();
      view.scrollTop += by;
      const now = await frame();
      found.longest = Math.max(found.longest, now - last);
      last = now;
      await wait(0);
      // At the very top the page gives way instead of the rows: see row-window.js.
      if (row?.isConnected && view.scrollTop > 1000) found.jump = Math.max(found.jump, Math.abs(place() - was));
      widths().forEach((w, k) => { found.drift = Math.max(found.drift, Math.abs(w - before[k])); });
      const shown = rows();
      const more = (id, other) => shown.at(id).dataset.key !== table.key(table.order.at(other));
      if ((bottomOf(shown.at(-1)) < bottomOf(view) && more(-1, -1)) || (topOf(shown[0]) > topOf(view) && more(0, 0))) found.blank++;
    }
  }
  return found;
}

async function check(app) {
  await app.go("transactions");
  await wait(1500);
  const { table } = app.view;
  await say(`window ${innerWidth}x${innerHeight}, ${table.order.length} transactions, ${document.querySelectorAll("*").length} elements`);
  await report("rows-short-of-500", 500 - table.order.length, 0);
  await report("rows-in-page", rows().length, 80);

  const slide = await many(() => app.setSidebar(!app.sidebarOpen), 280);
  if (!app.sidebarOpen) app.setSidebar(true);
  await wait(500);
  await report("slide-first-frame-ms", slide.first, 80);
  await report("slide-longest-frame-ms", slide.longest, 34);

  const palette = await many(() => app.palette.toggle(), 100, () => $("#palette").close());
  await report("palette-first-frame-ms", palette.first, 120);

  const scrolled = await scroll($("#view"), table);
  await report("scroll-longest-frame-ms", scrolled.longest, 100);
  await report("scroll-blank-frames", scrolled.blank, 0);
  await report("scroll-row-jump-px", scrolled.jump, 2);
  await report("column-width-drift-px", scrolled.drift, 1);

  // Every row is reached and counted, though few are in the page.
  table.selectKey(table.key(table.order.at(-1)), true);
  await wait(200);
  await report("last-row-without-focus", rows().at(-1) === document.activeElement ? 0 : 1, 0);
  table.checkAll();
  await report("rows-not-checked", table.order.length - table.checkedRows().length, 0);
  table.clearChecked();

  // A busy log, as a server with --log-level DEBUG writes one: 50 batches of 40 lines.
  await app.go("system");
  await wait(1000);
  const system = app.view, page = $("#view");
  await report("system-opened-at-px", page.scrollTop, 0);
  // Drawn again, as when a job ends or the server is back, it stays where it was read.
  let moved = 0;
  for (const part of [0.2, 0.5, 0.8, 1]) {
    page.scrollTop = part * (page.scrollHeight - page.clientHeight);
    await wait(50);
    const place = $("#log-lines").getBoundingClientRect().top;
    await system.refresh();
    await wait(50);
    moved = Math.max(moved, Math.abs($("#log-lines").getBoundingClientRect().top - place));
  }
  await report("system-refresh-moved-px", moved, 2);
  let longest = 0;
  for (let last = await frame(), i = 0; i < 50; i++) {
    const entries = Array.from({ length: 40 }, (_, k) => ({ time: new Date().toISOString(), level: "DEBUG", message: `line ${i}.${k} of a busy log` }));
    system.addLines(entries);
    const now = await frame();
    longest = Math.max(longest, now - last);
    last = now;
  }
  await report("busy-log-longest-frame-ms", longest, 100);
  const box = $("#log-lines");
  await report("busy-log-lines-in-page", box.childElementCount, 500);
  await report("busy-log-px-from-the-end", box.scrollHeight - box.scrollTop - box.clientHeight, 1);
  // Scrolled up, the lines stay in place while more come; back at the end, it follows again.
  box.scrollTop -= 400;
  await wait(100);
  const [place, first] = [box.scrollTop, box.firstElementChild];
  system.addLines([{ time: new Date().toISOString(), level: "INFO", message: "one more" }]);
  await wait(100);
  await report("log-moved-while-read", box.scrollTop === place && box.firstElementChild === first && !system.following && system.behind === 1 ? 0 : 1, 0);
  box.scrollTop = box.scrollHeight;
  await wait(100);
  await report("log-not-followed-again", system.following && $("#log-follow").checked ? 0 : 1, 0);
  const palettes = await many(() => app.palette.toggle(), 100, () => $("#palette").close());
  await report("system-palette-ms", palettes.first, 120);
  await say("done");
}

/** Runs the check once the app has settled. */
export async function speedCheck(app) {
  await wait(2500);
  try {
    await check(app);
  } catch (e) {
    await say(`error ${e.message}`);
  }
}
