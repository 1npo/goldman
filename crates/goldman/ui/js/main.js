// The app shell: navigation, the views, the commands and their keys, the theme, the
// connection state, and the server's live events. Everything the page knows comes
// from the Rust side (tauri.js); see src/ui/bridge.rs and src/ui/app.rs.

import { showAbout } from "./about.js";
import { disconnect } from "./disconnect.js";
import { api, invoke, listen, onNotice } from "./tauri.js";
import { $, $$, announce, closeToasts, escape as escapeHtml, html, messageOf, raw, render, renderChanged, toast } from "./dom.js";
import { pageLoader, spinner } from "./spinner.js";
import { slide } from "./slide.js";
import { icon } from "./icons.js";
import { pageWithKeys, stopGlide } from "./glide.js";
import { KeyEngine, keysMarkup } from "./keys.js";
import { Palette } from "./palette.js";
import { recategorize } from "./recategorize.js";
import { clockTime } from "./format.js";
import { getPref, setPref } from "./prefs.js";
import { syncResultTable } from "./results.js";
import { followScrolling } from "./scrolling.js";
import { appliedTheme, currentTheme, nextBoundary, setAutoHours, setTheme, THEMES } from "./theme.js";
import { hideTooltip, setTip, titleTooltips } from "./tooltip.js";
import { fadeIn, fadeOut } from "./transition.js";
import alerts from "./views/alerts.js";
import analytics from "./views/analytics.js";
import balances from "./views/balances.js";
import budgets from "./views/budgets.js";
import categories from "./views/categories.js";
import institutions from "./views/institutions.js";
import rules from "./views/rules.js";
import connect from "./views/connect.js";
import settings from "./views/settings.js";
import system from "./views/system.js";
import transactions from "./views/transactions.js";

const VIEWS = { budgets, categories, rules, transactions, analytics, balances, alerts, institutions, settings, system, connect };

/** The sidebar's groups, in order: the money itself, what it says, and how it is set up. */
const NAV = [
  { label: "Money", views: ["budgets", "transactions", "balances"] },
  { label: "Insights", views: ["analytics", "alerts"] },
  { label: "Setup", views: ["institutions", "categories", "rules"] },
  { label: "Configuration", views: ["system", "settings"] },
];

/** How long a page may load before the loader shows in place of the page before it (ms). */
const LOADER_AFTER = 200;

/** How long the sidebar slides (`--slide` in app.css). */
const SLIDE_MS = 300;

/** Too little room for the whole sidebar: large system text, mostly (app.css). */
const narrow = matchMedia("(width < 48rem)");

