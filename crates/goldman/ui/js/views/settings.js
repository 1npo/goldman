// Settings: the theme, the paydays, and the keybindings
// (rebind by pressing the keys, see conflicts, reset to the defaults). Keybindings
// are saved in keybindings.toml beside config.toml, the theme in [client] theme, and the
// paydays on the server, for every device.

import { api, invoke } from "../tauri.js";
import { $, $$, announce, escape, html, messageOf, raw, render, toast } from "../dom.js";
import { isDay, monthName, weekdayDate } from "../format.js";
import { icon } from "../icons.js";
import { keysMarkup, strokeOf } from "../keys.js";
import { setAutoHours, THEMES } from "../theme.js";

const HOURS = [["day", "Day from"], ["dusk", "Dusk from"], ["night", "Night from"]];
const DEFAULT_HOURS = { day: "07:00", dusk: "18:00", night: "21:00" };

const PAY_EVERY = [["week", "Every week"], ["two_weeks", "Every two weeks"], ["month", "Every month"]];

/** How early "Early deposits" starts at when it is turned on. */
const DEFAULT_EARLY_DAYS = 2;

const THEME_LABELS = {
  day: ["sun", "Day"],
  dusk: ["sunset", "Dusk"],
  night: ["moon", "Night"],
  auto: ["clock", "Auto"],
  system: ["monitor", "System"],
};

