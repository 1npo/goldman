// Connect: find the server (on the LAN or by URL), have the user check its
// certificate's fingerprint, and take a device token. The same steps as
// `goldman connect`; the Rust side checks the token and saves all three.

import { invoke } from "../tauri.js";
import { $, html, raw, render, messageOf, toast } from "../dom.js";
import { spinner } from "../spinner.js";
import { icon } from "../icons.js";
import { alertBox } from "../alert.js";
import { leftoverDialog } from "../disconnect.js";

export default {
  id: "connect",
  title: "Connect",
  icon: "plug-zap",
  needsServer: false,

  mount(root, app) {
    this.root = root;
    this.app = app;
    this.step = { name: "find", found: null, searching: false, error: null };
    this.draw();
    this.search();
  },

  draw() {
    const s = this.step;
    const steps = ["find", "check", "token"];
    const at = steps.indexOf(s.name);
    const progress = html`<ol class="steps" aria-label="Steps">
      ${steps.map((name, i) => html`<li data-state="${i < at ? "done" : i === at ? "current" : "todo"}">
        ${["Find the server", "Check its certificate", "Give a device token"][i]}</li>`)}
    </ol>`;
    let body;
    if (s.name === "find") body = this.findStep();
    else if (s.name === "check") body = this.checkStep();
    else body = this.tokenStep();
    // The search redraws the page when it ends: an address typed meanwhile stays.
    const typed = $("#url", this.root)?.value;
    render(this.root, html`<div class="connect">
      <section class="card connect-card">
        <header>
          <h2>Connect to your goldman server</h2>
        </header>
        <section>
          ${progress}
          ${s.error ? html`<div class="alert" data-variant="destructive" role="alert">${raw(icon("circle-alert"))}<section>${s.error}</section></div>` : ""}
          ${body}
        </section>
      </section>
    </div>`);
    if (typed !== undefined && $("#url", this.root)) $("#url", this.root).value = typed;
    this.wire();
  },

  findStep() {
    const s = this.step;
    const found = s.found ?? [];
    let list;
    if (s.searching) {
      list = html`<p class="muted searching">${spinner()} Looking for goldman servers on the LAN…</p>`;
    } else if (s.found && !found.length) {
      list = alertBox("notice", html`No <strong>goldman</strong> servers found on the LAN`);
    } else {
      list = html`<ul class="servers">${found.map((f) => html`<li>
        <button type="button" class="server-choice" data-url="${f.url}" data-name="${f.name}">
          ${raw(icon("server"))}
          <span><strong>${f.name}</strong><small>${f.url}${f.version ? ` · goldman ${f.version}` : ""}</small></span>
          ${raw(icon("chevron-right"))}
        </button></li>`)}</ul>`;
    }
    return html`
      <div class="connect-block">
        <div class="row-between">
          <h3>On this network</h3>
          <button type="button" class="btn" data-variant="ghost" data-size="sm" id="search" ${s.searching ? "disabled" : ""}>
            ${raw(icon("refresh-cw"))} Search again</button>
        </div>
        ${list}
      </div>
      <form class="connect-block" id="by-url">
        <div role="group" class="field">
          <label for="url">Or give its address</label>
          <input class="input" id="url" name="url" placeholder="myserver:24443" autocomplete="off"
                 spellcheck="false" value="${this.app.state.saved_url ?? ""}">
        </div>
        <footer><button type="submit" class="btn">Continue</button></footer>
      </form>`;
  },

  checkStep() {
    const p = this.step.probe;
    return html`
      <div class="connect-block">
        <p>The server at <strong>${this.serverName()}</strong> is presenting a certificate with this fingerprint.<br>
          Run <code>goldman server fingerprint</code> on your server to confirm it's yours.</p>
        <div class="fingerprint-block">
          <span class="badge fingerprint-label" data-variant="secondary">SHA-256</span>
          <p class="fingerprint" aria-label="Certificate fingerprint (SHA-256)">${p.fingerprint}</p>
        </div>
        <footer class="actions">
          <button type="button" class="btn" data-variant="outline" id="back">Back</button>
          <button type="button" class="btn" id="trust">Continue</button>
        </footer>
      </div>`;
  },

  /** The server's name as the user chose it: the name it advertised, else the host they typed. */
  serverName() {
    const { probe, serverName } = this.step;
    if (serverName) return serverName;
    try {
      return new URL(probe.url).hostname;
    } catch {
      return probe.url;
    }
  },

  tokenStep() {
    return html`
      <form class="connect-block" id="token-form">
        <div role="group" class="field">
          <label for="token">Device token</label>
          <div class="input-with-action">
            <input class="input mono" id="token" type="password" autocomplete="off" spellcheck="false" required>
            <button type="button" class="btn show-token" data-variant="outline" data-size="sm" id="show-token" aria-pressed="false">Show</button>
          </div>
        </div>
        <p>To authorize this device to access your goldman server, run
          <code>goldman server token add ${this.app.state.hostname}</code> on <code>${this.serverName()}</code>.</p>
        <footer class="actions">
          <button type="button" class="btn" data-variant="outline" id="back">Back</button>
          <button type="submit" class="btn" id="connect" ${this.step.busy ? "disabled" : ""}>
            ${this.step.busy ? spinner() : ""} Connect</button>
        </footer>
      </form>`;
  },

  wire() {
    const root = this.root;
    $("#search", root)?.addEventListener("click", () => this.search());
    for (const button of root.querySelectorAll(".server-choice")) {
      button.addEventListener("click", () => this.probe(button.dataset.url, button.dataset.name));
    }
    $("#by-url", root)?.addEventListener("submit", (e) => {
      e.preventDefault();
      const url = $("#url", root).value.trim();
      if (url) this.probe(url);
    });
    $("#back", root)?.addEventListener("click", () => {
      this.step = { ...this.step, name: this.step.name === "token" ? "check" : "find", error: null };
      this.draw();
    });
    $("#trust", root)?.addEventListener("click", () => {
      this.step = { ...this.step, name: "token", error: null };
      this.draw();
      $("#token", root)?.focus();
    });
    $("#show-token", root)?.addEventListener("click", (e) => {
      const input = $("#token", root);
      const show = input.type === "password";
      input.type = show ? "text" : "password";
      e.currentTarget.textContent = show ? "Hide" : "Show";
      e.currentTarget.setAttribute("aria-pressed", String(show));
    });
    $("#token-form", root)?.addEventListener("submit", (e) => {
      e.preventDefault();
      this.connect($("#token", root).value);
    });
    $("#url", root)?.focus();
  },

  async search() {
    this.step = { ...this.step, searching: true, error: null };
    this.draw();
    try {
      this.step.found = await invoke("browse");
    } catch (e) {
      this.step.found = [];
      this.step.error = messageOf(e);
    }
    this.step.searching = false;
    if (this.step.name === "find") this.draw();
  },

  async probe(url, name = null) {
    try {
      const probe = await invoke("probe", { url });
      this.step = { ...this.step, name: "check", probe, serverName: name, error: null };
    } catch (e) {
      this.step = { ...this.step, error: messageOf(e) };
    }
    this.draw();
  },

  async connect(token) {
    const { url, fingerprint } = this.step.probe;
    this.step = { ...this.step, busy: true, error: null };
    this.draw();
    try {
      const connected = await invoke("connect", { url, fingerprint, token });
      toast("success", `Connected as ${connected.device}`, `Server goldman ${connected.app_version}, API v${connected.api_version}`);
      await this.app.connected();
      if (connected.old_token) await leftoverDialog(connected.old_token);
    } catch (e) {
      this.step = { ...this.step, busy: false, error: messageOf(e) };
      this.draw();
      $("#token", this.root).value = token;
    }
  },
};