const app = {
  /** From the bridge: {server, theme, auto_hours, app_version, api_version, config_file}. */
  state: null,
  /** From the bridge: {commands, conflicts, warnings}. */
  bindings: { commands: [], conflicts: [], warnings: [] },
  /** The view on screen, and the object it was mounted from. */
  view: null,
  /** `live`, `lost`, `none`, or `connecting`. */
  connection: "connecting",
  connectionMessage: null,
  /** From GET /status: the sidebar's badges and the Plaid environment. */
  status: null,
  /** Whether the sidebar is shown. Only the toggle changes it (never navigation). */
  sidebarOpen: getPref("sidebar", true) !== false,
  /** As sidebarOpen, while the window is narrow: collapsed until asked, and not saved. */
  narrowOpen: false,
  /** The notes from the server's answers, by kind (`warning`, `note`). */
  notices: new Map(),
  keys: null,
  palette: null,

  theme: currentTheme,

  async setTheme(theme) {
    setTheme(theme);
    this.themeChanged();
    try {
      await invoke("set_theme", { theme });
    } catch (e) {
      toast("error", "Theme not saved", messageOf(e));
    }
  },

  /** Redraws what shows the theme choice: the sidebar's picker and the view's own control. */
  themeChanged() {
    if (this.state && this.keys) drawChrome();
    this.view?.themeChanged?.();
  },

  setBindings(bindings) {
    this.bindings = bindings;
    this.keys.setBindings(bindings.commands);
    drawChrome();
  },

  /** Shows view `id`; a view that needs the server shows Connect when there is none. */
  async go(id, options = {}) {
    let view = VIEWS[id];
    if (view.needsServer && !this.state.server) view = VIEWS.connect;
    const root = $("#view");
    const turn = Symbol(id);
    this.going = { turn, id: view.id };
    const latest = () => this.going.turn === turn;
    await fadeOut(root);
    if (!latest()) return; // another page was asked for meanwhile
    this.view?.unmount?.();
    this.view = view;
    drawChrome();
    render(root, pageLoader());
    stopGlide(root);
    root.scrollTop = 0;
    const mounted = (async () => view.mount(root, this, options))();
    // A page that loads quickly fades in at once; for a slow one the loader does first.
    const loaded = mounted.then(() => true, () => true);
    const quick = await Promise.race([loaded, new Promise((done) => setTimeout(done, LOADER_AFTER, false))]);
    if (!latest()) return;
    if (!quick) announce("Loading");
    fadeIn(root);
    try {
      await mounted;
      if (!latest()) return;
      if (!quick) fadeIn(root);
      view.focus?.();
    } catch (e) {
      if (latest()) showFailure(root, e);
    }
  },

  /** Reloads what is on screen, and the sidebar's counts. */
  async refresh() {
    const view = this.view;
    try {
      await Promise.all([
        view?.refresh ? view.refresh(this) : view?.mount($("#view"), this),
        loadStatus(),
      ]);
    } catch (e) {
      showFailure($("#view"), e);
    }
  },

  /** Whether the sidebar is out in full now. */
  sidebarShown() {
    return narrow.matches ? this.narrowOpen : this.sidebarOpen;
  },

  /** Shows or hides the sidebar, and remembers which unless the window is narrow. */
  setSidebar(open) {
    if (narrow.matches) {
      this.narrowOpen = open;
    } else {
      this.sidebarOpen = open;
      setPref("sidebar", open);
    }
    hideTooltip(); // it would stay where the button was
    document.body.classList.add("sidebar-moving");
    clearTimeout(this.sidebarTimer);
    this.sidebarTimer = setTimeout(() => document.body.classList.remove("sidebar-moving"), SLIDE_MS + 30);
    slide($("#main"), applySidebar, SLIDE_MS, getComputedStyle($(".sidebar > nav")).transitionTimingFunction);
  },

  /** After Connect saved a server: reload the state and show the budgets. */
  async connected() {
    this.state = await invoke("state");
    const { state, message } = await invoke("connection");
    this.connection = state;
    this.connectionMessage = message ?? null;
    this.status = null; // another server's, perhaps
    await this.go("budgets");
    loadStatus();
  },

  /** After Disconnect: nothing of the server stays, as if never connected. System shows it. */
  async disconnected() {
    closeToasts(); // their buttons are about the server that is gone
    this.state = await invoke("state");
    this.status = null;
    this.connection = "none";
    this.connectionMessage = null;
    this.notices.clear();
    dismissed.clear();
    await this.go("system");
  },

  /** Runs a command by id, if it can run now: the app's own, or the view's. */
  run(id) {
    if (!enabled(id)) return;
    const view = this.view;
    (async () => (id in COMMANDS ? COMMANDS[id]() : view.commands[id](view)))()
      .catch((e) => toast("error", "That did not work", messageOf(e)));
  },

  /** " (keys)" for a tooltip: the first keys of command `id`, if it has any. */
  keyHint(id) {
    return keyHint(id);
  },
};

/** What each command does. Commands without an entry here are not offered. */
const COMMANDS = {
  "palette.open": () => app.palette.toggle(),
  "view.budgets": () => app.go("budgets"),
  "view.categories": () => app.go("categories"),
  "view.rules": () => app.go("rules"),
  "view.transactions": () => app.go("transactions"),
  "view.analytics": () => app.go("analytics"),
  "view.balances": () => app.go("balances"),
  "view.alerts": () => app.go("alerts"),
  "view.institutions": () => app.go("institutions"),
  "view.settings": () => app.go("settings"),
  "view.keybindings": () => app.go("settings", { section: "keyboard" }),
  "view.system": () => app.go("system"),
  "view.connect": () => app.go("connect"),
  "server.disconnect": () => disconnect(app),
  "view.about": () => showAbout(app.state),
  "view.next": () => stepPage(1),
  "view.previous": () => stepPage(-1),
  "app.refresh": () => app.refresh(),
  "server.sync": () => sync(),
  "classify.reclassify": () => recategorize(),
  "theme.cycle": () => {
    const next = THEMES[(THEMES.indexOf(app.theme()) + 1) % THEMES.length];
    app.setTheme(next);
    const picks = next === "auto" || next === "system"; // a theme, which the toast names too
    toast("info", `Theme: ${next}${picks ? ` (now ${appliedTheme()})` : ""}`);
    if (app.view === settings) settings.draw();
  },
  "sidebar.toggle": () => app.setSidebar(!app.sidebarShown()),
  "app.quit": () => invoke("quit"),
};