export default {
  id: "settings",
  title: "Settings",
  icon: "settings",
  needsServer: false,

  mount(root, app, options = {}) {
    this.root = root;
    this.app = app;
    this.filter = "";
    this.capturing = null;
    this.draw();
    if (options.section === "keyboard") {
      $("#keyboard", root)?.scrollIntoView({ block: "start" });
      $("#key-filter", root)?.focus();
    }
  },

  unmount() {
    clearTimeout(this.hoursTimer);
    clearTimeout(this.paydayTimer);
    this.stopCapture();
  },

  draw() {
    const app = this.app;
    const { server, auto_hours: hours } = app.state;
    render(this.root, html`<div class="page">
      <section class="card" aria-labelledby="appearance-title">
        <header><h2 id="appearance-title">Appearance</h2></header>
        <section>
          <div class="segmented" role="radiogroup" aria-label="Theme">
            ${THEMES.map((t) => html`<button type="button" role="radio" data-theme="${t}" data-focus="theme-choice:${t}"
                aria-checked="${String(app.theme() === t)}">
                ${raw(icon(THEME_LABELS[t][0]))} ${THEME_LABELS[t][1]}</button>`)}
          </div>
          <div class="auto-hours" role="group" aria-label="Auto hours" ${app.theme() === "auto" ? "" : raw("hidden")}>
            ${HOURS.map(([key, label]) => html`<label>${label}
              <input class="input" type="time" data-hour="${key}" data-focus="hour:${key}" value="${hours[key]}" required></label>`)}
            <button type="button" class="btn" data-variant="outline" data-size="sm" id="reset-hours">Reset to defaults</button>
          </div>
          <p class="auto-hours-note muted" id="hours-note" role="status" ${app.theme() === "auto" ? "" : raw("hidden")}></p>
        </section>
      </section>

      ${server ? html`<section class="card" aria-labelledby="paydays-title">
        <header><h2 id="paydays-title">Paydays</h2></header>
        <section>
          <div class="paydays-body">
          <div class="payday-fields">
            <label><span>Frequency</span> <select class="select" id="pay-every" disabled>
              ${PAY_EVERY.map(([value, label]) => html`<option value="${value}">${label}</option>`)}</select></label>
            <label><span>Payday</span> <input class="input" type="date" id="pay-day" required disabled></label>
            <div class="payday-early">
              <label for="pay-early">Early deposits</label>
              <span class="payday-early-choice"><input class="input" type="checkbox" role="switch" id="pay-early" disabled>
            <select class="select" id="pay-early-days" aria-label="Days early" disabled>
              ${[1, 2, 3, 4, 5].map((n) => html`<option value="${n}" ${n === DEFAULT_EARLY_DAYS ? "selected" : ""}>${n} ${n === 1 ? "day" : "days"}</option>`)}</select></span>
            </div>
          </div>
          <div id="pay-next" role="status"></div>
          </div>
        </section>
      </section>` : ""}

      <section class="card" id="keyboard" aria-labelledby="keyboard-title">
        <header>
          <h2 id="keyboard-title">Keyboard shortcuts</h2>
          <div class="card-action">
            <button type="button" class="btn" data-variant="outline" data-size="sm" id="reset-all">
              ${raw(icon("rotate-ccw"))} Reset all</button>
          </div>
        </header>
        <section>
          <div id="key-notes"></div>
          <input class="input" id="key-filter" type="search" placeholder="Filter commands" aria-label="Filter commands" value="${this.filter}">
          <div class="table-container"><table class="table keys-table">
            <thead><tr><th scope="col">Command</th><th scope="col">Keys</th><th scope="col" class="key-actions-head">Actions</th></tr></thead>
            <tbody id="key-rows"></tbody>
          </table></div>
        </section>
      </section>
    </div>`);
    this.drawKeys();
    if (server) this.loadPaydays();
    for (const button of $$("[data-theme]", this.root)) {
      button.addEventListener("click", () => this.setTheme(button.dataset.theme));
    }
    for (const input of $$("[data-hour]", this.root)) {
      // A time field fires `change` as each part is typed: save once the typing pauses.
      input.addEventListener("change", () => {
        clearTimeout(this.hoursTimer);
        this.hoursTimer = setTimeout(() => this.saveHours(this.readHours()), 800);
      });
    }
    $("#reset-hours", this.root).addEventListener("click", async () => {
      clearTimeout(this.hoursTimer);
      this.fillHours(DEFAULT_HOURS);
      await this.saveHours({ ...DEFAULT_HOURS });
    });
    $("#reset-all", this.root).addEventListener("click", () => this.reset(null));
    $("#key-filter", this.root).addEventListener("input", (e) => {
      this.filter = e.target.value;
      this.drawKeys();
      const n = $$("#key-rows tr", this.root).length;
      announce(n ? `${n} ${n === 1 ? "command" : "commands"}` : "No command matches");
    });
  },

  async loadPaydays() {
    const fields = $$("#pay-every, #pay-day, #pay-early, #pay-early-days", this.root);
    try {
      this.showPaydays(await api("GET", "/paydays"));
    } catch (e) {
      const note = $("#pay-next", this.root);
      if (note) render(note, html`<p class="form-error">${messageOf(e)}</p>`);
      return;
    }
    for (const field of fields) {
      field.disabled = false;
      // A date field fires `change` as each part is typed: save once the typing pauses.
      field.addEventListener("change", () => {
        if (field.id === "pay-early") $("#pay-early-days", this.root).classList.toggle("unused", !field.checked);
        clearTimeout(this.paydayTimer);
        this.paydayTimer = setTimeout(() => this.savePaydays(), field.id === "pay-day" ? 800 : 0);
      });
    }
  },

  showPaydays(paydays) {
    if (!$("#pay-every", this.root)) return; // the view was left meanwhile
    this.paydays = paydays;
    const { every, day, next, windows, early_days: early } = paydays;
    $("#pay-every", this.root).value = every;
    $("#pay-day", this.root).value = day;
    // A server older than this app has no choice about early deposits.
    $(".payday-early", this.root).hidden = !windows;
    $("#pay-early", this.root).checked = early > 0;
    $("#pay-early-days", this.root).classList.toggle("unused", !(early > 0));
    if (early > 0 && windows) $("#pay-early-days", this.root).value = early;
    render($("#pay-next", this.root), html`<div class="sum-card"><table class="ledger paydays" aria-label="Upcoming paydays">
      <thead><tr><th scope="col">Upcoming payday</th>
        ${windows ? html`<th scope="col">Deposit window</th>` : ""}<th scope="col">Budget month</th></tr></thead>
      <tbody>${next.map((d, i) => html`<tr><th scope="row">${raw(icon("calendar"))}${weekdayDate(d)}</th>
        ${windows ? html`<td>${weekdayDate(windows[i].from)} – ${weekdayDate(windows[i].until)}</td>` : ""}
        <td><span class="badge" data-variant="secondary">${monthName(d)}</span></td></tr>`)}</tbody>
    </table></div>`);
  },

  async savePaydays() {
    const value = (id) => $(id, this.root).value;
    const payday = value("#pay-day");
    if (!isDay(payday)) {
      this.showPaydays(this.paydays);
      return;
    }
    const early = $("#pay-early", this.root).checked ? Number(value("#pay-early-days")) || DEFAULT_EARLY_DAYS : 0;
    try {
      this.showPaydays(await api("PUT", "/paydays", { every: value("#pay-every"), day: payday, early_days: early }));
    } catch (e) {
      toast("error", "Paydays not saved", messageOf(e));
      this.showPaydays(this.paydays);
    }
  },

  drawKeys() {
    const bindings = this.app.bindings;
    const words = this.filter.toLowerCase().split(/\s+/).filter(Boolean);
    const rows = bindings.commands.filter((c) =>
      words.every((w) => `${c.title} ${c.id} ${c.keys.join(" ")}`.toLowerCase().includes(w)));
    const conflicted = new Map();
    for (const c of bindings.conflicts) {
      for (const id of c.commands) conflicted.set(`${id} ${c.keys}`, c);
    }
    const title = (id) => bindings.commands.find((c) => c.id === id)?.title ?? id;
    render($("#key-notes", this.root), html`${bindings.conflicts.length ? html`<div class="alert" data-variant="destructive" role="alert">
        ${raw(icon("triangle-alert"))}<h3>Some shortcuts collide</h3>
        <section><ul>${bindings.conflicts.map((c) => html`<li>${raw(keysMarkup(c.keys, escape))}:
          ${title(c.commands[0])} and ${title(c.commands[1])}</li>`)}</ul></section></div>` : ""}${bindings.warnings.length ? html`<div class="alert" role="status">
        ${raw(icon("circle-alert"))}<h3>Parts of keybindings.toml were ignored</h3>
        <section><ul>${bindings.warnings.map((w) => html`<li>${w}</li>`)}</ul></section></div>` : ""}`);
    render($("#key-rows", this.root), html`${rows.map((c) => html`<tr data-id="${c.id}">
      <td><span class="command-title">${c.title}</span>
        <small class="muted mono">${c.id}${c.scope !== "global" ? ` · ${c.scope}` : ""}</small></td>
      <td><div class="key-chips">
        ${c.keys.map((k) => html`<span class="key-chip${conflicted.has(`${c.id} ${k}`) ? " conflict" : ""}">
          ${raw(keysMarkup(k, escape))}
          <button type="button" class="chip-remove" data-remove="${k}" data-focus="key-remove-${c.id}:${k}" aria-label="Remove ${k}">${raw(icon("x"))}</button></span>`)}
        ${this.capturing?.id === c.id
          ? html`<span class="capture" aria-live="assertive">${this.capturing.first
              ? html`${raw(keysMarkup(this.capturing.first, escape))} then…` : "Press keys or chord, ESC to cancel..."}</span>`
          : ""}
      </div></td>
      <td class="key-actions-cell"><div class="key-actions">
        <button type="button" class="btn" data-variant="ghost" data-size="icon-xs" data-add data-focus="key-add:${c.id}" ${this.capturing?.id === c.id ? raw('aria-disabled="true"') : ""}
          aria-label="Add a shortcut for ${c.title}" title="Add a shortcut">${raw(icon("plus"))}</button>
        <button type="button" class="btn" data-variant="ghost" data-size="sm" data-reset data-focus="key-reset:${c.id}" ${c.customized ? "" : raw('hidden aria-hidden="true" tabindex="-1"')}
          title="Back to ${c.defaults.join(", ") || "no keys"}">${raw(icon("undo-2"))} Default</button>
      </div></td>
    </tr>`)}`);
    for (const row of $$("#key-rows tr", this.root)) {
      const id = row.dataset.id;
      $("[data-add]", row)?.addEventListener("click", () => this.capture(id));
      const reset = $("[data-reset]", row);
      reset?.addEventListener("click", () => this.stayingIn(id, reset, () => this.reset(id)));
      for (const remove of $$("[data-remove]", row)) {
        remove.addEventListener("click", () => {
          const keys = this.app.bindings.commands.find((c) => c.id === id).keys;
          this.stayingIn(id, remove, () => this.bind(id, keys.filter((k) => k !== remove.dataset.remove)));
        });
      }
    }
  },

  /**
   * Runs `change`, asked for by `control`, which may go with it. Had it the focus, the
   * focus then stays in command `id`'s row: on the same control, the next key, or Add.
   */
  async stayingIn(id, control, change) {
    const held = document.activeElement === control;
    await change();
    if (!held) return;
    const row = $$("#key-rows tr", this.root).find((tr) => tr.dataset.id === id);
    if (row && !row.contains(document.activeElement)) $("[data-add]", row).focus();
  },

  /** Waits for the keys of a new shortcut for `id`: a stroke, and maybe a second. */
  capture(id) {
    this.stopCapture();
    this.capturing = { id, first: null, timer: null };
    this.app.keys.paused = true;
    this.listener = (event) => {
      const stroke = strokeOf(event);
      if (!stroke) return;
      event.preventDefault();
      event.stopPropagation();
      const c = this.capturing;
      if (stroke === "Escape") {
        this.stopCapture();
        this.drawKeys();
        return;
      }
      if (!c.first) {
        c.first = stroke;
        // Wait a moment for a second stroke; without one, the first is the shortcut.
        c.timer = setTimeout(() => this.finish(c.first), 900);
        this.drawKeys();
      } else {
        clearTimeout(c.timer);
        this.finish(`${c.first} ${stroke}`);
      }
    };
    document.addEventListener("keydown", this.listener, true);
    this.drawKeys();
  },

  finish(keys) {
    const id = this.capturing.id;
    this.stopCapture();
    const current = this.app.bindings.commands.find((c) => c.id === id).keys;
    this.bind(id, [...current, keys]);
  },

  stopCapture() {
    if (this.listener) document.removeEventListener("keydown", this.listener, true);
    this.listener = null;
    clearTimeout(this.capturing?.timer);
    this.capturing = null;
    if (this.app) this.app.keys.paused = false;
  },

  async bind(id, keys) {
    try {
      this.app.setBindings(await invoke("bind", { id, keys }));
    } catch (e) {
      toast("error", "Shortcut not saved", messageOf(e));
    }
    this.drawKeys();
  },

  async reset(id) {
    try {
      this.app.setBindings(await invoke("reset_keys", { id }));
      if (!id) toast("success", "Every shortcut is back to its default");
    } catch (e) {
      toast("error", "Shortcuts not reset", messageOf(e));
    }
    this.drawKeys();
  },

  async setTheme(theme) {
    await this.app.setTheme(theme);
  },

  /** The choice changed (here, in the sidebar, or by the cycle key): show it. */
  themeChanged() {
    const choice = this.app.theme();
    for (const button of $$("[data-theme]", this.root)) {
      button.setAttribute("aria-checked", String(button.dataset.theme === choice));
    }
    const auto = choice === "auto";
    $(".auto-hours", this.root).hidden = !auto;
    // A refused time is said under the fields, so it goes with them.
    $("#hours-note", this.root).hidden = !auto;
  },

  readHours() {
    return Object.fromEntries($$("[data-hour]", this.root).map((i) => [i.dataset.hour, i.value]));
  },

  /** Saves the auto hours if day < dusk < night; else says why, in the row, and keeps the stored ones. */
  async saveHours(hours) {
    const note = $("#hours-note", this.root);
    const stored = this.app.state.auto_hours;
    const show = (text, bad) => {
      note.textContent = text;
      note.classList.toggle("form-error", bad);
    };
    const valid = /^([01]\d|2[0-3]):[0-5]\d$/;
    if (![hours.day, hours.dusk, hours.night].every((t) => valid.test(t))) {
      show("Each time needs a value, like 07:00. The saved hours are unchanged.", true);
      this.fillHours(stored);
      return;
    }
    if (!(hours.day < hours.dusk && hours.dusk < hours.night)) {
      show("Day, dusk, and night must come in that order within one day (day < dusk < night). The saved hours are unchanged.", true);
      this.fillHours(stored);
      return;
    }
    try {
      await invoke("set_auto_hours", hours);
    } catch (e) {
      toast("error", "Theme not saved", messageOf(e));
      show(messageOf(e), true);
      this.fillHours(stored);
      return;
    }
    this.app.state.auto_hours = hours;
    setAutoHours(hours);
    this.app.themeChanged();
    show("", false);
  },

  fillHours(hours) {
    for (const input of $$("[data-hour]", this.root)) input.value = hours[input.dataset.hour];
  },
};
