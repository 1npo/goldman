// Times the Transactions page with a long table, and System with a busy log, and logs what it finds, one
// `SPEED name value limit` a line: scripts/ui-speed.sh runs the app with
// GOLDMAN_UI_SPEED_CHECK set, which loads this, and fails on a value past its limit.

import { $, $$ } from "./dom.js";
import { api, invoke } from "./tauri.js";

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

/** Goes to `page`: whether the old page was ever seen after the new title, or a frame flashed back. */
async function change(app, page) {
  const view = $("#view");
  const title = $("#view-title").textContent;
  const old = view.firstElementChild;
  let mixed = 0, back = 0, last = 1, fading = "out";
  let done = 0;
  const begun = performance.now();
  const going = app.go(page).then(() => { done = performance.now() - begun; });
  for (let end = performance.now() + 1500, rest = 12; performance.now() < end && rest; done && rest--) {
    await frame();
    const seen = Number(getComputedStyle(view).opacity);
    const swapped = $("#view-title").textContent !== title;
    if (swapped === (old === view.firstElementChild) && seen > 0.02) mixed++;
    if (swapped && fading === "out") [fading, last] = ["in", 0];
    if (fading === "out" ? seen > last + 0.02 : seen < last - 0.02) back++;
    last = seen;
  }
  await going;
  return { mixed, back, took: done };
}

async function check(app) {
  // Twice around: the first time each page's code and texts are new.
  let mixed = 0, back = 0;
  const took = [];
  await app.go("system");
  await wait(300);
  for (const page of ["budgets", "transactions", "budgets", "transactions", "system", "transactions"]) {
    const found = await change(app, page);
    mixed += found.mixed;
    back += found.back;
    took.push(found.took);
  }
  await report("page-change-frames-of-both", mixed, 0);
  await report("page-change-flashes", back, 0);
  await report("page-change-ms", median(took), 200);
  // The label under the app's name has as much room on either side as the groups have.
  const lineOf = (h3) => (topOf(h3) + bottomOf(h3)) / 2 - parseFloat(getComputedStyle(h3).lineHeight) / 2;
  const groups = $$("#nav > [role=group]");
  const gap = lineOf($("h3", groups[1])) - bottomOf($("li:last-child a", groups[0]));
  const above = topOf($("#server-label")) - bottomOf($("#app-version")), below = lineOf($("h3", groups[0])) - bottomOf($("#server-label"));
  await report("server-label-room-off-px", Math.max(Math.abs(above - gap), Math.abs(below - gap)), 1);
  const rectOf = (selector) => $(selector).getBoundingClientRect();
  const midX = (r) => r.left + r.width / 2, midY = (r) => r.top + r.height / 2;
  await report("server-label-misaligned-px", Math.max(
    Math.abs(midX(rectOf("#server-label .dot")) - midX(rectOf(".brand .logo"))),
    Math.abs(rectOf(".conn-text").left - rectOf(".app-name").left),
    Math.abs(midY(rectOf("#server-label .env-pill")) - midY(rectOf("#server-label .dot")))), 1);
  // The last page asked for wins, however fast.
  app.go("budgets");
  app.go("system");
  await app.go("transactions");
  await wait(1500);
  await report("last-page-asked-for-not-shown", app.view.id === "transactions" && $("#view-title").textContent === "Transactions" ? 0 : 1, 0);

  // Every transaction is there: the newest come first, then the rest under them.
  const { view } = app, { table } = view;
  const all = await api("GET", "/transactions?limit=1000000000");
  const total = all.length;
  await report("rows-never-loaded", total - table.order.length, 0);
  // As while the older ones are on their way, with the reader already far down the first.
  table.setRows(all.slice(0, 500));
  view.draw();
  $("#view").scrollTop = 6000;
  await wait(300);
  const early = rows().find((tr) => topOf(tr) > 300);
  const [key, was] = [early.dataset.key, topOf(early)];
  await view.loadRest(async () => all, view.filters, view.loading, view.mounted.signal);
  await wait(200);
  await report("older-rows-moved-page-px", Math.abs(topOf($(`#txn-table tr[data-key="${CSS.escape(key)}"]`)) - was), 2);
  // Scrolled to the end as a person does it, the oldest is there.
  for (let i = 0; i < 20; i++) {
    $("#view").scrollTop = $("#view").scrollHeight;
    await frame();
  }
  await wait(100);
  await report("oldest-not-at-the-end", rows().at(-1).dataset.key === table.key(table.order.at(-1)) && bottomOf(rows().at(-1)) <= bottomOf($("#view")) ? 0 : 1, 0);
  $("#view").scrollTop = 0;
  await wait(300);
  await say(`window ${innerWidth}x${innerHeight}, ${table.order.length} transactions, ${document.querySelectorAll("*").length} elements`);
  await report("rows-short-of-2000", Math.max(0, 2000 - table.order.length), 0);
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
    // Within the page: a banner that arrives meanwhile moves the page itself, rightly.
    const place = topOf($("#log-lines")) - topOf(page), pageTop = topOf(page);
    await system.refresh();
    await wait(50);
    moved = Math.max(moved, Math.abs(topOf($("#log-lines")) - topOf(page) - place));
    if (topOf(page) !== pageTop) await say(`a banner came or went: ${topOf(page) - pageTop} px`);
  }
  // Answers that come together each say what the banners say: none may take them down.
  let taken = 0;
  const watch = new MutationObserver(() => { taken += 1; });
  app.notices = new Map();
  await api("GET", "/status");
  watch.observe($("#banners"), { childList: true });
  for (let i = 0; i < 5; i++) await Promise.all(["/status", "/schedule", "/jobs", "/clients"].map((path) => api("GET", path)));
  watch.disconnect();
  await report("banners-redrawn", taken, 1); // one may really come
  // The sidebar and the banners are drawn again now and then, too.
  page.scrollTop = page.scrollHeight;
  const bottom = page.scrollTop;
  app.setBindings(app.bindings);
  await wait(50);
  moved = Math.max(moved, Math.abs(page.scrollTop - bottom));
  await report("system-refresh-moved-px", moved, 2);
  // While a card is read, its section's title is at the top and its own right beneath.
  let loose = 0;
  for (const title of $$(".about-card > header")) {
    const heading = title.closest(".about-section").querySelector("h2");
    const card = title.parentElement.getBoundingClientRect();
    if (card.height < 200) continue;
    page.scrollTop += card.top - topOf(page) + 60;
    await wait(50);
    if (page.scrollTop + page.clientHeight >= page.scrollHeight - 1) continue; // as far as it goes
    loose = Math.max(loose, Math.abs(topOf(heading) - topOf(page)), Math.abs(topOf(title) - bottomOf(heading)));
  }
  await report("titles-off-their-place-px", loose, 1.5);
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
  // On Settings, the fields of a row are as far apart as each other, and so are a card's parts.
  await app.go("settings");
  for (let i = 0; i < 40 && !$("#pay-next .sum-card"); i++) await wait(50);
  const between = (left, right) => rectOf(right).left - rectOf(left).right;
  await report("settings-fields-uneven-px", Math.abs(between("#pay-every", "#pay-day") - between("#pay-day", ".payday-early")), 1);
  const parts = [
    topOf($(".payday-fields")) - bottomOf($("#paydays-title")),
    topOf($("#pay-next .sum-card")) - bottomOf($(".payday-fields")),
    topOf($("#key-filter")) - bottomOf($("#reset-all")),
    topOf($(".keys-table")) - bottomOf($("#key-filter")),
  ];
  await report("settings-parts-uneven-px", Math.max(...parts) - Math.min(...parts), 1);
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