/** The sidebar's pages in the order it shows them: the one order next and previous walk. */
const PAGES = NAV.flatMap((group) => group.views);

/** Goes `by` pages on (negative: back) in the sidebar's order, wrapping, skipping pages that can't open now. */
function stepPage(by) {
  const at = PAGES.indexOf(app.going?.id);
  for (let i = 1; i <= PAGES.length; i++) {
    const id = PAGES[(((at < 0 ? (by > 0 ? -1 : 0) : at) + by * i) % PAGES.length + PAGES.length) % PAGES.length];
    if (enabled(`view.${id}`) || !VIEWS[id].needsServer) return app.go(id);
  }
}

/** Commands that need a server can't run without one. */
const NEEDS_SERVER = new Set([
  "view.budgets", "view.categories", "view.rules", "view.transactions", "view.balances", "view.analytics", "view.alerts", "view.institutions", "app.refresh", "server.sync",
  "classify.reclassify", "server.disconnect",
]);

/** Whether command `id` can run now; a view's commands run only in that view. */
function enabled(id) {
  if (id in COMMANDS) return Boolean(app.state?.server || !NEEDS_SERVER.has(id));
  const view = app.view;
  return Boolean(view?.commands?.[id]) && (view.can?.(id) ?? true);
}

let syncing = false;

async function sync() {
  if (syncing) return;
  syncing = true;
  drawChrome();
  const started = toast("loading", "Syncing with the institutions…");
  try {
    const result = await api("POST", "/sync", { refresh: false });
    started?.close?.();
    const notes = [...result.refresh_errors];
    if (result.classified) notes.push(result.classified);
    if (!result.ok && result.error) notes.push(result.error);
    const results = result.item_results ?? [];
    // The table when there are numbers, else the lines of text.
    const body = results.length
      ? html`${syncResultTable(results)}${notes.length ? html`<p class="toast-notes">${notes.join("\n")}</p>` : ""}`
      : [...result.items, ...notes].join("\n") || "Nothing is linked yet.";
    toast(result.ok ? "success" : "error", result.ok ? "Synced" : "The sync did not finish", body, 12000);
  } catch (e) {
    started?.close?.();
    toast("error", "The sync failed", messageOf(e));
  } finally {
    syncing = false;
    drawChrome();
  }
}

/** The status the sidebar shows (the review queue's size, Items that need a login). */
async function loadStatus() {
  const { server } = app.state;
  if (!server) {
    app.status = null;
    return;
  }
  let status = null;
  try {
    status = await api("GET", "/status");
  } catch {
    // The banner says the server is gone.
  }
  if (app.state.server !== server) return; // disconnected, or connected again, meanwhile
  app.status = status;
  drawChrome();
}

function showFailure(root, error) {
  if (error?.kind === "not_connected") {
    app.go("connect");
    return;
  }
  render(root, html`<div class="empty-state failure" role="alert">
    ${raw(icon("circle-alert"))}
    <h2>${error?.kind === "unreachable" ? "Can't reach the server" : "Something went wrong"}</h2>
    <p>${messageOf(error)}</p>
    <button type="button" class="btn" data-variant="outline" id="retry">${raw(icon("refresh-cw"))} Try again</button>
  </div>`);
  $("#retry", root).addEventListener("click", () => app.refresh());
}

/** The first keys of a command, as text, for tooltips. */
function keyHint(id) {
  const keys = app.bindings.commands.find((c) => c.id === id)?.keys ?? [];
  return keys.length ? ` (${keys[0]})` : "";
}

const CONNECTION = {
  live: ["Live", "live"],
  lost: ["Reconnecting…", "lost"],
  none: ["Not connected", "none"],
  connecting: ["Connecting…", "lost"],
};

/** Puts the sidebar (full, or collapsed to its icons) in the state `app.sidebarShown` says. */
function applySidebar() {
  const open = app.sidebarShown();
  document.body.dataset.sidebar = open ? "open" : "closed";
  const toggle = $("#close-sidebar");
  const toggleLabel = open ? "Collapse the sidebar" : "Expand the sidebar";
  setTip(toggle, `${toggleLabel}${keyHint("sidebar.toggle")}`);
  toggle.setAttribute("aria-label", toggleLabel);
  toggle.setAttribute("aria-expanded", String(open));
}

