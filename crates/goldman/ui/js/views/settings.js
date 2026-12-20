// Settings: the theme, the server this app is connected to, and the keybindings
// (rebind by pressing the keys, see conflicts, reset to the defaults). Keybindings
// are saved in keybindings.toml beside config.toml, the theme in [client] theme.

import { invoke } from "../tauri.js";
import { $, $$, escape, html, raw, render, messageOf, toast } from "../dom.js";
import { icon } from "../icons.js";
import { keysMarkup, strokeOf } from "../keys.js";
import { THEMES } from "../theme.js";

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
    this.stopCapture();
  },

  draw() {
    const app = this.app;
    const { server, auto_hours: hours } = app.state;
    render(this.root, html`<div class="page">
      <section class="card" aria-labelledby="appearance-title">
        <header><h2 id="appearance-title">Appearance</h2>
          <p>Auto goes by the time of day: day from ${hours.day}, dusk from ${hours.dusk}, night from ${hours.night}.
            System follows your desktop: day when it is light, night when it is dark.</p></header>
        <section>
          <div class="segmented" role="radiogroup" aria-label="Theme">
            ${THEMES.map((t) => html`<button type="button" role="radio" data-theme="${t}"
                aria-checked="${String(app.theme() === t)}">
                ${raw(icon(THEME_LABELS[t][0]))} ${THEME_LABELS[t][1]}</button>`)}
          </div>
        </section>
      </section>

      <section class="card" aria-labelledby="server-title">
        <header><h2 id="server-title">Server</h2>
          <p>Saved in ${app.state.config_file}.</p></header>
        <section>
          ${server ? html`<dl class="facts">
              <dt>Address</dt><dd>${server.url}</dd>
              <dt>Certificate</dt><dd class="mono small">${server.fingerprint}</dd>
            </dl>` : html`<p class="muted">Not connected.</p>`}
        </section>
        <footer><button type="button" class="btn" data-variant="outline" id="reconnect">
          ${raw(icon("plug-zap"))} ${server ? "Connect to another server" : "Connect"}</button></footer>
      </section>

      <section class="card" id="keyboard" aria-labelledby="keyboard-title">
        <header>
          <h2 id="keyboard-title">Keyboard shortcuts</h2>
          <p>Click a shortcut's <strong>+</strong> and press the keys: one stroke, or two in a row for a chord. Escape cancels.</p>
          <div class="card-action">
            <button type="button" class="btn" data-variant="outline" data-size="sm" id="reset-all">
              ${raw(icon("rotate-ccw"))} Reset all</button>
          </div>
        </header>
        <section>
          <div id="key-notes"></div>
          <input class="input" id="key-filter" type="search" placeholder="Filter commands" aria-label="Filter commands" value="${this.filter}">
          <div class="table-container"><table class="table keys-table">
            <thead><tr><th scope="col">Command</th><th scope="col">Keys</th><th scope="col"><span class="sr-only">Reset</span></th></tr></thead>
            <tbody id="key-rows"></tbody>
          </table></div>
        </section>
      </section>
    </div>`);
    this.drawKeys();
    for (const button of $$("[data-theme]", this.root)) {
      button.addEventListener("click", () => this.setTheme(button.dataset.theme));
    }
    $("#reconnect", this.root).addEventListener("click", () => app.go("connect"));
    $("#reset-all", this.root).addEventListener("click", () => this.reset(null));
    $("#key-filter", this.root).addEventListener("input", (e) => {
      this.filter = e.target.value;
      this.drawKeys();
    });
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
    render($("#key-notes", this.root), html`
      ${bindings.conflicts.length ? html`<div class="alert" data-variant="destructive" role="alert">
        ${raw(icon("triangle-alert"))}<h3>Some shortcuts collide</h3>
        <section><ul>${bindings.conflicts.map((c) => html`<li>${raw(keysMarkup(c.keys, escape))}:
          ${title(c.commands[0])} and ${title(c.commands[1])}</li>`)}</ul></section></div>` : ""}
      ${bindings.warnings.length ? html`<div class="alert" role="status">
        ${raw(icon("circle-alert"))}<h3>Parts of keybindings.toml were ignored</h3>
        <section><ul>${bindings.warnings.map((w) => html`<li>${w}</li>`)}</ul></section></div>` : ""}`);
    render($("#key-rows", this.root), html`${rows.map((c) => html`<tr data-id="${c.id}">
      <td><span class="command-title">${c.title}</span>
        <small class="muted mono">${c.id}${c.scope !== "global" ? ` · ${c.scope}` : ""}</small></td>
      <td><div class="key-chips">
        ${c.keys.map((k) => html`<span class="key-chip${conflicted.has(`${c.id} ${k}`) ? " conflict" : ""}">
          ${raw(keysMarkup(k, escape))}
          <button type="button" class="chip-remove" data-remove="${k}" aria-label="Remove ${k}">${raw(icon("x"))}</button></span>`)}
        ${this.capturing?.id === c.id
          ? html`<span class="capture" aria-live="assertive">${this.capturing.first
              ? html`${raw(keysMarkup(this.capturing.first, escape))} then…` : "Press keys…"}</span>`
          : html`<button type="button" class="btn" data-variant="ghost" data-size="icon-xs" data-add aria-label="Add a shortcut for ${c.title}">${raw(icon("plus"))}</button>`}
      </div></td>
      <td class="reset-cell">${c.customized ? html`<button type="button" class="btn" data-variant="ghost" data-size="sm" data-reset
          title="Back to ${c.defaults.join(", ") || "no keys"}">${raw(icon("undo-2"))} Default</button>` : ""}</td>
    </tr>`)}`);
    for (const row of $$("#key-rows tr", this.root)) {
      const id = row.dataset.id;
      $("[data-add]", row)?.addEventListener("click", () => this.capture(id));
      $("[data-reset]", row)?.addEventListener("click", () => this.reset(id));
      for (const remove of $$("[data-remove]", row)) {
        remove.addEventListener("click", () => {
          const keys = this.app.bindings.commands.find((c) => c.id === id).keys;
          this.bind(id, keys.filter((k) => k !== remove.dataset.remove));
        });
      }
    }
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
    for (const button of $$("[data-theme]", this.root)) {
      button.setAttribute("aria-checked", String(button.dataset.theme === theme));
    }
  },
};