const THEME_BUTTONS = {
  day: ["sun", "Day"],
  dusk: ["sunset", "Dusk"],
  night: ["moon", "Night"],
  auto: ["clock", "Auto"],
  system: ["monitor", "System"],
};

/** What the theme button `name` says it does; auto and system also say what they give now. */
function themeTitle(name) {
  const label = THEME_BUTTONS[name][1];
  if (name === "system") return `${label}: now ${appliedTheme()}`;
  if (name === "auto") {
    const until = nextBoundary(new Date(), app.state.auto_hours);
    return `${label}: now ${appliedTheme()}, until ${clockTime(until)}`;
  }
  return label;
}

/** The sidebar's theme buttons: one radio group, the checked one is the choice. */
function themePicker() {
  const hint = keyHint("theme.cycle");
  const choice = app.theme();
  return html`<div class="segmented theme-picker" id="theme-picker" role="radiogroup" aria-label="Theme">
    ${THEMES.map((t) => html`<button type="button" role="radio" data-theme="${t}" data-focus="theme:${t}"
      aria-checked="${String(choice === t)}" tabindex="${choice === t ? "0" : "-1"}"
      title="${themeTitle(t)}${hint}" aria-label="${themeTitle(t)}">${raw(icon(THEME_BUTTONS[t][0]))}</button>`)}
  </div>`;
}

function wireThemePicker() {
  const buttons = $$("#theme-picker [data-theme]");
  for (const button of buttons) {
    // A click picks a theme; it does not take the keyboard focus from the view.
    button.addEventListener("mousedown", (e) => e.preventDefault());
    button.addEventListener("click", () => {
      // Collapsed, only the theme in use shows, so a click moves on to the next.
      const next = THEMES[(THEMES.indexOf(button.dataset.theme) + 1) % THEMES.length];
      app.setTheme(app.sidebarShown() ? button.dataset.theme : next);
    });
    button.addEventListener("keydown", (e) => {
      const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
      if (!by) return;
      e.preventDefault();
      e.stopPropagation();
      const next = THEMES[(THEMES.indexOf(button.dataset.theme) + by + THEMES.length) % THEMES.length];
      app.setTheme(next); // redraws the picker at once; the focus goes on to the choice
      $(`#theme-picker [data-theme="${next}"]`)?.focus();
    });
  }
}

/** The sidebar, the top bar, and the banners: everything around the view. */
function drawChrome() {
  const keysOf = (id) => app.bindings.commands.find((c) => c.id === id)?.keys[0] ?? "";
  const keysIn = (id) => {
    const keys = keysOf(id);
    return keys ? html`<span class="nav-keys">${raw(keysMarkup(keys, escapeHtml))}</span>` : "";
  };
  const current = app.view?.id;
  const server = app.state.server;
  const review = app.status?.review_count ?? 0;
  const attention = app.status?.attention?.length ?? 0;
  render($("#nav"), html`${NAV.map((group, g) => html`<div role="group" aria-labelledby="nav-${g}">
    <h3 id="nav-${g}">${group.label}</h3>
    <ul>${group.views.map((id) => {
      const view = VIEWS[id];
      const waiting = id === "transactions" && review ? `${review} waiting for a category` : "";
      const badge = waiting ? html`<span class="badge nav-badge" title="${waiting}">${review}</span>` : "";
      // The link's tip says what the badge's does, which the keyboard can't reach.
      const tip = `${view.title}${keyHint(`view.${id}`)}${waiting ? `\n${waiting}` : ""}`;
      return html`<li><a href="#" data-view="${id}" data-focus="nav:${id}" title="${tip}" ${current === id ? raw('aria-current="page"') : ""}
        ${view.needsServer && !server ? raw('aria-disabled="true"') : ""}>
        ${raw(icon(view.icon))}<span class="nav-label">${view.title}</span>${badge}${keysIn(`view.${id}`)}</a></li>`;
    })}</ul></div>`)}`);
  for (const link of $$("[data-view]", $("#nav"))) {
    link.addEventListener("click", (e) => {
      e.preventDefault();
      app.go(link.dataset.view);
    });
  }

  const [label, kind] = CONNECTION[server ? app.connection : "none"];
  const host = server ? new URL(server.url).host : "";
  const environment = server ? app.status?.environment : null;
  // Under the app's name: the connection, and the server and its environment.
  const about = $("#server-label");
  about.dataset.state = kind;
  about.title = [label, host, environment, app.connectionMessage].filter(Boolean).join(" · ");
  // Only when it changed: drawn again, the lost connection's dot would start pulsing again.
  renderChanged(about, html`<span class="dot" aria-hidden="true"></span>
    <span class="conn-text"><strong>${label}</strong>${host ? html`<small>${host}</small>` : ""}</span>${environment ? html`<span class="badge env-pill" data-variant="secondary"
      data-environment="${environment}">${environment}</span>` : ""}`);
  // From the top: the pending chord, Sync, Commands, About, and the theme.
  render($("#nav-footer"), html`
    <span class="chord" id="chord" hidden></span>
    <div class="foot-actions">
      ${server ? html`<button type="button" class="btn foot-button" data-variant="outline" data-size="sm" id="sync" ${syncing ? raw('aria-disabled="true"') : ""}
        title="Sync with the institutions now${keyHint("server.sync")}">
        ${syncing ? spinner() : raw(icon("download"))}<span>${syncing ? "Syncing…" : "Sync"}</span>${keysIn("server.sync")}
      </button>` : ""}
      <button type="button" class="btn foot-button" data-variant="outline" data-size="sm" id="open-palette"
        title="Open the command palette${keyHint("palette.open")}">
        ${raw(icon("command"))}<span>Commands</span>${keysIn("palette.open")}
      </button>
      <button type="button" class="btn foot-button" data-variant="outline" data-size="sm" id="open-about"
        title="About goldman${keyHint("view.about")}">
        ${raw(icon("info"))}<span>About</span>${keysIn("view.about")}
      </button>
    </div>
    ${themePicker()}`);
  wireThemePicker();
  $("#open-palette").addEventListener("click", () => app.palette.toggle());
  $("#sync")?.addEventListener("click", () => sync());
  $("#open-about").addEventListener("click", () => app.run("view.about"));

  $("#app-version").textContent = app.state.app_version;
  $("#view-title").textContent = app.view?.title ?? "";
  const toggle = $("#close-sidebar");
  const toggleKeys = keysOf("sidebar.toggle");
  render(toggle, html`${raw(icon("panel-left"))}${toggleKeys ? html`<kbd class="kbd toggle-keys">${toggleKeys}</kbd>` : ""}`);
  applySidebar();

  const banners = [];
  if (server && app.connection === "lost") {
    banners.push(html`<div class="alert banner" data-variant="destructive" role="alert">
      ${raw(icon("wifi-off"))}<h3>Disconnected from the server</h3>
      <section>${app.connectionMessage ? html`<p>${app.connectionMessage}</p>` : ""}
        <p class="retrying">${spinner()} Retrying</p></section></div>`);
  }
  if (attention) {
    banners.push(html`<div class="alert banner" role="status">${raw(icon("triangle-alert"))}
      <h3>${attention === 1 ? "An institution needs" : `${attention} institutions need`} attention</h3>
      <section><p>${app.status.attention.map((i) => i.institution_name ?? i.item_id).join(", ")}: sign in again in Institutions.</p></section>
      ${app.view?.id === "institutions" ? "" : html`<button type="button" class="btn banner-action" data-variant="outline" data-size="sm" id="go-institutions">Fix login</button>`}</div>`);
  }
  for (const [kind, text] of app.notices) {
    banners.push(html`<div class="alert banner" role="status">${raw(icon(kind === "warning" ? "triangle-alert" : "circle-alert"))}
      <h3>${kind === "warning" ? "The server reports a problem" : "Versions differ"}</h3>
      <section>${text}</section>
      <button type="button" class="btn banner-close" data-variant="ghost" data-size="icon-xs" data-notice="${kind}" data-focus="dismiss:${kind}" aria-label="Dismiss">${raw(icon("x"))}</button></div>`);
  }
  // Only when they changed: without them, even for a moment, the page is taller, and one
  // that is scrolled to its end scrolls up.
  if (!renderChanged($("#banners"), html`${banners}`)) return;
  $("#go-institutions")?.addEventListener("click", () => app.go("institutions"));
  for (const close of $$("[data-notice]", $("#banners"))) {
    close.addEventListener("click", () => {
      app.notices.delete(close.dataset.notice);
      dismissed.add(close.dataset.notice);
      drawChrome();
    });
  }
}

/** Kinds of note the user dismissed; one comes back after it has cleared. */
const dismissed = new Set();

onNotice((notice) => {
  if (!app.state?.server) return; // an answer that arrived after Disconnect
  const now = new Map();
  for (const line of notice?.split("\n") ?? []) {
    // The client writes "warning: …" (from the server) and "note: …" (versions).
    const [, kind, text] = line.match(/^(warning|note): (.*)$/s) ?? [null, "note", line];
    now.set(kind, text);
  }
  for (const kind of dismissed) if (!now.has(kind)) dismissed.delete(kind);
  const shown = new Map([...now].filter(([kind]) => !dismissed.has(kind)));
  if (JSON.stringify([...shown]) !== JSON.stringify([...app.notices])) {
    app.notices = shown;
    drawChrome();
  }
});

/** Several events in a burst (a sync categorizes, links, and finishes) reload once. */
let pending = new Set();
let pendingTimer = null;

function serverEvent(name) {
  pending.add(name);
  clearTimeout(pendingTimer);
  pendingTimer = setTimeout(() => {
    const names = pending;
    pending = new Set();
    const view = app.view;
    if (!view || !app.state.server) return;
    for (const n of names) view.onServerEvent?.(n);
    // Who is connected is only on System, which has heard it.
    names.delete("clients_changed");
    if (!names.size) return;
    if (!view.onServerEvent && view.refresh) view.refresh(app);
    loadStatus();
  }, 250);
}

/** The Link window closed: say what it did, and show the institutions as they are now. */
function linkFinished({ kind, message, warnings }) {
  toast(kind, message, warnings.join("\n"));
  if (app.view === institutions) institutions.refresh().catch((e) => showFailure($("#view"), e));
  loadStatus();
}

async function start() {
  app.state = await invoke("state");
  setAutoHours(app.state.auto_hours);
  document.addEventListener("goldman:themechange", () => app.themeChanged());
  setTheme(app.state.theme);
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.defaultPrevented || app.keys.paused || $("dialog[open]")) return;
    if (!closeToasts()) return;
    e.preventDefault();
    e.stopImmediatePropagation(); // it closes only the toast, not what is under it too
  }, true);
  app.keys = new KeyEngine({
    run: (id) => app.run(id),
    scope: () => app.view?.id,
    enabled,
    onPending: (stroke) => {
      const chord = $("#chord");
      if (!chord) return;
      chord.hidden = !stroke;
      chord.textContent = stroke ? `${stroke} …` : "";
    },
  });
  app.palette = new Palette({
    commands: () => app.bindings.commands.filter((c) => enabled(c.id)),
    page: () => app.view?.title ?? "",
    run: (id) => app.run(id),
    toggleKeys: () => app.bindings.commands.find((c) => c.id === "palette.open")?.keys[0],
  });
  followScrolling();
  pageWithKeys($("#view"));
  try {
    app.setBindings(await invoke("keybindings"));
  } catch (e) {
    toast("error", "Keyboard shortcuts not loaded", messageOf(e));
  }
  if (app.bindings.warnings.length) {
    toast("warning", "Parts of keybindings.toml were ignored", app.bindings.warnings.join("\n"));
  }
  // The sidebar is ours to open and close. Basecoat's own script closes it when a click
  // lands on something that is no longer inside it, which every nav click does (the
  // links are redrawn), so its handlers go and `app.sidebarOpen` is the only state.
  $("#sidebar")._destroy?.();
  titleTooltips();
  $("#close-sidebar").addEventListener("click", () => app.setSidebar(!app.sidebarShown()));
  narrow.addEventListener("change", () => {
    app.narrowOpen = false;
    applySidebar();
  });
  await listen("server-event", ({ name }) => serverEvent(name));
  const connection = ({ state, message }) => {
    app.connection = state;
    app.connectionMessage = message ?? null;
    drawChrome();
    app.view?.connectionChanged?.();
  };
  await listen("connection", connection);
  await listen("link-finished", linkFinished);
  connection(await invoke("connection"));
  await app.go(app.state.server ? "budgets" : "connect");
  loadStatus();
  invoke("ready");
  if (app.state.speed_check) (await import("./speed-check.js")).speedCheck(app);
}

start().catch((e) => {
  // In the page's place, not the body's: the window's buttons are in the body.
  $("#view").textContent = `goldman could not start: ${messageOf(e)}`;
  invoke("ready");
});
